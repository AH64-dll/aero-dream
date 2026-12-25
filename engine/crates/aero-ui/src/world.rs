//! In-world 3D UI panel transform and ray-plane hit testing.
use aero_math::{Mat4, Quat, Ray, Vec2, Vec3};

/// Places a 2D UI tree onto a flat rectangle in 3D world space (right-handed, Y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldPanel {
    pub origin: Vec3,
    pub rotation: Quat,
    /// Panel dimensions in metres `(width, height)`.
    pub size_m: Vec2,
    /// Virtual pixel resolution `(width, height)` mapped onto `size_m`.
    pub resolution: Vec2,
    pub double_sided: bool,
}

impl WorldPanel {
    pub fn new(origin: Vec3, rotation: Quat, size_m: Vec2, resolution: Vec2) -> Self {
        Self { origin, rotation, size_m, resolution, double_sided: false }
    }

    pub fn right(&self) -> Vec3 {
        self.rotation * Vec3::new(1.0, 0.0, 0.0)
    }

    pub fn up(&self) -> Vec3 {
        self.rotation * Vec3::new(0.0, 1.0, 0.0)
    }

    pub fn normal(&self) -> Vec3 {
        self.rotation * Vec3::new(0.0, 0.0, 1.0)
    }

    /// Matrix transforming normalized panel coords `(0..resolution.x, 0..resolution.y, 0)` to world.
    pub fn pixel_to_world_matrix(&self) -> Mat4 {
        let sx = self.size_m.x / self.resolution.x.max(1.0);
        let sy = -self.size_m.y / self.resolution.y.max(1.0);
        let r = self.right() * sx;
        let u = self.up() * sy;
        let n = self.normal();
        let top_left = self.origin - self.right() * (self.size_m.x * 0.5) + self.up() * (self.size_m.y * 0.5);
        Mat4 { x: r.extend(0.0), y: u.extend(0.0), z: n.extend(0.0), w: top_left.extend(1.0) }
    }

    /// Map a 2D UI pixel coordinate to a 3D world-space position.
    pub fn pixel_to_world(&self, px: Vec2) -> Vec3 {
        let u = px.x / self.resolution.x.max(1.0) - 0.5;
        let v = 0.5 - px.y / self.resolution.y.max(1.0);
        self.origin + self.right() * (u * self.size_m.x) + self.up() * (v * self.size_m.y)
    }

    /// Intersect a world-space ray with the panel; returns `(distance, pixel_pos)` if hit.
    pub fn intersect_ray(&self, ray: Ray) -> Option<(f32, Vec2)> {
        let n = self.normal();
        let denom = n.dot(ray.direction);
        if denom.abs() < 1e-6 || (!self.double_sided && denom > 0.0) {
            return None;
        }
        let t = n.dot(self.origin - ray.origin) / denom;
        if t < 0.0 {
            return None;
        }
        let hit = ray.origin + ray.direction * t;
        let rel = hit - self.origin;
        let lx = rel.dot(self.right());
        let ly = rel.dot(self.up());
        let hw = self.size_m.x * 0.5;
        let hh = self.size_m.y * 0.5;
        if lx < -hw || lx > hw || ly < -hh || ly > hh {
            return None;
        }
        let px = ((lx + hw) / self.size_m.x.max(1e-6)) * self.resolution.x;
        let py = ((hh - ly) / self.size_m.y.max(1e-6)) * self.resolution.y;
        Some((t, Vec2::new(px, py)))
    }
}
