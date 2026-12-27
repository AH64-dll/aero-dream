//! Maths for the whole engine. Both compilers give the same bits for the same inputs.
//!
//! Right-handed, Y is up, -Z is forward. Matrices are column-major. Angles are radians, lengths are metres.
pub mod bytes;
pub mod check;
pub mod colour;
pub mod mat;
pub mod noise;
pub mod quat;
pub mod rng;
pub mod shapes;
pub mod trig;
pub mod vec;
pub mod wide;

pub use bytes::{put_all, take_all};
pub use check::{checksum, is_sound};
pub use colour::colour;
pub use mat::{Affine, Mat3, Mat4};
pub use quat::Quat;
pub use rng::Rng;
pub use shapes::{Aabb, Frustum, Plane, Ray, Sphere};
pub use trig::{acos, asin, atan2, cos, exp, exp2, ln, log2, powf, sin, sin_cos, tan};
pub use vec::{IVec2, IVec3, Vec2, Vec3, Vec4};
pub use wide::{F32x8, I32x8, M32x8};

pub const PI: f32 = std::f32::consts::PI;
pub const TAU: f32 = std::f32::consts::TAU;

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How far to move toward a target this step, the same at any frame rate. `rate` is per second.
pub fn damp(rate: f32, dt: f32) -> f32 {
    1.0 - exp(-rate * dt)
}

pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
