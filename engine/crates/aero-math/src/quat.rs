use crate::{acos, sin, atan2, sin_cos, Mat3, Vec3};
use std::ops::Mul;

/// A rotation. Keep it at unit length: call `normalize` after many products.
#[repr(C)]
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
    pub const IDENTITY: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        let (s, c) = sin_cos(angle * 0.5);
        Self::new(axis.x * s, axis.y * s, axis.z * s, c)
    }
    /// Turns by yaw about Y, after pitch about X, after roll about Z.
    pub fn from_euler(yaw: f32, pitch: f32, roll: f32) -> Self {
        Self::from_axis_angle(Vec3::Y, yaw) * Self::from_axis_angle(Vec3::X, pitch) * Self::from_axis_angle(Vec3::Z, roll)
    }
    /// The shortest turn that takes one unit vector to another.
    /// Yaw, pitch and roll, which `from_euler` takes back.
    pub fn to_euler(self) -> (f32, f32, f32) {
        let (x, y, z) = (self * Vec3::X, self * Vec3::Y, self * Vec3::Z);
        let level = (x.y * x.y + y.y * y.y).sqrt();
        let pitch = atan2(-z.y, level);
        if level < 1e-4 {
            // Straight up or down, yaw and roll turn about the same line. All of it is called yaw.
            return (atan2(-x.z, x.x), pitch, 0.0);
        }
        (atan2(z.x, z.z), pitch, atan2(x.y, y.y))
    }
    pub fn from_to(a: Vec3, b: Vec3) -> Self {
        let d = a.dot(b);
        if d < -0.999_999 {
            return Self::from_axis_angle(a.basis().0, crate::PI);
        }
        let c = a.cross(b);
        Self::new(c.x, c.y, c.z, 1.0 + d).normalize()
    }
    /// Faces -Z along `forward`, with Y as close to `up` as it can be.
    pub fn look(forward: Vec3, up: Vec3) -> Self {
        let z = (-forward).normalize_or(Vec3::Z);
        let x = up.cross(z).normalize_or(z.basis().0);
        Self::from_mat3(Mat3 { x, y: z.cross(x), z })
    }
    pub fn from_mat3(m: Mat3) -> Self {
        let trace = m.x.x + m.y.y + m.z.z;
        if trace > 0.0 {
            let s = (trace + 1.0).sqrt() * 2.0;
            Self::new((m.y.z - m.z.y) / s, (m.z.x - m.x.z) / s, (m.x.y - m.y.x) / s, s * 0.25)
        } else if m.x.x > m.y.y && m.x.x > m.z.z {
            let s = (1.0 + m.x.x - m.y.y - m.z.z).sqrt() * 2.0;
            Self::new(s * 0.25, (m.x.y + m.y.x) / s, (m.z.x + m.x.z) / s, (m.y.z - m.z.y) / s)
        } else if m.y.y > m.z.z {
            let s = (1.0 + m.y.y - m.x.x - m.z.z).sqrt() * 2.0;
            Self::new((m.x.y + m.y.x) / s, s * 0.25, (m.y.z + m.z.y) / s, (m.z.x - m.x.z) / s)
        } else {
            let s = (1.0 + m.z.z - m.x.x - m.y.y).sqrt() * 2.0;
            Self::new((m.z.x + m.x.z) / s, (m.y.z + m.z.y) / s, s * 0.25, (m.x.y - m.y.x) / s)
        }
        .normalize()
    }
    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z + self.w * o.w
    }
    #[inline]
    pub fn normalize(self) -> Self {
        let length = self.dot(self).sqrt();
        if length > 1e-20 && length.is_finite() {
            Self::new(self.x / length, self.y / length, self.z / length, self.w / length)
        } else {
            Self::IDENTITY
        }
    }
    /// The turn back, for a unit quaternion.
    pub fn conjugate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }
    /// Blends the short way round, then normalizes. Cheaper than `slerp`, and close for small angles.
    pub fn nlerp(self, o: Self, t: f32) -> Self {
        let (a, b) = (1.0 - t, if self.dot(o) < 0.0 { -t } else { t });
        Self::new(self.x * a + o.x * b, self.y * a + o.y * b, self.z * a + o.z * b, self.w * a + o.w * b).normalize()
    }
    /// Blends the short way round at a steady speed.
    pub fn slerp(self, o: Self, t: f32) -> Self {
        let d = self.dot(o);
        if d.abs() > 0.9995 {
            return self.nlerp(o, t);
        }
        let angle = acos(d.abs());
        let (a, b) = (sin((1.0 - t) * angle), sin(t * angle));
        let b = if d < 0.0 { -b } else { b };
        Self::new(self.x * a + o.x * b, self.y * a + o.y * b, self.z * a + o.z * b, self.w * a + o.w * b).normalize()
    }
    /// The rotation after turning at an angular velocity for a short time.
    #[inline]
    pub fn integrate(self, angular: Vec3, dt: f32) -> Self {
        let h = angular * (dt * 0.5);
        let d = Self::new(h.x, h.y, h.z, 0.0) * self;
        Self::new(self.x + d.x, self.y + d.y, self.z + d.z, self.w + d.w).normalize()
    }
    pub fn vector(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

impl Mul for Quat {
    type Output = Self;
    /// Turns by `o` first.
    #[inline]
    fn mul(self, o: Self) -> Self {
        Self::new(
            self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        )
    }
}

impl Mul<Vec3> for Quat {
    type Output = Vec3;
    fn mul(self, v: Vec3) -> Vec3 {
        let q = self.vector();
        let t = q.cross(v) * 2.0;
        v + t * self.w + q.cross(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-5
    }

    #[test]
    fn turns() {
        let q = Quat::from_axis_angle(Vec3::Y, crate::PI / 2.0);
        assert!(near(q * Vec3::Z, Vec3::X) && near(q.conjugate() * Vec3::X, Vec3::Z));
        assert!(near((q * q) * Vec3::X, -Vec3::X));
        let look = Quat::look(Vec3::X, Vec3::Y);
        assert!(near(look * -Vec3::Z, Vec3::X) && near(look * Vec3::Y, Vec3::Y));
        assert!(near(Quat::from_to(Vec3::X, -Vec3::X) * Vec3::X, -Vec3::X));
    }

    #[test]
    fn through_a_matrix_and_back() {
        for i in 0..200 {
            let i = i as f32;
            let q = Quat::from_euler(i * 0.31, i * 0.17, i * 0.73);
            let (yaw, pitch, roll) = q.to_euler();
            assert!(Quat::from_euler(yaw, pitch, roll).dot(q).abs() > 0.99999);
            let r = Quat::from_mat3(Mat3::from_quat(q));
            assert!(q.dot(r).abs() > 0.99999);
            assert!(near(Mat3::from_quat(q) * Vec3::new(1.0, 2.0, 3.0), q * Vec3::new(1.0, 2.0, 3.0)));
        }
    }

    #[test]
    fn slerp_is_steady() {
        let b = Quat::from_axis_angle(Vec3::Z, 2.0);
        for t in [0.0, 0.25, 0.5, 1.0] {
            assert!(near(Quat::IDENTITY.slerp(b, t) * Vec3::X, Quat::from_axis_angle(Vec3::Z, 2.0 * t) * Vec3::X));
        }
    }
}
