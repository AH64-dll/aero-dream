use crate::{tan, Quat, Vec3, Vec4};
use std::ops::Mul;

/// Three columns.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat3 {
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}

impl Mat3 {
    pub const IDENTITY: Self = Self::diagonal(Vec3::ONE);

    pub const fn diagonal(d: Vec3) -> Self {
        Self { x: Vec3::new(d.x, 0.0, 0.0), y: Vec3::new(0.0, d.y, 0.0), z: Vec3::new(0.0, 0.0, d.z) }
    }
    pub fn from_quat(q: Quat) -> Self {
        let (x2, y2, z2) = (q.x + q.x, q.y + q.y, q.z + q.z);
        let (xx, yy, zz) = (q.x * x2, q.y * y2, q.z * z2);
        let (xy, xz, yz) = (q.x * y2, q.x * z2, q.y * z2);
        let (wx, wy, wz) = (q.w * x2, q.w * y2, q.w * z2);
        Self {
            x: Vec3::new(1.0 - yy - zz, xy + wz, xz - wy),
            y: Vec3::new(xy - wz, 1.0 - xx - zz, yz + wx),
            z: Vec3::new(xz + wy, yz - wx, 1.0 - xx - yy),
        }
    }
    pub fn transpose(self) -> Self {
        Self {
            x: Vec3::new(self.x.x, self.y.x, self.z.x),
            y: Vec3::new(self.x.y, self.y.y, self.z.y),
            z: Vec3::new(self.x.z, self.y.z, self.z.z),
        }
    }
    pub fn determinant(self) -> f32 {
        self.x.dot(self.y.cross(self.z))
    }
    /// All zeros if there is no inverse.
    pub fn inverse(self) -> Self {
        let d = self.determinant();
        let s = if d != 0.0 { 1.0 / d } else { 0.0 };
        Self { x: self.y.cross(self.z) * s, y: self.z.cross(self.x) * s, z: self.x.cross(self.y) * s }.transpose()
    }
}

impl Mul<Vec3> for Mat3 {
    type Output = Vec3;
    fn mul(self, v: Vec3) -> Vec3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }
}

impl Mul for Mat3 {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self { x: self * o.x, y: self * o.y, z: self * o.z }
    }
}

/// Position, rotation and one scale per axis: where a thing is.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Affine {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine {
    pub const IDENTITY: Self = Self { position: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE };

    pub fn at(position: Vec3) -> Self {
        Self { position, ..Self::IDENTITY }
    }
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.position + self.rotation * (p * self.scale)
    }
    pub fn direction(&self, d: Vec3) -> Vec3 {
        self.rotation * d
    }
    /// The point in this thing's own space. Every scale has to be nonzero.
    pub fn inverse_point(&self, p: Vec3) -> Vec3 {
        let v = self.rotation.conjugate() * (p - self.position);
        Vec3::new(v.x / self.scale.x, v.y / self.scale.y, v.z / self.scale.z)
    }
    /// Where a child is in the world. A child that is turned inside an uneven scale comes out without shear.
    pub fn child(&self, c: &Affine) -> Affine {
        Affine { position: self.point(c.position), rotation: self.rotation * c.rotation, scale: self.scale * c.scale }
    }
    pub fn lerp(&self, o: &Affine, t: f32) -> Affine {
        Affine {
            position: self.position.lerp(o.position, t),
            rotation: self.rotation.nlerp(o.rotation, t),
            scale: self.scale.lerp(o.scale, t),
        }
    }
    pub fn matrix(&self) -> Mat4 {
        let m = Mat3::from_quat(self.rotation);
        Mat4 {
            x: (m.x * self.scale.x).extend(0.0),
            y: (m.y * self.scale.y).extend(0.0),
            z: (m.z * self.scale.z).extend(0.0),
            w: self.position.extend(1.0),
        }
    }
}

/// Four columns.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Mat4 {
    pub x: Vec4,
    pub y: Vec4,
    pub z: Vec4,
    pub w: Vec4,
}

impl Mat4 {
    pub const IDENTITY: Self = Self {
        x: Vec4::new(1.0, 0.0, 0.0, 0.0),
        y: Vec4::new(0.0, 1.0, 0.0, 0.0),
        z: Vec4::new(0.0, 0.0, 1.0, 0.0),
        w: Vec4::new(0.0, 0.0, 0.0, 1.0),
    };

    /// Vulkan clip space with the far plane at infinity: depth is 1 at `near` and 0 far away. Y points down on screen.
    pub fn perspective(vertical_angle: f32, aspect: f32, near: f32) -> Self {
        let f = 1.0 / tan(vertical_angle * 0.5);
        Self {
            x: Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            y: Vec4::new(0.0, -f, 0.0, 0.0),
            z: Vec4::new(0.0, 0.0, 0.0, -1.0),
            w: Vec4::new(0.0, 0.0, near, 0.0),
        }
    }
    /// Depth is 1 at `near` and 0 at `far`, as in `perspective`.
    pub fn orthographic(half_width: f32, half_height: f32, near: f32, far: f32) -> Self {
        let d = 1.0 / (far - near);
        Self {
            x: Vec4::new(1.0 / half_width, 0.0, 0.0, 0.0),
            y: Vec4::new(0.0, -1.0 / half_height, 0.0, 0.0),
            z: Vec4::new(0.0, 0.0, d, 0.0),
            w: Vec4::new(0.0, 0.0, far * d, 1.0),
        }
    }
    /// The world as seen from a camera there.
    pub fn view(position: Vec3, rotation: Quat) -> Self {
        let m = Mat3::from_quat(rotation).transpose();
        Self { x: m.x.extend(0.0), y: m.y.extend(0.0), z: m.z.extend(0.0), w: (m * -position).extend(1.0) }
    }
    pub fn transpose(self) -> Self {
        let (x, y, z, w) = (self.x, self.y, self.z, self.w);
        Self {
            x: Vec4::new(x.x, y.x, z.x, w.x),
            y: Vec4::new(x.y, y.y, z.y, w.y),
            z: Vec4::new(x.z, y.z, z.z, w.z),
            w: Vec4::new(x.w, y.w, z.w, w.w),
        }
    }
    pub fn point(self, p: Vec3) -> Vec4 {
        self * p.extend(1.0)
    }
    /// All zeros if there is no inverse.
    pub fn inverse(self) -> Self {
        let (a, b, c, d) = (self.x.xyz(), self.y.xyz(), self.z.xyz(), self.w.xyz());
        let (x, y, z, w) = (self.x.w, self.y.w, self.z.w, self.w.w);
        let (s, t) = (a.cross(b), c.cross(d));
        let (u, v) = (a * y - b * x, c * w - d * z);
        let det = s.dot(v) + t.dot(u);
        let k = if det != 0.0 { 1.0 / det } else { 0.0 };
        let (s, t, u, v) = (s * k, t * k, u * k, v * k);
        let r0 = b.cross(v) + t * y;
        let r1 = v.cross(a) - t * x;
        let r2 = d.cross(u) + s * w;
        let r3 = u.cross(c) - s * z;
        Self { x: r0.extend(-b.dot(t)), y: r1.extend(a.dot(t)), z: r2.extend(-d.dot(s)), w: r3.extend(c.dot(s)) }.transpose()
    }
    /// Column by column.
    pub fn from_array(a: [f32; 16]) -> Self {
        let column = |i: usize| Vec4::new(a[i * 4], a[i * 4 + 1], a[i * 4 + 2], a[i * 4 + 3]);
        Self { x: column(0), y: column(1), z: column(2), w: column(3) }
    }
    pub fn to_array(self) -> [f32; 16] {
        let mut out = [0.0; 16];
        for (i, column) in [self.x, self.y, self.z, self.w].iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&column.to_array());
        }
        out
    }
}

impl Mul<Vec4> for Mat4 {
    type Output = Vec4;
    fn mul(self, v: Vec4) -> Vec4 {
        self.x * v.x + self.y * v.y + self.z * v.z + self.w * v.w
    }
}

impl Mul for Mat4 {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self { x: self * o.x, y: self * o.y, z: self * o.z, w: self * o.w }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverses() {
        let place = Affine {
            position: Vec3::new(3.0, -2.0, 5.0),
            rotation: Quat::from_euler(0.4, 1.1, -0.3),
            scale: Vec3::new(1.0, 2.0, 0.5),
        };
        let view = Mat4::perspective(1.2, 1.7, 0.1) * place.matrix();
        for (i, v) in (view * view.inverse()).to_array().iter().enumerate() {
            assert!((v - if i % 5 == 0 { 1.0 } else { 0.0 }).abs() < 1e-4, "{i} {v}");
        }
        let p = Vec3::new(0.3, 0.7, -4.0);
        assert!((place.inverse_point(place.point(p)) - p).length() < 1e-4);
        assert!((place.matrix().point(p).xyz() - place.point(p)).length() < 1e-4);
        let m = Mat3::from_quat(place.rotation) * Mat3::diagonal(place.scale);
        assert!((m.inverse() * (m * p) - p).length() < 1e-4);
    }

    #[test]
    fn depth_is_reversed() {
        let m = Mat4::perspective(1.0, 1.0, 0.1);
        let near = m.point(Vec3::new(0.0, 0.0, -0.1));
        let far = m.point(Vec3::new(0.0, 0.0, -1000.0));
        assert!((near.z / near.w - 1.0).abs() < 1e-6 && far.z / far.w < 0.001);
        let o = Mat4::orthographic(10.0, 5.0, 1.0, 101.0);
        assert!((o.point(Vec3::new(0.0, 0.0, -1.0)).z - 1.0).abs() < 1e-6);
        assert!(o.point(Vec3::new(0.0, 0.0, -101.0)).z.abs() < 1e-6);
    }
}
