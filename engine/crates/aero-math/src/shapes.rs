use crate::{Affine, Mat3, Mat4, Vec3, Vec4};

/// `direction` need not be of unit length. Hits are at `origin + direction * t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    pub fn at(&self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }
}

/// The points where `normal.dot(p) == offset`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub normal: Vec3,
    pub offset: f32,
}

impl Plane {
    pub fn through(point: Vec3, normal: Vec3) -> Self {
        Self { normal, offset: normal.dot(point) }
    }
    pub fn distance(&self, p: Vec3) -> f32 {
        self.normal.dot(p) - self.offset
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f32,
}

/// A box along the axes.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Default for Aabb {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Aabb {
    /// Holds nothing. Joining it with a box gives that box.
    pub const EMPTY: Self = Self { min: Vec3::splat(f32::MAX), max: Vec3::splat(f32::MIN) };

    pub fn of(points: &[Vec3]) -> Self {
        points.iter().fold(Self::EMPTY, |b, &p| Self { min: b.min.min(p), max: b.max.max(p) })
    }
    pub fn around(center: Vec3, half: Vec3) -> Self {
        Self { min: center - half, max: center + half }
    }
    pub fn join(self, o: Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    /// The point inside that is nearest to `p`.
    pub fn closest(self, p: Vec3) -> Vec3 {
        p.max(self.min).min(self.max)
    }
    pub fn grow(self, by: f32) -> Self {
        Self { min: self.min - Vec3::splat(by), max: self.max + Vec3::splat(by) }
    }
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn half(self) -> Vec3 {
        (self.max - self.min) * 0.5
    }
    pub fn area(self) -> f32 {
        let d = self.max - self.min;
        2.0 * (d.x * d.y + d.y * d.z + d.z * d.x)
    }
    pub fn overlaps(&self, o: &Self) -> bool {
        self.min.x <= o.max.x
            && self.max.x >= o.min.x
            && self.min.y <= o.max.y
            && self.max.y >= o.min.y
            && self.min.z <= o.max.z
            && self.max.z >= o.min.z
    }
    pub fn contains(&self, p: Vec3) -> bool {
        self.overlaps(&Self { min: p, max: p })
    }
    /// The box around this one after it moves.
    pub fn transform(self, place: &Affine) -> Self {
        let m = Mat3::from_quat(place.rotation);
        let h = self.half() * place.scale.abs();
        Self::around(place.point(self.center()), m.x.abs() * h.x + m.y.abs() * h.y + m.z.abs() * h.z)
    }
    /// Where the ray enters, or 0 if it starts inside.
    pub fn hit(&self, ray: &Ray, limit: f32) -> Option<f32> {
        let (mut near, mut far) = (0.0f32, limit);
        for i in 0..3 {
            let (o, d) = (ray.origin[i], ray.direction[i]);
            if d == 0.0 {
                if o < self.min[i] || o > self.max[i] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((self.min[i] - o) / d, (self.max[i] - o) / d);
            let (a, b) = if a < b { (a, b) } else { (b, a) };
            near = if a > near { a } else { near };
            far = if b < far { b } else { far };
        }
        if near <= far { Some(near) } else { None }
    }
}

/// What a camera sees: five planes that face inward, since the far one is at infinity.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frustum {
    pub planes: [Plane; 5],
}

impl Frustum {
    pub fn new(view_projection: &Mat4) -> Self {
        let m = view_projection.transpose();
        let plane = |v: Vec4| {
            let length = v.xyz().length();
            Plane { normal: v.xyz() / length, offset: -v.w / length }
        };
        Self { planes: [plane(m.w + m.x), plane(m.w - m.x), plane(m.w + m.y), plane(m.w - m.y), plane(m.w - m.z)] }
    }
    /// May say yes for a sphere just outside a corner.
    pub fn sees(&self, s: &Sphere) -> bool {
        self.planes.iter().all(|p| p.distance(s.center) >= -s.radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Quat;

    #[test]
    fn rays_and_boxes() {
        let b = Aabb::around(Vec3::ZERO, Vec3::ONE);
        let ray = |o: Vec3, d: Vec3| b.hit(&Ray { origin: o, direction: d }, 100.0);
        assert_eq!(ray(Vec3::new(-3.0, 0.0, 0.0), Vec3::X), Some(2.0));
        assert_eq!(ray(Vec3::new(-3.0, 2.0, 0.0), Vec3::X), None);
        assert_eq!(ray(Vec3::ZERO, Vec3::Y), Some(0.0));
        assert_eq!(ray(Vec3::new(3.0, 0.0, 0.0), Vec3::X), None);
    }

    #[test]
    fn a_turned_box_still_fits() {
        let place = Affine { rotation: Quat::from_euler(0.7, 0.2, 1.0), ..Affine::at(Vec3::X) };
        let big = Aabb::around(Vec3::ZERO, Vec3::ONE).transform(&place);
        for i in 0..8 {
            let sign = |bit: i32| if i & bit == 0 { -0.999 } else { 0.999 };
            assert!(big.contains(place.point(Vec3::new(sign(1), sign(2), sign(4)))));
        }
    }

    #[test]
    fn sees_ahead_only() {
        let f = Frustum::new(&(Mat4::perspective(1.0, 1.0, 0.1) * Mat4::view(Vec3::ZERO, Quat::IDENTITY)));
        let sees = |x: f32, z: f32| f.sees(&Sphere { center: Vec3::new(x, 0.0, z), radius: 0.5 });
        assert!(sees(0.0, -5.0) && sees(0.0, -90000.0) && !sees(0.0, 5.0) && !sees(9.0, -5.0));
    }
}
