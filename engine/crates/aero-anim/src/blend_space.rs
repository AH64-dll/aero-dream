//! 1D and 2D blend spaces with Bowyer-Watson triangulation and walk-cycle phase synchronization.
use crate::skeleton::AnimError;
use aero_math::Vec2;

/// 1D blend space mapping a scalar parameter to at most two weighted clips.
#[derive(Clone, Debug)]
pub struct BlendSpace1D {
    samples: Vec<(f32, usize)>,
}

impl BlendSpace1D {
    pub fn new(mut samples: Vec<(f32, usize)>) -> Result<Self, AnimError> {
        if samples.is_empty() {
            return Err(AnimError::new("1D blend space requires at least one sample"));
        }
        if samples.iter().any(|(x, _)| !x.is_finite()) {
            return Err(AnimError::new("1D blend space contains non-finite coordinate"));
        }
        samples.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Ok(Self { samples })
    }

    /// Returns `[(clip_a, weight_a), (clip_b, weight_b)]` summing to 1.
    pub fn weights(&self, param: f32) -> [(usize, f32); 2] {
        let p = if param.is_finite() { param } else { self.samples[0].0 };
        let n = self.samples.len();
        if n == 1 || p <= self.samples[0].0 {
            return [(self.samples[0].1, 1.0), (self.samples[0].1, 0.0)];
        }
        if p >= self.samples[n - 1].0 {
            return [(self.samples[n - 1].1, 1.0), (self.samples[n - 1].1, 0.0)];
        }
        for i in 0..(n - 1) {
            let (x0, c0) = self.samples[i];
            let (x1, c1) = self.samples[i + 1];
            if p >= x0 && p <= x1 {
                let span = x1 - x0;
                let t = if span > 1e-8 { (p - x0) / span } else { 0.0 };
                return [(c0, 1.0 - t), (c1, t)];
            }
        }
        [(self.samples[0].1, 1.0), (self.samples[0].1, 0.0)]
    }
}

/// 2D blend space using barycentric triangle weights with closest-segment fallback outside hull.
#[derive(Clone, Debug)]
pub struct BlendSpace2D {
    points: Vec<(Vec2, usize)>,
    triangles: Vec<[usize; 3]>,
}

impl BlendSpace2D {
    pub fn new(points: Vec<(Vec2, usize)>) -> Result<Self, AnimError> {
        if points.is_empty() {
            return Err(AnimError::new("2D blend space requires at least one point"));
        }
        if points.iter().any(|(p, _)| !p.is_finite()) {
            return Err(AnimError::new("2D blend space contains non-finite coordinate"));
        }
        let triangles = triangulate_bowyer_watson(&points);
        Ok(Self { points, triangles })
    }

    /// Returns up to three `(clip_index, weight)` pairs whose weights sum to 1.
    pub fn weights(&self, param: Vec2) -> [(usize, f32); 3] {
        let p = if param.is_finite() { param } else { self.points[0].0 };
        if self.points.len() == 1 {
            let c = self.points[0].1;
            return [(c, 1.0), (c, 0.0), (c, 0.0)];
        }
        for &[i0, i1, i2] in &self.triangles {
            let (a, b, c) = (self.points[i0].0, self.points[i1].0, self.points[i2].0);
            if let Some((u, v, w)) = barycentric(p, a, b, c) {
                if u >= -1e-4 && v >= -1e-4 && w >= -1e-4 {
                    let (u, v, w) = (u.max(0.0), v.max(0.0), w.max(0.0));
                    let sum = (u + v + w).max(1e-8);
                    return [
                        (self.points[i0].1, u / sum),
                        (self.points[i1].1, v / sum),
                        (self.points[i2].1, w / sum),
                    ];
                }
            }
        }
        let mut best_d2 = f32::MAX;
        let mut best = [(self.points[0].1, 1.0), (self.points[0].1, 0.0), (self.points[0].1, 0.0)];
        for i in 0..self.points.len() {
            for j in (i + 1)..self.points.len() {
                let (a, b) = (self.points[i].0, self.points[j].0);
                let ab = b - a;
                let len2 = ab.length_squared();
                let t = if len2 > 1e-10 { ((p - a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let d2 = (a + ab * t - p).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = [(self.points[i].1, 1.0 - t), (self.points[j].1, t), (self.points[i].1, 0.0)];
                }
            }
        }
        if best[1].1 > best[0].1 { best.swap(0, 1); }
        best
    }
}

fn barycentric(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> Option<(f32, f32, f32)> {
    let denom = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
    if denom.abs() < 1e-8 {
        return None;
    }
    let u = ((b.y - c.y) * (p.x - c.x) + (c.x - b.x) * (p.y - c.y)) / denom;
    let v = ((c.y - a.y) * (p.x - c.x) + (a.x - c.x) * (p.y - c.y)) / denom;
    Some((u, v, 1.0 - u - v))
}

fn triangulate_bowyer_watson(pts: &[(Vec2, usize)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let mut min_p = Vec2::splat(f32::MAX);
    let mut max_p = Vec2::splat(f32::MIN);
    for &(p, _) in pts {
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let center = (min_p + max_p) * 0.5;
    let span = (max_p.x - min_p.x).max(max_p.y - min_p.y).max(1.0) * 10.0;
    let mut all: Vec<Vec2> = pts.iter().map(|&(p, _)| p).collect();
    all.push(center + Vec2::new(-span, -span));
    all.push(center + Vec2::new(span * 3.0, -span));
    all.push(center + Vec2::new(0.0, span * 3.0));
    let mut tris = vec![[n, n + 1, n + 2]];
    for i in 0..n {
        let p = all[i];
        let mut bad = Vec::new();
        for (ti, &[a, b, c]) in tris.iter().enumerate() {
            if in_circumcircle(p, all[a], all[b], all[c]) {
                bad.push(ti);
            }
        }
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for &ti in &bad {
            let [a, b, c] = tris[ti];
            for e in [(a, b), (b, c), (c, a)] {
                if let Some(pos) = edges.iter().position(|&(u, v)| u == e.1 && v == e.0) {
                    edges.swap_remove(pos);
                } else {
                    edges.push(e);
                }
            }
        }
        for ti in bad.into_iter().rev() {
            tris.swap_remove(ti);
        }
        for (u, v) in edges {
            tris.push([u, v, i]);
        }
    }
    tris.retain(|&[a, b, c]| {
        a < n && b < n && c < n && ((all[b] - all[a]).cross(all[c] - all[a])).abs() > 1e-9
    });
    tris
}

fn in_circumcircle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let orient = (b - a).cross(c - a);
    if orient.abs() <= 1e-12 {
        return false;
    }
    let (ax, ay) = (a.x - p.x, a.y - p.y);
    let (bx, by) = (b.x - p.x, b.y - p.y);
    let (cx, cy) = (c.x - p.x, c.y - p.y);
    let det = (ax * ax + ay * ay) * (bx * cy - cx * by)
        - (bx * bx + by * by) * (ax * cy - cx * ay)
        + (cx * cx + cy * cy) * (ax * by - bx * ay);
    if orient > 0.0 { det > 0.0 } else { det < 0.0 }
}

/// Phase synchronizer keeping walk/run cycles aligned across different clip durations.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyncGroup {
    pub phase: f32,
}

impl SyncGroup {
    /// Advances normalized phase `[0, 1)` by `dt` using the weighted duration of active clips.
    pub fn advance(&mut self, dt: f32, weighted_duration: f32) {
        if !dt.is_finite() || !weighted_duration.is_finite() || weighted_duration <= 1e-6 {
            return;
        }
        let base = if self.phase.is_finite() { self.phase } else { 0.0 };
        let next = base + dt / weighted_duration;
        self.phase = next - next.floor();
    }

    pub fn clip_time(&self, clip_duration: f32) -> f32 {
        self.phase * clip_duration.max(0.0)
    }
}
