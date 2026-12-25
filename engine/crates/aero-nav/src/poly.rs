//! Navigation polygon geometry, point projection, and interior height detail sampling.
use aero_math::{Aabb, Vec2, Vec3};

pub const MAX_VERTS_PER_POLY: usize = 6;

/// Global identifier for one polygon inside a `NavMesh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PolyRef {
    pub tile: u32,
    pub poly: u32,
}

/// Adjacency edge leaving one vertex edge of a convex polygon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolyNeighbor {
    pub target: PolyRef,
    pub target_edge: u8,
}

/// Convex walkable polygon belonging to a `NavTile`, with sampled interior height detail.
#[derive(Clone, Debug)]
pub struct NavPoly {
    pub verts: Vec<Vec3>,
    pub neighbors: Vec<Option<PolyNeighbor>>,
    pub area: u8,
    pub center: Vec3,
    pub bounds: Aabb,
    pub detail_points: Vec<Vec3>,
}

impl NavPoly {
    pub fn new(verts: Vec<Vec3>, area: u8) -> Self {
        let len = verts.len();
        let mut sum = Vec3::ZERO;
        let mut bounds = Aabb::EMPTY;
        for &v in &verts {
            sum += v;
            bounds.min = bounds.min.min(v);
            bounds.max = bounds.max.max(v);
        }
        let center = if len > 0 { sum / (len as f32) } else { Vec3::ZERO };
        Self { verts, neighbors: vec![None; len], area, center, bounds, detail_points: Vec::new() }
    }

    pub fn area_xz(&self) -> f32 {
        let n = self.verts.len();
        if n < 3 { return 0.0; }
        let mut sum = 0.0f32;
        let p0 = self.verts[0].xz();
        for i in 1..(n - 1) {
            sum += (self.verts[i].xz() - p0).cross(self.verts[i + 1].xz()).abs() * 0.5;
        }
        sum
    }

    pub fn contains_xz(&self, p: Vec2) -> bool {
        let n = self.verts.len();
        if n < 3 { return false; }
        let (mut pos, mut neg) = (false, false);
        for i in 0..n {
            let a = self.verts[i].xz();
            let b = self.verts[(i + 1) % n].xz();
            let c = (b - a).cross(p - a);
            if c > 1e-5 { pos = true; } else if c < -1e-5 { neg = true; }
            if pos && neg { return false; }
        }
        true
    }

    /// Projects `p` onto the polygon in XZ and returns the closest point using height detail.
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        let n = self.verts.len();
        if n == 0 { return p; }
        if n == 1 { return self.verts[0]; }
        if self.contains_xz(p.xz()) {
            return Vec3::new(p.x, self.sample_height(p.xz()), p.z);
        }
        let mut best = self.verts[0];
        let mut best_d2 = f32::MAX;
        for i in 0..n {
            let a = self.verts[i];
            let b = self.verts[(i + 1) % n];
            let ab = b.xz() - a.xz();
            let len2 = ab.length_squared();
            let t = if len2 > 1e-10 { ((p.xz() - a.xz()).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let cand = a.lerp(b, t);
            let d2 = (cand.xz() - p.xz()).length_squared();
            if d2 < best_d2 { best_d2 = d2; best = cand; }
        }
        best
    }

    /// Samples exact height using inverse-distance^4 over interior detail points, else plane.
    pub fn sample_height(&self, xz: Vec2) -> f32 {
        if !self.detail_points.is_empty() {
            let (mut wsum, mut ysum) = (0.0f32, 0.0f32);
            for &dp in &self.detail_points {
                let d2 = (dp.xz() - xz).length_squared();
                if d2 < 1e-6 { return dp.y; }
                let w = 1.0 / (d2 * d2);
                ysum += dp.y * w;
                wsum += w;
            }
            if wsum > 1e-8 { return ysum / wsum; }
        }
        let n = self.verts.len();
        if n == 0 { return 0.0; }
        if n < 3 { return self.center.y; }
        let a = self.verts[0];
        for i in 1..(n - 1) {
            let (b, c) = (self.verts[i], self.verts[i + 1]);
            let (v0x, v0z) = (b.x - a.x, b.z - a.z);
            let (v1x, v1z) = (c.x - a.x, c.z - a.z);
            let (v2x, v2z) = (xz.x - a.x, xz.y - a.z);
            let det = v0x * v1z - v1x * v0z;
            if det.abs() < 1e-8 { continue; }
            let u = (v2x * v1z - v1x * v2z) / det;
            let v = (v0x * v2z - v2x * v0z) / det;
            if u >= -1e-3 && v >= -1e-3 && u + v <= 1.001 {
                return a.y + (b.y - a.y) * u + (c.y - a.y) * v;
            }
        }
        self.center.y
    }
}
