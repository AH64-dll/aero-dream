//! One walkable rectangle of cells, the heights in it, and its passages to others.
use aero_math::{Aabb, Vec2, Vec3};

/// Global identifier for one rectangle inside a `NavMesh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PolyRef {
    pub tile: u32,
    pub poly: u32,
}

/// A stretch of the border from `a` to `b` where one gets over to `target`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Portal {
    pub target: PolyRef,
    pub a: Vec3,
    pub b: Vec3,
}

/// Cells in one piece that can all be walked, with nothing between them. Cells count from the world's middle, so
/// that neighbours agree exactly on where they touch.
#[derive(Clone, Debug)]
pub struct NavPoly {
    pub from: [i32; 2],
    pub size: [u32; 2],
    pub cell: f32,
    /// The height of the middle of each cell, along x first.
    pub heights: Vec<f32>,
    pub area: u8,
    pub center: Vec3,
    pub bounds: Aabb,
    pub portals: Vec<Portal>,
}

impl NavPoly {
    pub fn new(from: [i32; 2], size: [u32; 2], cell: f32, heights: Vec<f32>, area: u8) -> NavPoly {
        let (low, high) = heights.iter().fold((f32::MAX, f32::MIN), |(low, high), &y| (low.min(y), high.max(y)));
        let min = Vec3::new(from[0] as f32 * cell, low, from[1] as f32 * cell);
        let max = Vec3::new((from[0] + size[0] as i32) as f32 * cell, high, (from[1] + size[1] as i32) as f32 * cell);
        let mut poly = NavPoly { from, size, cell, heights, area, center: (min + max) * 0.5, bounds: Aabb { min, max }, portals: Vec::new() };
        poly.center.y = poly.sample_height(poly.center.xz());
        poly
    }

    pub fn area_xz(&self) -> f32 {
        (self.size[0] * self.size[1]) as f32 * self.cell * self.cell
    }

    pub fn contains_xz(&self, p: Vec2) -> bool {
        let (min, max) = (self.bounds.min, self.bounds.max);
        p.x >= min.x && p.x <= max.x && p.y >= min.z && p.y <= max.z
    }

    /// The point of the rectangle that is nearest to `p` seen from above, at the height it has there.
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        let (min, max) = (self.bounds.min, self.bounds.max);
        let at = Vec2::new(p.x.clamp(min.x, max.x), p.z.clamp(min.z, max.z));
        Vec3::new(at.x, self.sample_height(at), at.y)
    }

    fn height(&self, x: i32, z: i32) -> f32 {
        let x = x.clamp(0, self.size[0] as i32 - 1) as usize;
        let z = z.clamp(0, self.size[1] as i32 - 1) as usize;
        self.heights[z * self.size[0] as usize + x]
    }

    /// The height at a place, straight from one cell's middle to the next.
    pub fn sample_height(&self, at: Vec2) -> f32 {
        let x = at.x / self.cell - self.from[0] as f32 - 0.5;
        let z = at.y / self.cell - self.from[1] as f32 - 0.5;
        let (fx, fz) = (x.floor(), z.floor());
        let (ix, iz) = (fx as i32, fz as i32);
        let row = |iz: i32| self.height(ix, iz) + (self.height(ix + 1, iz) - self.height(ix, iz)) * (x - fx);
        row(iz) + (row(iz + 1) - row(iz)) * (z - fz)
    }

    /// Where one gets from here to `other`, if they lie side by side: along every stretch where the step between
    /// them is at most `climb`.
    pub(crate) fn passages(&self, other: &NavPoly, climb: f32, mut found: impl FnMut(Vec3, Vec3)) {
        let end = |p: &NavPoly, axis: usize| p.from[axis] + p.size[axis] as i32;
        for axis in 0..2 {
            let along = 1 - axis;
            // The last cells of the one touch the first cells of the other, or the other way round.
            let (mine, theirs, border) = if end(self, axis) == other.from[axis] {
                (self.size[axis] as i32 - 1, 0, other.from[axis])
            } else if end(other, axis) == self.from[axis] {
                (0, other.size[axis] as i32 - 1, self.from[axis])
            } else {
                continue;
            };
            let first = self.from[along].max(other.from[along]);
            let last = end(self, along).min(end(other, along));
            let height = |p: &NavPoly, across: i32, i: i32| {
                let i = i - p.from[along];
                if axis == 0 { p.height(across, i) } else { p.height(i, across) }
            };
            let mut open: Option<i32> = None;
            for i in first..=last {
                let is_open = i < last && (height(self, mine, i) - height(other, theirs, i)).abs() <= climb;
                match (open, is_open) {
                    (None, true) => open = Some(i),
                    (Some(start), false) => {
                        let point = |i: i32, cell: i32| {
                            let y = (height(self, mine, cell) + height(other, theirs, cell)) * 0.5;
                            let (across, i) = (border as f32 * self.cell, i as f32 * self.cell);
                            if axis == 0 { Vec3::new(across, y, i) } else { Vec3::new(i, y, across) }
                        };
                        found(point(start, start), point(i, i - 1));
                        open = None;
                    }
                    _ => {}
                }
            }
        }
    }
}
