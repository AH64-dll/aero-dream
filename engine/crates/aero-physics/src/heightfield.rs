//! Regular grid height field with direct cell traversal and smooth seam normals.

use crate::trimesh::ray_triangle;
use crate::types::{fmax, fmin, hash_f32, hash_u32, PhysicsError};
use aero_math::{Aabb, Ray, Vec3};

const MAX_CELLS: usize = 4_000_000;
/// Metres under the lowest height where things are still found and brought up again.
const THICK: f32 = 8.0;

/// Grid of heights sampled along X and Z, centered horizontally at `(0, *, 0)`.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightField {
    pub cols: usize,
    pub rows: usize,
    pub cell_x: f32,
    pub cell_z: f32,
    pub heights: Vec<f32>,
    pub local_bounds: Aabb,
}

impl HeightField {
    pub fn new(cols: usize, rows: usize, cell_x: f32, cell_z: f32, heights: Vec<f32>)
        -> Result<Self, PhysicsError>
    {
        if cols < 2 || rows < 2 {
            return Err(PhysicsError::new("height field needs at least 2x2 samples"));
        }
        let expected = cols.checked_mul(rows)
            .ok_or_else(|| PhysicsError::new("height field dimensions overflow"))?;
        if expected > MAX_CELLS || heights.len() != expected {
            return Err(PhysicsError::new("height field sample count mismatch"));
        }
        if !cell_x.is_finite() || !cell_z.is_finite() || cell_x <= 0.0 || cell_z <= 0.0 {
            return Err(PhysicsError::new("height field cell size must be positive"));
        }
        let (mut min_y, mut max_y) = (f32::MAX, f32::MIN);
        for (i, &h) in heights.iter().enumerate() {
            if !h.is_finite() {
                return Err(PhysicsError::new(format!("height field sample {i} is non-finite")));
            }
            min_y = fmin(min_y, h);
            max_y = fmax(max_y, h);
        }
        let half_x = (cols - 1) as f32 * cell_x * 0.5;
        let half_z = (rows - 1) as f32 * cell_z * 0.5;
        let local_bounds = Aabb {
            min: Vec3::new(-half_x, min_y - THICK, -half_z),
            max: Vec3::new(half_x, max_y, half_z),
        };
        Ok(Self { cols, rows, cell_x, cell_z, heights, local_bounds })
    }

    #[inline]
    pub fn height_at(&self, c: usize, r: usize) -> f32 {
        self.heights[r * self.cols + c]
    }

    #[inline]
    pub fn vertex(&self, c: usize, r: usize) -> Vec3 {
        let half_x = (self.cols - 1) as f32 * self.cell_x * 0.5;
        let half_z = (self.rows - 1) as f32 * self.cell_z * 0.5;
        Vec3::new(c as f32 * self.cell_x - half_x, self.height_at(c, r), r as f32 * self.cell_z - half_z)
    }

    /// Calls `visit(a, b, c, normal)` for every upward-facing triangle overlapping `query`.
    pub fn query_triangles(&self, query: &Aabb, visit: &mut dyn FnMut(Vec3, Vec3, Vec3, Vec3)) {
        self.query_coarse(query, usize::MAX, visit);
    }

    /// The same with larger triangles where more than `most` squares lie side by side: a hall that stands on a
    /// mountain does not feel each stone, and would take a second to go through them.
    pub fn query_coarse(&self, query: &Aabb, most: usize, visit: &mut dyn FnMut(Vec3, Vec3, Vec3, Vec3)) {
        if !self.local_bounds.overlaps(query) {
            return;
        }
        let half_x = (self.cols - 1) as f32 * self.cell_x * 0.5;
        let half_z = (self.rows - 1) as f32 * self.cell_z * 0.5;
        let max_c = (self.cols - 2) as i32;
        let max_r = (self.rows - 2) as i32;
        let c0 = (((query.min.x + half_x) / self.cell_x).floor() as i32).clamp(0, max_c) as usize;
        let c1 = (((query.max.x + half_x) / self.cell_x).floor() as i32).clamp(0, max_c) as usize;
        let r0 = (((query.min.z + half_z) / self.cell_z).floor() as i32).clamp(0, max_r) as usize;
        let r1 = (((query.max.z + half_z) / self.cell_z).floor() as i32).clamp(0, max_r) as usize;
        let step = ((c1 - c0).max(r1 - r0) / most + 1).max(1);
        // On a grid of its own, so that it stays the same while the body moves.
        for r in (r0 / step * step..=r1).step_by(step) {
            for c in (c0 / step * step..=c1).step_by(step) {
                let (next_c, next_r) = ((c + step).min(self.cols - 1), (r + step).min(self.rows - 1));
                let p00 = self.vertex(c, r);
                let p10 = self.vertex(next_c, r);
                let p01 = self.vertex(c, next_r);
                let p11 = self.vertex(next_c, next_r);
                if fmin(fmin(p00.y, p10.y), fmin(p01.y, p11.y)) > query.max.y || fmax(fmax(p00.y, p10.y), fmax(p01.y, p11.y)) < query.min.y {
                    continue;
                }
                let n0 = (p01 - p00).cross(p10 - p00).normalize_or(Vec3::Y);
                visit(p00, p01, p10, n0);
                let n1 = (p01 - p10).cross(p11 - p10).normalize_or(Vec3::Y);
                visit(p10, p01, p11, n1);
            }
        }
    }

    /// Interpolates height and upward normal at local `(x, z)` if inside the grid.
    pub fn sample(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let half_x = (self.cols - 1) as f32 * self.cell_x * 0.5;
        let half_z = (self.rows - 1) as f32 * self.cell_z * 0.5;
        let gx = (x + half_x) / self.cell_x;
        let gz = (z + half_z) / self.cell_z;
        if gx < 0.0 || gz < 0.0 || gx > (self.cols - 1) as f32 || gz > (self.rows - 1) as f32 {
            return None;
        }
        let c = (gx.floor() as usize).min(self.cols - 2);
        let r = (gz.floor() as usize).min(self.rows - 2);
        let fx = gx - c as f32;
        let fz = gz - r as f32;
        let p00 = self.vertex(c, r);
        let p10 = self.vertex(c + 1, r);
        let p01 = self.vertex(c, r + 1);
        let p11 = self.vertex(c + 1, r + 1);
        if fx + fz <= 1.0 {
            let y = p00.y + fx * (p10.y - p00.y) + fz * (p01.y - p00.y);
            let n = (p01 - p00).cross(p10 - p00).normalize_or(Vec3::Y);
            Some((y, n))
        } else {
            let u = 1.0 - fx;
            let v = 1.0 - fz;
            let y = p11.y + u * (p01.y - p11.y) + v * (p10.y - p11.y);
            let n = (p01 - p10).cross(p11 - p10).normalize_or(Vec3::Y);
            Some((y, n))
        }
    }

    /// Raycasts against the height field in local space.
    pub fn raycast(&self, ray: &Ray, max_t: f32) -> Option<(f32, Vec3)> {
        let start = self.local_bounds.hit(ray, max_t)?;
        let end_p = ray.at(max_t);
        let seg_bb = Aabb {
            min: ray.at(start).min(end_p),
            max: ray.at(start).max(end_p),
        };
        let mut best_t = max_t;
        let mut best_n = Vec3::Y;
        let mut hit = false;
        self.query_triangles(&seg_bb, &mut |a, b, c, n| {
            if let Some(t) = ray_triangle(ray, a, b, c, best_t) {
                best_t = t;
                best_n = if n.dot(ray.direction) > 0.0 { -n } else { n };
                hit = true;
            }
        });
        if hit { Some((best_t, best_n)) } else { None }
    }

    pub fn hash_into(&self, state: &mut u64) {
        hash_u32(state, self.cols as u32);
        hash_u32(state, self.rows as u32);
        hash_f32(state, self.cell_x);
        hash_f32(state, self.cell_z);
        for &h in &self.heights {
            hash_f32(state, h);
        }
    }
}
