//! Tiny 3D math matching `aero-math` conventions (right-handed, -Z forward, Y*X*Z Euler, reversed-Z).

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

/// Camera view parameters used for screen projection, picking, and gizmo overlays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamView {
    pub position: Vec3,
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub fov_rad: f32,
}

impl Default for CamView {
    fn default() -> Self {
        // Matches `Eye::default_view` in `aero-render`: looking at (0, 1, 0) from (6, 4.5, 9).
        let pos = Vec3::new(6.0, 4.5, 9.0);
        let dir = Vec3::new(0.0, 1.0, 0.0).sub(pos).normalize_or(Vec3::new(0.0, 0.0, -1.0));
        let yaw = (-dir.x).atan2(-dir.z).to_degrees();
        let pitch = dir.y.clamp(-1.0, 1.0).asin().to_degrees();
        Self { position: pos, yaw_deg: yaw, pitch_deg: pitch, fov_rad: 1.05 }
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
    pub fn from_affine(aff: Affine, fov_rad: f32) -> Self {
        let [yaw, pitch, _] = aff.rotation.to_euler_deg();
        Self { position: aff.position, yaw_deg: yaw, pitch_deg: pitch.clamp(-88.0, 88.0), fov_rad }
    }
    pub fn focus_on(&mut self, target: Vec3, distance: f32) {
        let fwd = self.forward();
        self.position = target.sub(fwd.mul(distance.max(1.5)));
    }
    /// Projects a world point to viewport pixel coordinates `(x, y, depth)` inside `(w, h)`.
    /// Returns `None` if behind the camera.
    pub fn project(&self, world: Vec3, w: f32, h: f32) -> Option<[f32; 3]> {
        if w <= 1.0 || h <= 1.0 { return None; }
        let local = self.rotation().conjugate().rot(world.sub(self.position));
        let depth = -local.z;
        if depth <= 0.05 { return None; }
        let f = 1.0 / (self.fov_rad * 0.5).tan();
        let aspect = w / h;
        let ndc_x = (local.x * f / aspect) / depth;
        let ndc_y = -(local.y * f) / depth;
        Some([(ndc_x * 0.5 + 0.5) * w, (ndc_y * 0.5 + 0.5) * h, depth])
    }
    /// Casts a unit world-space ray from viewport pixel `(px, py)` inside `(w, h)`.
    pub fn ray(&self, px: f32, py: f32, w: f32, h: f32) -> (Vec3, Vec3) {
        let f = 1.0 / (self.fov_rad * 0.5).tan();
        let aspect = if h > 0.0 { w / h } else { 1.0 };
        let ndc_x = (px / w.max(1.0)) * 2.0 - 1.0;
        let ndc_y = -((py / h.max(1.0)) * 2.0 - 1.0);
        let cam_dir = Vec3::new(ndc_x * aspect / f, ndc_y / f, -1.0).normalize_or(Vec3::new(0.0, 0.0, -1.0));
        (self.position, self.rotation().rot(cam_dir))
    }
    /// Intersects a viewport ray with the `y = height` horizontal plane, clamped to sane range.
    pub fn ray_to_plane(&self, px: f32, py: f32, w: f32, h: f32, height: f32) -> Option<Vec3> {
        let (o, d) = self.ray(px, py, w, h);
        if d.y.abs() < 1e-4 { return None; }
        let t = (height - o.y) / d.y;
        if !(0.05..=200.0).contains(&t) { return None; }
        Some(o.add(d.mul(t)))
    }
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
