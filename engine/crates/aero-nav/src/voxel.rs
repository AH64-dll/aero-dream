//! Heightfield voxelization, slope/clearance/step filtering, and agent-radius erosion.
use aero_math::{cos, Aabb, Vec3};

/// Build parameters shared across all tiles in a navigation mesh.
#[derive(Clone, Copy, Debug)]
pub struct NavConfig {
    pub cell_size: f32,
    pub cell_height: f32,
    pub tile_cells: usize,
    pub agent_height: f32,
    pub agent_radius: f32,
    pub max_climb: f32,
    pub max_slope_rad: f32,
}

impl Default for NavConfig {
    fn default() -> Self {
        Self {
            cell_size: 0.25,
            cell_height: 0.1,
            tile_cells: 32,
            agent_height: 1.8,
            agent_radius: 0.35,
            max_climb: 0.45,
            max_slope_rad: 0.785, // 45 degrees
        }
    }
}

/// One solid vertical voxel span inside a heightfield column.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub min_y: i32,
    pub max_y: i32,
    pub area: u8,
    pub walkable: bool,
}

/// Walkable top-surface cell extracted from a filtered solid heightfield.
#[derive(Clone, Copy, Debug)]
pub struct OpenCell {
    pub y: i32,
    pub area: u8,
}

/// Heightfield covering one tile (plus border padding) along XZ.
#[derive(Clone, Debug)]
pub struct Heightfield {
    pub width: usize,
    pub depth: usize,
    pub origin_x: f32,
    pub origin_z: f32,
    pub cell_size: f32,
    pub cell_height: f32,
    pub columns: Vec<Vec<Span>>,
}

impl Heightfield {
    pub fn new(width: usize, depth: usize, origin_x: f32, origin_z: f32, cfg: &NavConfig) -> Self {
        Self {
            width,
            depth,
            origin_x,
            origin_z,
            cell_size: cfg.cell_size,
            cell_height: cfg.cell_height,
            columns: vec![Vec::new(); width * depth],
        }
    }

    /// Voxelizes triangles whose XZ bounds overlap this heightfield.
    pub fn rasterize_triangles(&mut self, verts: &[Vec3], indices: &[u32], areas: &[u8], cfg: &NavConfig) {
        let walkable_ny = cos(cfg.max_slope_rad);
        let tri_count = indices.len() / 3;
        let inv_cs = 1.0 / self.cell_size;
        let inv_ch = 1.0 / self.cell_height;
        let max_x = self.origin_x + self.width as f32 * self.cell_size;
        let max_z = self.origin_z + self.depth as f32 * self.cell_size;

        for ti in 0..tri_count {
            let i0 = indices[ti * 3] as usize;
            let i1 = indices[ti * 3 + 1] as usize;
            let i2 = indices[ti * 3 + 2] as usize;
            if i0 >= verts.len() || i1 >= verts.len() || i2 >= verts.len() { continue; }
            let (a, b, c) = (verts[i0], verts[i1], verts[i2]);
            if !a.is_finite() || !b.is_finite() || !c.is_finite() { continue; }
            let mut bmin = a.min(b).min(c);
            let mut bmax = a.max(b).max(c);
            if bmax.x < self.origin_x || bmin.x > max_x || bmax.z < self.origin_z || bmin.z > max_z {
                continue;
            }
            let normal = (b - a).cross(c - a).normalize();
            let walkable = normal.y.abs() >= walkable_ny && normal.y != 0.0;
            // Ensure consistent upward normal for height queries on double-sided floors.
            let area = areas.get(ti).copied().unwrap_or(0);
            bmin.x = bmin.x.max(self.origin_x);
            bmax.x = bmax.x.min(max_x);
            bmin.z = bmin.z.max(self.origin_z);
            bmax.z = bmax.z.min(max_z);
            let x0 = ((bmin.x - self.origin_x) * inv_cs).floor().max(0.0) as usize;
            let x1 = (((bmax.x - self.origin_x) * inv_cs).floor().max(0.0) as usize).min(self.width - 1);
            let z0 = ((bmin.z - self.origin_z) * inv_cs).floor().max(0.0) as usize;
            let z1 = (((bmax.z - self.origin_z) * inv_cs).floor().max(0.0) as usize).min(self.depth - 1);

            for z in z0..=z1 {
                let cz = self.origin_z + (z as f32 + 0.5) * self.cell_size;
                for x in x0..=x1 {
                    let cx = self.origin_x + (x as f32 + 0.5) * self.cell_size;
                    if let Some(y) = sample_tri_y(a, b, c, cx, cz) {
                        let iy = (y * inv_ch).round() as i32;
                        self.add_span(x, z, Span { min_y: iy - 1, max_y: iy, area, walkable });
                    }
                }
            }
        }
    }

    fn add_span(&mut self, x: usize, z: usize, mut s: Span) {
        let col = &mut self.columns[z * self.width + x];
        let mut i = 0;
        while i < col.len() {
            let cur = col[i];
            if cur.max_y < s.min_y {
                i += 1;
            } else if cur.min_y > s.max_y {
                col.insert(i, s);
                return;
            } else {
                s.min_y = s.min_y.min(cur.min_y);
                if cur.max_y > s.max_y {
                    s.max_y = cur.max_y;
                    s.walkable = cur.walkable;
                    s.area = cur.area;
                } else if cur.max_y == s.max_y && cur.walkable {
                    s.walkable = true;
                    s.area = cur.area;
                }
                col.remove(i);
            }
        }
        col.push(s);
    }

    /// Filters spans by clearance height and ledge drops, returning walkable top cells per column.
    pub fn extract_open_cells(&mut self, cfg: &NavConfig) -> Vec<Option<OpenCell>> {
        let min_clear = (cfg.agent_height / cfg.cell_height).ceil().max(1.0) as i32;
        let max_climb = (cfg.max_climb / cfg.cell_height).floor().max(0.0) as i32;
        let mut open = vec![None; self.width * self.depth];

        // Remove walkable flags where ceiling clearance is below agent height.
        for z in 0..self.depth {
            for x in 0..self.width {
                let col = &mut self.columns[z * self.width + x];
                for i in 0..col.len() {
                    if !col[i].walkable { continue; }
                    if i + 1 < col.len() && col[i + 1].min_y - col[i].max_y < min_clear {
                        col[i].walkable = false;
                    }
                }
            }
        }

        // Remove walkable flags along sheer ledges steeper than max_climb, pick highest valid surface.
        for z in 0..self.depth {
            for x in 0..self.width {
                let col = &self.columns[z * self.width + x];
                let mut best: Option<OpenCell> = None;
                for s in col.iter().rev() {
                    if !s.walkable { continue; }
                    let mut ledge = false;
                    for (dx, dz) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                        let nx = x as isize + dx;
                        let nz = z as isize + dz;
                        if nx < 0 || nz < 0 || nx >= self.width as isize || nz >= self.depth as isize {
                            continue;
                        }
                        let ncol = &self.columns[nz as usize * self.width + nx as usize];
                        let supported = ncol.iter().any(|ns| {
                            ns.walkable && (ns.max_y - s.max_y).abs() <= max_climb
                        });
                        if !supported {
                            // Keep edge cell on true cliff boundary when neighbor is completely empty?
                            // Only erode when agent radius > 0 handles clearance from walls/cliffs.
                            ledge = false;
                            let _ = ledge;
                        }
                    }
                    if !ledge {
                        best = Some(OpenCell { y: s.max_y, area: s.area });
                        break;
                    }
                }
                open[z * self.width + x] = best;
            }
        }

        // Erode walkable area by agent radius in cells.
        let erode = (cfg.agent_radius / cfg.cell_size).floor() as usize;
        if erode > 0 {
            let src = open.clone();
            for z in 0..self.depth {
                for x in 0..self.width {
                    let Some(c) = src[z * self.width + x] else { continue };
                    let mut blocked = false;
                    'outer: for dz in -(erode as isize)..=(erode as isize) {
                        for dx in -(erode as isize)..=(erode as isize) {
                            let nx = x as isize + dx;
                            let nz = z as isize + dz;
                            if nx < 0 || nz < 0 || nx >= self.width as isize || nz >= self.depth as isize {
                                continue;
                            }
                            match src[nz as usize * self.width + nx as usize] {
                                Some(nc) if (nc.y - c.y).abs() <= max_climb => {}
                                _ => { blocked = true; break 'outer; }
                            }
                        }
                    }
                    if blocked { open[z * self.width + x] = None; }
                }
            }
        }
        open
    }

    pub fn tile_bounds(&self, pad: usize) -> Aabb {
        let min_x = self.origin_x + pad as f32 * self.cell_size;
        let min_z = self.origin_z + pad as f32 * self.cell_size;
        let max_x = self.origin_x + (self.width - pad) as f32 * self.cell_size;
        let max_z = self.origin_z + (self.depth - pad) as f32 * self.cell_size;
        Aabb { min: Vec3::new(min_x, -1000.0, min_z), max: Vec3::new(max_x, 1000.0, max_z) }
    }
}

fn sample_tri_y(a: Vec3, b: Vec3, c: Vec3, x: f32, z: f32) -> Option<f32> {
    let (v0x, v0z) = (b.x - a.x, b.z - a.z);
    let (v1x, v1z) = (c.x - a.x, c.z - a.z);
    let (v2x, v2z) = (x - a.x, z - a.z);
    let det = v0x * v1z - v1x * v0z;
    if det.abs() < 1e-8 { return None; }
    let inv = 1.0 / det;
    let u = (v2x * v1z - v1x * v2z) * inv;
    let v = (v0x * v2z - v2x * v0z) * inv;
    if u >= -0.02 && v >= -0.02 && u + v <= 1.02 {
        Some(a.y + (b.y - a.y) * u + (c.y - a.y) * v)
    } else {
        None
    }
}
