//! 3D splines (Catmull-Rom, cubic Bézier, B-spline) with arc-length, twist-free frames, nearest point.
use aero_math::{Quat, Vec3};

/// Interpolation family used to evaluate a `Spline`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplineKind {
    CatmullRom,
    CubicBezier,
    CubicBSpline,
}

/// Orthonormal parallel-transport frame `(pos, right, up, forward)` along a spline.
#[derive(Clone, Copy, Debug)]
pub struct SplineFrame {
    pub position: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
}

/// 3D curve with precomputed arc-length lookup table for uniform-speed sampling.
#[derive(Clone, Debug)]
pub struct Spline {
    pub kind: SplineKind,
    pub points: Vec<Vec3>,
    pub closed: bool,
    lut_t: Vec<f32>,
    lut_s: Vec<f32>,
    pub total_length: f32,
}

impl Spline {
    pub fn new(kind: SplineKind, points: Vec<Vec3>, closed: bool, samples_per_seg: usize) -> Self {
        let mut s = Self {
            kind, points, closed, lut_t: vec![0.0], lut_s: vec![0.0], total_length: 0.0,
        };
        let segs = s.segment_count();
        if segs == 0 { return s; }
        let steps = (segs * samples_per_seg.max(4)).min(4096);
        let mut prev = s.eval_param(0.0);
        let mut acc = 0.0f32;
        s.lut_t.reserve(steps);
        s.lut_s.reserve(steps);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p = s.eval_param(t);
            acc += (p - prev).length();
            s.lut_t.push(t);
            s.lut_s.push(acc);
            prev = p;
        }
        s.total_length = acc;
        s
    }

    pub fn segment_count(&self) -> usize {
        let n = self.points.len();
        match self.kind {
            SplineKind::CatmullRom | SplineKind::CubicBSpline => {
                if self.closed { if n >= 3 { n } else { 0 } } else { n.saturating_sub(1) }
            }
            SplineKind::CubicBezier => {
                if n < 4 { 0 } else { (n - 1) / 3 }
            }
        }
    }

    /// Evaluates position at normalized curve parameter `t` in `[0, 1]`.
    pub fn eval_param(&self, t: f32) -> Vec3 {
        let segs = self.segment_count();
        if segs == 0 { return self.points.first().copied().unwrap_or(Vec3::ZERO); }
        let tc = if self.closed {
            let r = t % 1.0; if r < 0.0 { r + 1.0 } else { r }
        } else { t.clamp(0.0, 1.0) };
        let scaled = tc * segs as f32;
        let seg = (scaled.floor() as usize).min(segs - 1);
        let u = scaled - seg as f32;
        let get = |idx: isize| -> Vec3 {
            let n = self.points.len() as isize;
            if self.closed { self.points[idx.rem_euclid(n) as usize] }
            else { self.points[idx.clamp(0, n - 1) as usize] }
        };
        match self.kind {
            SplineKind::CatmullRom => {
                let (p0, p1, p2, p3) = (get(seg as isize - 1), get(seg as isize), get(seg as isize + 1), get(seg as isize + 2));
                let (u2, u3) = (u * u, u * u * u);
                0.5 * ((2.0 * p1) + (-p0 + p2) * u
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u3)
            }
            SplineKind::CubicBSpline => {
                let (p0, p1, p2, p3) = (get(seg as isize - 1), get(seg as isize), get(seg as isize + 1), get(seg as isize + 2));
                let (u2, u3) = (u * u, u * u * u);
                let b0 = (1.0 - u) * (1.0 - u) * (1.0 - u) / 6.0;
                let b1 = (3.0 * u3 - 6.0 * u2 + 4.0) / 6.0;
                let b2 = (-3.0 * u3 + 3.0 * u2 + 3.0 * u + 1.0) / 6.0;
                let b3 = u3 / 6.0;
                p0 * b0 + p1 * b1 + p2 * b2 + p3 * b3
            }
            SplineKind::CubicBezier => {
                let b = seg * 3;
                let (p0, p1, p2, p3) = (self.points[b], self.points[b + 1], self.points[b + 2], self.points[b + 3]);
                let inv = 1.0 - u;
                p0 * (inv * inv * inv)
                    + p1 * (3.0 * inv * inv * u)
                    + p2 * (3.0 * inv * u * u)
                    + p3 * (u * u * u)
            }
        }
    }

    /// Converts arc-length distance `s` (metres) to normalized parameter `t`.
    pub fn param_at_distance(&self, s: f32) -> f32 {
        if self.total_length <= 1e-6 || self.lut_s.len() < 2 { return 0.0; }
        let dist = if self.closed {
            let r = s % self.total_length; if r < 0.0 { r + self.total_length } else { r }
        } else { s.clamp(0.0, self.total_length) };
        let (mut lo, mut hi) = (0usize, self.lut_s.len() - 1);
        while hi - lo > 1 {
            let mid = (lo + hi) >> 1;
            if self.lut_s[mid] <= dist { lo = mid } else { hi = mid }
        }
        let span = (self.lut_s[hi] - self.lut_s[lo]).max(1e-7);
        let a = (dist - self.lut_s[lo]) / span;
        self.lut_t[lo] + (self.lut_t[hi] - self.lut_t[lo]) * a
    }

    pub fn sample_at_distance(&self, s: f32) -> Vec3 {
        self.eval_param(self.param_at_distance(s))
    }

    pub fn tangent_at_distance(&self, s: f32) -> Vec3 {
        let eps = (self.total_length * 0.001).max(1e-3);
        let a = self.sample_at_distance(s - eps);
        let b = self.sample_at_distance(s + eps);
        (b - a).normalize_or(-Vec3::Z)
    }

    /// Generates `count` evenly spaced twist-free parallel-transport (Bishop) frames along the spline.
    pub fn parallel_transport_frames(&self, count: usize) -> Vec<SplineFrame> {
        let n = count.max(2);
        let mut frames = Vec::with_capacity(n);
        let f0 = self.tangent_at_distance(0.0);
        let up_seed = if f0.dot(Vec3::Y).abs() > 0.95 { Vec3::X } else { Vec3::Y };
        let mut right = f0.cross(up_seed).normalize_or(Vec3::X);
        let mut up = right.cross(f0).normalize_or(Vec3::Y);
        let mut prev_f = f0;
        for i in 0..n {
            let dist = if self.closed {
                self.total_length * (i as f32 / n as f32)
            } else {
                self.total_length * (i as f32 / (n - 1) as f32)
            };
            let pos = self.sample_at_distance(dist);
            let fwd = self.tangent_at_distance(dist);
            if i > 0 {
                let q = Quat::from_to(prev_f, fwd);
                right = (q * right).normalize_or(right);
                up = right.cross(fwd).normalize_or(up);
                right = fwd.cross(up).normalize_or(right);
            }
            frames.push(SplineFrame { position: pos, right, up, forward: fwd });
            prev_f = fwd;
        }
        frames
    }

    /// Returns `(distance_along_spline, closest_point, distance_to_point)`.
    pub fn nearest_point(&self, target: Vec3) -> (f32, Vec3, f32) {
        let steps = self.lut_s.len().max(16);
        let mut best_s = 0.0f32;
        let mut best_d2 = f32::MAX;
        for i in 0..steps {
            let s = self.total_length * (i as f32 / (steps - 1).max(1) as f32);
            let d2 = (self.sample_at_distance(s) - target).length_squared();
            if d2 < best_d2 { best_d2 = d2; best_s = s; }
        }
        // Golden-section local refinement around best coarse sample.
        let half = self.total_length / steps as f32;
        let (mut lo, mut hi) = ((best_s - half).max(0.0), (best_s + half).min(self.total_length));
        for _ in 0..12 {
            let m1 = lo + (hi - lo) * 0.382;
            let m2 = lo + (hi - lo) * 0.618;
            if (self.sample_at_distance(m1) - target).length_squared()
                < (self.sample_at_distance(m2) - target).length_squared()
            { hi = m2; } else { lo = m1; }
        }
        let s = (lo + hi) * 0.5;
        let p = self.sample_at_distance(s);
        (s, p, (p - target).length())
    }
}
