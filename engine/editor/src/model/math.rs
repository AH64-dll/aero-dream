//! 3D math matching `aero-math` conventions (right-handed, -Z forward, Y*X*Z Euler, reversed-Z).

use aero_live::view::Eyes;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const ONE: Self = Self::new(1.0, 1.0, 1.0);
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);
    pub const Z: Self = Self::new(0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    pub fn from_array(a: [f32; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    pub fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
    pub fn mul_comp(self, o: Self) -> Self {
        Self::new(self.x * o.x, self.y * o.y, self.z * o.z)
    }
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn normalize_or(self, fallback: Self) -> Self {
        let l = self.len();
        if l > 1e-6 && l.is_finite() { self.mul(1.0 / l) } else { fallback }
    }
    pub fn lerp(self, o: Self, t: f32) -> Self {
        self.add(o.sub(self).mul(t.clamp(0.0, 1.0)))
    }
    pub fn snapped(self, step: f32) -> Self {
        if step <= 0.0 { return self; }
        Self::new(snap_f32(self.x, step), snap_f32(self.y, step), snap_f32(self.z, step))
    }
    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

pub fn snap_f32(v: f32, step: f32) -> f32 {
    if step <= 0.0 { v } else { (v / step).round() * step }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Quat {
    pub const IDENTITY: Self = Self { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

    pub fn from_array(a: [f32; 4]) -> Self {
        Self { x: a[0], y: a[1], z: a[2], w: a[3] }
    }
    pub fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        let (s, c) = (angle * 0.5).sin_cos();
        let a = axis.normalize_or(Vec3::Y);
        Self { x: a.x * s, y: a.y * s, z: a.z * s, w: c }
    }
    /// Matches `aero_math::Quat::from_euler`: yaw (Y), pitch (X), roll (Z) in radians.
    pub fn from_euler(yaw: f32, pitch: f32, roll: f32) -> Self {
        Self::from_axis_angle(Vec3::Y, yaw)
            .mul(Self::from_axis_angle(Vec3::X, pitch))
            .mul(Self::from_axis_angle(Vec3::Z, roll))
            .normalize()
    }
    pub fn from_euler_deg(deg: [f32; 3]) -> Self {
        Self::from_euler(deg[0].to_radians(), deg[1].to_radians(), deg[2].to_radians())
    }
    pub fn to_euler_deg(self) -> [f32; 3] {
        let (x, y, z) = (self.rot(Vec3::X), self.rot(Vec3::Y), self.rot(Vec3::Z));
        let level = (x.y * x.y + y.y * y.y).sqrt();
        let pitch = (-z.y).atan2(level);
        if level < 1e-4 {
            return [(-x.z).atan2(x.x).to_degrees(), pitch.to_degrees(), 0.0];
        }
        [z.x.atan2(z.z).to_degrees(), pitch.to_degrees(), x.y.atan2(y.y).to_degrees()]
    }
    pub fn normalize(self) -> Self {
        let l = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if l > 1e-12 && l.is_finite() {
            Self { x: self.x / l, y: self.y / l, z: self.z / l, w: self.w / l }
        } else {
            Self::IDENTITY
        }
    }
    pub fn conjugate(self) -> Self {
        Self { x: -self.x, y: -self.y, z: -self.z, w: self.w }
    }
    pub fn mul(self, o: Self) -> Self {
        Self {
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        }
    }
    pub fn rot(self, v: Vec3) -> Vec3 {
        let q = Vec3::new(self.x, self.y, self.z);
        let t = q.cross(v).mul(2.0);
        v.add(t.mul(self.w)).add(q.cross(t))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Affine {
    fn default() -> Self {
        Self { position: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE }
    }
}

impl Affine {
    pub fn child(self, c: Affine) -> Affine {
        Affine {
            position: self.position.add(self.rotation.rot(c.position.mul_comp(self.scale))),
            rotation: self.rotation.mul(c.rotation).normalize(),
            scale: self.scale.mul_comp(c.scale),
        }
    }
}

/// Interactive editor camera state, converted directly to `aero_live::view::Eyes`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamView {
    pub position: Vec3,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub fov_rad: f32,
    /// Height in metres of an orthographic view, or `0.0` for perspective.
    pub flat: f32,
    pub orbit_pivot: Vec3,
    pub orbit_dist: f32,
    pub fly_speed: f32,
}

impl Default for CamView {
    fn default() -> Self {
        let pos = Vec3::new(6.0, 4.5, 9.0);
        let target = Vec3::new(0.0, 1.0, 0.0);
        let delta = target.sub(pos);
        let dist = delta.len().max(1.5);
        let dir = delta.mul(1.0 / dist);
        let yaw = (-dir.x).atan2(-dir.z).to_degrees();
        let pitch = dir.y.clamp(-1.0, 1.0).asin().to_degrees();
        Self {
            position: pos,
            yaw_deg: yaw,
            pitch_deg: pitch,
            fov_rad: 1.05,
            flat: 0.0,
            orbit_pivot: target,
            orbit_dist: dist,
            fly_speed: 6.0,
        }
    }
}

impl CamView {
    pub fn rotation(&self) -> Quat {
        Quat::from_euler(self.yaw_deg.to_radians(), self.pitch_deg.to_radians(), 0.0)
    }
    pub fn forward(&self) -> Vec3 {
        self.rotation().rot(Vec3::new(0.0, 0.0, -1.0))
    }
    pub fn right(&self) -> Vec3 {
        self.rotation().rot(Vec3::X)
    }
    pub fn up(&self) -> Vec3 {
        self.rotation().rot(Vec3::Y)
    }
    pub fn to_eyes(&self) -> Eyes {
        Eyes {
            position: self.position.to_array(),
            rotation: self.rotation().normalize().to_array(),
            angle: self.fov_rad.clamp(0.05, 2.8),
            flat: self.flat.max(0.0),
        }
    }
    pub fn from_eyes(eyes: Eyes) -> Self {
        let q = Quat::from_array(eyes.rotation).normalize();
        let [yaw, pitch, _] = q.to_euler_deg();
        let pos = Vec3::from_array(eyes.position);
        let fwd = q.rot(Vec3::new(0.0, 0.0, -1.0));
        let dist = 8.0;
        Self {
            position: pos,
            yaw_deg: yaw,
            pitch_deg: pitch.clamp(-89.0, 89.0),
            fov_rad: if eyes.angle.is_finite() && eyes.angle >= 0.05 { eyes.angle } else { 1.05 },
            flat: eyes.flat.max(0.0),
            orbit_pivot: pos.add(fwd.mul(dist)),
            orbit_dist: dist,
            fly_speed: 6.0,
        }
    }
    pub fn focus_on(&mut self, target: Vec3, distance: f32) {
        let dist = distance.max(1.5);
        self.orbit_pivot = target;
        self.orbit_dist = dist;
        if self.flat > 0.0 {
            self.flat = (dist * 1.1).clamp(1.0, 500.0);
        }
        self.position = target.sub(self.forward().mul(dist));
    }
    /// Sets view direction along a principal axis (`1` front, `3` right, `7` top).
    pub fn align_axis(&mut self, yaw_deg: f32, pitch_deg: f32) {
        let pivot = self.orbit_pivot;
        let dist = self.orbit_dist.max(2.0);
        self.yaw_deg = yaw_deg;
        self.pitch_deg = pitch_deg.clamp(-89.0, 89.0);
        self.position = pivot.sub(self.forward().mul(dist));
    }
    pub fn toggle_flat(&mut self) {
        if self.flat > 0.0 {
            self.flat = 0.0;
        } else {
            let h = 2.0 * self.orbit_dist.max(1.0) * (self.fov_rad * 0.5).tan();
            self.flat = h.clamp(1.0, 500.0);
        }
    }
    pub fn orbit_around(&mut self, yaw_deg: f32, pitch_deg: f32) {
        self.yaw_deg = yaw_deg;
        self.pitch_deg = pitch_deg.clamp(-89.0, 89.0);
        self.position = self.orbit_pivot.sub(self.forward().mul(self.orbit_dist.max(0.5)));
    }
    pub fn dolly(&mut self, amount: f32) {
        if self.flat > 0.0 {
            let factor = (1.0 - amount * 0.08).clamp(0.5, 1.8);
            self.flat = (self.flat * factor).clamp(0.4, 1000.0);
            self.orbit_dist = (self.orbit_dist * factor).clamp(0.5, 500.0);
            self.position = self.orbit_pivot.sub(self.forward().mul(self.orbit_dist));
        } else {
            let step = amount * (self.orbit_dist * 0.14).clamp(0.25, 6.0);
            self.position = self.position.add(self.forward().mul(step));
            self.orbit_dist = self.orbit_pivot.sub(self.position).len().max(0.5);
        }
    }
    #[allow(dead_code)]
    pub fn pan(&mut self, right_units: f32, up_units: f32) {
        let delta = self.right().mul(right_units).add(self.up().mul(up_units));
        self.position = self.position.add(delta);
        self.orbit_pivot = self.orbit_pivot.add(delta);
    }
    /// Projects a world point using this camera (perspective or flat).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn project(&self, world: Vec3, w: f32, h: f32) -> Option<[f32; 3]> {
        project_eyes(&self.to_eyes(), world, w, h)
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn ray_to_plane(&self, px: f32, py: f32, w: f32, h: f32, height: f32) -> Option<Vec3> {
        let (o, d) = ray_eyes(&self.to_eyes(), px, py, w, h);
        ray_plane_hit(o, d, Vec3::new(0.0, height, 0.0), Vec3::Y)
    }
}

/// Projects a world point to viewport coordinates `(x, y, depth)` from the exact `Frame::eyes`.
/// Supports both perspective (`flat == 0`) and orthographic (`flat > 0`).
pub fn project_eyes(eyes: &Eyes, world: Vec3, w: f32, h: f32) -> Option<[f32; 3]> {
    if w <= 1.0 || h <= 1.0 { return None; }
    let pos = Vec3::from_array(eyes.position);
    let rot = Quat::from_array(eyes.rotation).normalize();
    let local = rot.conjugate().rot(world.sub(pos));
    let depth = -local.z;
    let aspect = w / h;
    if eyes.flat > 0.0 {
        if depth <= -500.0 { return None; }
        let half_h = eyes.flat * 0.5;
        let half_w = half_h * aspect;
        let ndc_x = local.x / half_w.max(1e-4);
        let ndc_y = -local.y / half_h.max(1e-4);
        return Some([(ndc_x * 0.5 + 0.5) * w, (ndc_y * 0.5 + 0.5) * h, depth.max(0.1)]);
    }
    if depth <= 0.05 { return None; }
    let f = 1.0 / (eyes.angle.clamp(0.05, 2.8) * 0.5).tan();
    let ndc_x = (local.x * f / aspect) / depth;
    let ndc_y = -(local.y * f) / depth;
    Some([(ndc_x * 0.5 + 0.5) * w, (ndc_y * 0.5 + 0.5) * h, depth])
}

/// World-space ray `(origin, unit_dir)` from viewport pixel `(px, py)` inside `(w, h)`.
pub fn ray_eyes(eyes: &Eyes, px: f32, py: f32, w: f32, h: f32) -> (Vec3, Vec3) {
    let pos = Vec3::from_array(eyes.position);
    let rot = Quat::from_array(eyes.rotation).normalize();
    let aspect = if h > 0.0 { w / h } else { 1.0 };
    let ndc_x = (px / w.max(1.0)) * 2.0 - 1.0;
    let ndc_y = -((py / h.max(1.0)) * 2.0 - 1.0);
    if eyes.flat > 0.0 {
        let half_h = eyes.flat * 0.5;
        let local_o = Vec3::new(ndc_x * half_h * aspect, ndc_y * half_h, 0.0);
        let origin = pos.add(rot.rot(local_o));
        let dir = rot.rot(Vec3::new(0.0, 0.0, -1.0));
        return (origin, dir);
    }
    let f = 1.0 / (eyes.angle.clamp(0.05, 2.8) * 0.5).tan();
    let cam_dir = Vec3::new(ndc_x * aspect / f, ndc_y / f, -1.0).normalize_or(Vec3::new(0.0, 0.0, -1.0));
    (pos, rot.rot(cam_dir))
}

/// World-space metres per logical pixel at `depth` from camera.
pub fn world_units_per_px(eyes: &Eyes, depth: f32, h: f32) -> f32 {
    if eyes.flat > 0.0 {
        eyes.flat / h.max(1.0)
    } else {
        2.0 * depth.max(0.1) * (eyes.angle.clamp(0.05, 2.8) * 0.5).tan() / h.max(1.0)
    }
}

/// Closest parameter `t` along line `(axis_origin, axis_dir)` to ray `(ray_o, ray_d)`.
pub fn closest_axis_param(ray_o: Vec3, ray_d: Vec3, axis_origin: Vec3, axis_dir: Vec3) -> Option<f32> {
    let u = axis_dir.normalize_or(Vec3::X);
    let v = ray_d.normalize_or(Vec3::new(0.0, 0.0, -1.0));
    let w0 = axis_origin.sub(ray_o);
    let b = u.dot(v);
    let denom = 1.0 - b * b;
    if denom.abs() < 1e-4 {
        return None;
    }
    let d = u.dot(w0);
    let e = v.dot(w0);
    let t = (b * e - d) / denom;
    t.is_finite().then_some(t)
}

/// Intersects a ray with an arbitrary plane `(plane_origin, plane_normal)`.
pub fn ray_plane_hit(ray_o: Vec3, ray_d: Vec3, plane_origin: Vec3, plane_normal: Vec3) -> Option<Vec3> {
    let n = plane_normal.normalize_or(Vec3::Y);
    let denom = ray_d.dot(n);
    if denom.abs() < 1e-4 { return None; }
    let t = plane_origin.sub(ray_o).dot(n) / denom;
    if !t.is_finite() || t < -200.0 || t > 500.0 { return None; }
    Some(ray_o.add(ray_d.mul(t)))
}

/// Computes the exact letterboxed `[x, y, w, h]` rect of an image fitted inside a container.
pub fn fit_rect(box_w: f32, box_h: f32, img_w: f32, img_h: f32) -> [f32; 4] {
    if box_w <= 0.0 || box_h <= 0.0 || img_w <= 0.0 || img_h <= 0.0 {
        return [0.0, 0.0, box_w.max(0.0), box_h.max(0.0)];
    }
    let scale = (box_w / img_w).min(box_h / img_h);
    let w = img_w * scale;
    let h = img_h * scale;
    [(box_w - w) * 0.5, (box_h - h) * 0.5, w, h]
}

/// Shortest distance from point `p` to line segment `a..b` in 2D.
pub fn dist_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    if len2 < 1e-4 {
        return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt();
    }
    let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0);
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()
}

/// Returns whether point `p` lies inside the 2D convex quad `q` (using cross-product signs).
pub fn point_in_quad(p: [f32; 2], q: [[f32; 2]; 4]) -> bool {
    let mut pos = false;
    let mut neg = false;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        if cross > 0.0 { pos = true; }
        if cross < 0.0 { neg = true; }
        if pos && neg { return false; }
    }
    true
}
