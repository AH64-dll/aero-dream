use std::ops::{Add, AddAssign, Div, DivAssign, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign};

macro_rules! vector {
    ($name:ident, $scalar:ty, $count:literal, $($field:ident $index:literal),+) => {
        #[repr(C)]
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct $name {
            $(pub $field: $scalar,)+
        }

        impl $name {
            pub const fn new($($field: $scalar),+) -> Self {
                Self { $($field),+ }
            }
            pub const fn splat(v: $scalar) -> Self {
                Self { $($field: v),+ }
            }
            pub fn to_array(self) -> [$scalar; $count] {
                [$(self.$field),+]
            }
            pub fn from_array(a: [$scalar; $count]) -> Self {
                Self { $($field: a[$index]),+ }
            }
            pub fn min(self, o: Self) -> Self {
                Self { $($field: if self.$field < o.$field { self.$field } else { o.$field }),+ }
            }
            pub fn max(self, o: Self) -> Self {
                Self { $($field: if self.$field > o.$field { self.$field } else { o.$field }),+ }
            }
            pub fn dot(self, o: Self) -> $scalar {
                let mut sum = 0 as $scalar;
                $(sum += self.$field * o.$field;)+
                sum
            }
        }

        impl Add for $name {
            type Output = Self;
            fn add(self, o: Self) -> Self {
                Self { $($field: self.$field + o.$field),+ }
            }
        }
        impl Sub for $name {
            type Output = Self;
            fn sub(self, o: Self) -> Self {
                Self { $($field: self.$field - o.$field),+ }
            }
        }
        impl Mul for $name {
            type Output = Self;
            fn mul(self, o: Self) -> Self {
                Self { $($field: self.$field * o.$field),+ }
            }
        }
        impl Mul<$scalar> for $name {
            type Output = Self;
            fn mul(self, s: $scalar) -> Self {
                Self { $($field: self.$field * s),+ }
            }
        }
        impl Div<$scalar> for $name {
            type Output = Self;
            fn div(self, s: $scalar) -> Self {
                Self { $($field: self.$field / s),+ }
            }
        }
        impl Neg for $name {
            type Output = Self;
            fn neg(self) -> Self {
                Self { $($field: -self.$field),+ }
            }
        }
        impl AddAssign for $name {
            fn add_assign(&mut self, o: Self) {
                $(self.$field += o.$field;)+
            }
        }
        impl SubAssign for $name {
            fn sub_assign(&mut self, o: Self) {
                $(self.$field -= o.$field;)+
            }
        }
        impl MulAssign<$scalar> for $name {
            fn mul_assign(&mut self, s: $scalar) {
                $(self.$field *= s;)+
            }
        }
        impl DivAssign<$scalar> for $name {
            fn div_assign(&mut self, s: $scalar) {
                $(self.$field /= s;)+
            }
        }
        impl Index<usize> for $name {
            type Output = $scalar;
            fn index(&self, i: usize) -> &$scalar {
                match i {
                    $($index => &self.$field,)+
                    _ => panic!("vector index out of range"),
                }
            }
        }
        impl IndexMut<usize> for $name {
            fn index_mut(&mut self, i: usize) -> &mut $scalar {
                match i {
                    $($index => &mut self.$field,)+
                    _ => panic!("vector index out of range"),
                }
            }
        }
    };
}

macro_rules! float_vector {
    ($name:ident, $($field:ident),+) => {
        impl $name {
            pub const ZERO: Self = Self::splat(0.0);
            pub const ONE: Self = Self::splat(1.0);

            pub fn length_squared(self) -> f32 {
                self.dot(self)
            }
            pub fn length(self) -> f32 {
                self.dot(self).sqrt()
            }
            pub fn distance(self, o: Self) -> f32 {
                (self - o).length()
            }
            /// Zero stays zero.
            pub fn normalize(self) -> Self {
                self.normalize_or(Self::ZERO)
            }
            pub fn normalize_or(self, other: Self) -> Self {
                let length = self.length();
                if length > 1e-20 && length.is_finite() { self / length } else { other }
            }
            pub fn lerp(self, o: Self, t: f32) -> Self {
                self + (o - self) * t
            }
            pub fn abs(self) -> Self {
                Self { $($field: self.$field.abs()),+ }
            }
            pub fn floor(self) -> Self {
                Self { $($field: self.$field.floor()),+ }
            }
            pub fn is_finite(self) -> bool {
                true $(&& self.$field.is_finite())+
            }
            /// Shortened to `limit` if it is longer.
            pub fn clamp_length(self, limit: f32) -> Self {
                let length = self.length();
                if length > limit { self * (limit / length) } else { self }
            }
        }
        impl Mul<$name> for f32 {
            type Output = $name;
            fn mul(self, v: $name) -> $name {
                v * self
            }
        }
    };
}

vector!(Vec2, f32, 2, x 0, y 1);
vector!(Vec3, f32, 3, x 0, y 1, z 2);
vector!(Vec4, f32, 4, x 0, y 1, z 2, w 3);
vector!(IVec2, i32, 2, x 0, y 1);
vector!(IVec3, i32, 3, x 0, y 1, z 2);
float_vector!(Vec2, x, y);
float_vector!(Vec3, x, y, z);
float_vector!(Vec4, x, y, z, w);

impl Vec2 {
    pub const X: Self = Self::new(1.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0);

    /// The length of the 3D cross product: positive if `o` is counter-clockwise from `self`.
    pub fn cross(self, o: Self) -> f32 {
        self.x * o.y - self.y * o.x
    }
    /// A quarter turn counter-clockwise.
    pub fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }
    pub fn extend(self, z: f32) -> Vec3 {
        Vec3::new(self.x, self.y, z)
    }
}

impl Vec3 {
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);
    pub const Z: Self = Self::new(0.0, 0.0, 1.0);

    pub fn cross(self, o: Self) -> Self {
        Self::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn extend(self, w: f32) -> Vec4 {
        Vec4::new(self.x, self.y, self.z, w)
    }
    pub fn xz(self) -> Vec2 {
        Vec2::new(self.x, self.z)
    }
    /// Two unit vectors at right angles to this unit vector and to each other.
    pub fn basis(self) -> (Self, Self) {
        let sign = if self.z >= 0.0 { 1.0 } else { -1.0 };
        let a = -1.0 / (sign + self.z);
        let b = self.x * self.y * a;
        (
            Self::new(1.0 + sign * self.x * self.x * a, sign * b, -sign * self.x),
            Self::new(b, sign + self.y * self.y * a, -self.y),
        )
    }
    pub fn reflect(self, normal: Self) -> Self {
        self - normal * (2.0 * self.dot(normal))
    }
    pub fn max_element(self) -> f32 {
        let most = if self.x > self.y { self.x } else { self.y };
        if most > self.z { most } else { self.z }
    }
    pub fn min_element(self) -> f32 {
        let least = if self.x < self.y { self.x } else { self.y };
        if least < self.z { least } else { self.z }
    }
}

impl Vec4 {
    pub fn xyz(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products() {
        let (a, b) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0));
        assert_eq!(a.dot(b), 32.0);
        assert_eq!(a.cross(b), Vec3::new(-3.0, 6.0, -3.0));
        assert_eq!(Vec3::X.cross(Vec3::Y), Vec3::Z);
        assert_eq!(IVec2::new(2, 3).dot(IVec2::new(4, 5)), 23);
    }

    #[test]
    fn zero_has_no_direction() {
        assert_eq!(Vec3::ZERO.normalize(), Vec3::ZERO);
        assert_eq!(Vec3::ZERO.normalize_or(Vec3::Y), Vec3::Y);
    }

    #[test]
    fn a_basis_is_square() {
        for n in [Vec3::X, Vec3::Y, Vec3::Z, -Vec3::Z, Vec3::new(1.0, -2.0, 0.5).normalize()] {
            let (t, b) = n.basis();
            assert!(t.dot(n).abs() < 1e-6 && b.dot(n).abs() < 1e-6 && t.dot(b).abs() < 1e-6);
            assert!((t.cross(b) - n).length() < 1e-5);
        }
    }
}
