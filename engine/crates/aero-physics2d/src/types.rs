//! Handles, settings, events, and deterministic helpers for the 2D physics engine.

use aero_math::Vec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId2D {
    pub index: u32,
    pub gen: u32,
}

impl BodyId2D {
    pub const INVALID: Self = Self { index: u32::MAX, gen: u32::MAX };
    pub fn is_valid(self) -> bool { self.index != u32::MAX }
}

impl Default for BodyId2D {
    fn default() -> Self { Self::INVALID }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShapeId2D {
    pub index: u32,
    pub gen: u32,
}

impl ShapeId2D {
    pub const INVALID: Self = Self { index: u32::MAX, gen: u32::MAX };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JointId2D {
    pub index: u32,
    pub gen: u32,
}

impl JointId2D {
    pub const INVALID: Self = Self { index: u32::MAX, gen: u32::MAX };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BodyKind2D {
    Static = 0,
    Kinematic = 1,
    Dynamic = 2,
}

impl BodyKind2D {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Static),
            1 => Some(Self::Kinematic),
            2 => Some(Self::Dynamic),
            _ => None,
        }
    }
}

/// 2D axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb2 {
    pub min: Vec2,
    pub max: Vec2,
}

impl Aabb2 {
    pub const EMPTY: Self = Self { min: Vec2::splat(f32::MAX), max: Vec2::splat(f32::MIN) };

    pub fn join(self, o: Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    pub fn grow(self, d: f32) -> Self {
        Self { min: self.min - Vec2::splat(d), max: self.max + Vec2::splat(d) }
    }
    pub fn center(self) -> Vec2 { (self.min + self.max) * 0.5 }
    pub fn perimeter(self) -> f32 {
        let d = self.max - self.min;
        2.0 * (d.x + d.y)
    }
    pub fn overlaps(&self, o: &Self) -> bool {
        self.min.x <= o.max.x && self.max.x >= o.min.x && self.min.y <= o.max.y && self.max.y >= o.min.y
    }
    pub fn ray_hit(&self, origin: Vec2, dir: Vec2, limit: f32) -> Option<f32> {
        let (mut near, mut far) = (0.0f32, limit);
        for axis in 0..2 {
            let (o, d) = (origin[axis], dir[axis]);
            if d.abs() < 1e-10 {
                if o < self.min[axis] || o > self.max[axis] { return None; }
                continue;
            }
            let (mut a, mut b) = ((self.min[axis] - o) / d, (self.max[axis] - o) / d);
            if a > b { std::mem::swap(&mut a, &mut b); }
            near = if a > near { a } else { near };
            far = if b < far { b } else { far };
            if near > far { return None; }
        }
        Some(near)
    }

    /// Slab test using precomputed inverse ray direction for faster BVH traversal.
    #[inline]
    pub fn ray_hit_inv(&self, origin: Vec2, inv_dir: Vec2, limit: f32) -> Option<f32> {
        let tx1 = (self.min.x - origin.x) * inv_dir.x;
        let tx2 = (self.max.x - origin.x) * inv_dir.x;
        let mut near = if tx1 < tx2 { tx1 } else { tx2 };
        let mut far = if tx1 > tx2 { tx1 } else { tx2 };
        if inv_dir.x == 0.0 && (origin.x < self.min.x || origin.x > self.max.x) {
            return None;
        }
        if inv_dir.x != 0.0 {
            if near < 0.0 { near = 0.0; }
            if far > limit { far = limit; }
            if near > far { return None; }
        } else {
            near = 0.0;
            far = limit;
        }
        if inv_dir.y == 0.0 {
            if origin.y < self.min.y || origin.y > self.max.y { return None; }
            return Some(near);
        }
        let ty1 = (self.min.y - origin.y) * inv_dir.y;
        let ty2 = (self.max.y - origin.y) * inv_dir.y;
        let tmin_y = if ty1 < ty2 { ty1 } else { ty2 };
        let tmax_y = if ty1 > ty2 { ty1 } else { ty2 };
        if tmin_y > near { near = tmin_y; }
        if tmax_y < far { far = tmax_y; }
        if near <= far { Some(near) } else { None }
    }
}

/// 2D collision material with optional conveyor surface speed along the contact tangent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material2D {
    pub friction: f32,
    pub restitution: f32,
    pub rolling_resistance: f32,
    /// Tangent speed imparted to contacting bodies (conveyor belts).
    pub surface_speed: f32,
}

impl Default for Material2D {
    fn default() -> Self {
        Self { friction: 0.6, restitution: 0.0, rolling_resistance: 0.0, surface_speed: 0.0 }
    }
}

impl Material2D {
    pub fn sanitize(self) -> Self {
        Self {
            friction: clean_nonneg(self.friction, 0.6).min(10.0),
            restitution: clean_nonneg(self.restitution, 0.0).min(1.0),
            rolling_resistance: clean_nonneg(self.rolling_resistance, 0.0).min(10.0),
            surface_speed: clean_f32(self.surface_speed, 0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldSettings2D {
    pub gravity: Vec2,
    pub sub_steps: u32,
    pub contact_hertz: f32,
    pub contact_damping: f32,
    pub restitution_threshold: f32,
    pub max_depenetration_speed: f32,
    pub speculative_distance: f32,
    pub enable_sleeping: bool,
    pub sleep_linear_speed: f32,
    pub sleep_angular_speed: f32,
    pub sleep_time: f32,
    pub enable_ccd: bool,
}

impl Default for WorldSettings2D {
    fn default() -> Self {
        Self {
            gravity: Vec2::new(0.0, -9.81),
            sub_steps: 4,
            contact_hertz: 60.0,
            contact_damping: 2.0,
            restitution_threshold: 1.0,
            max_depenetration_speed: 3.0,
            speculative_distance: 0.02,
            enable_sleeping: true,
            sleep_linear_speed: 0.05,
            sleep_angular_speed: 0.05,
            sleep_time: 0.5,
            enable_ccd: true,
        }
    }
}

impl WorldSettings2D {
    pub fn sanitize(self) -> Self {
        Self {
            gravity: clean_vec2(self.gravity),
            sub_steps: self.sub_steps.clamp(1, 16),
            contact_hertz: clean_nonneg(self.contact_hertz, 30.0).clamp(1.0, 240.0),
            contact_damping: clean_nonneg(self.contact_damping, 10.0).clamp(0.1, 100.0),
            restitution_threshold: clean_nonneg(self.restitution_threshold, 1.0),
            max_depenetration_speed: clean_nonneg(self.max_depenetration_speed, 3.0).max(0.1),
            speculative_distance: clean_nonneg(self.speculative_distance, 0.02).min(1.0),
            enable_sleeping: self.enable_sleeping,
            sleep_linear_speed: clean_nonneg(self.sleep_linear_speed, 0.05),
            sleep_angular_speed: clean_nonneg(self.sleep_angular_speed, 0.05),
            sleep_time: clean_nonneg(self.sleep_time, 0.5),
            enable_ccd: self.enable_ccd,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter2D {
    pub mask: u32,
    pub include_static: bool,
    pub include_kinematic: bool,
    pub include_dynamic: bool,
    pub include_sensors: bool,
    pub include_one_way: bool,
    pub ignore_body: BodyId2D,
}

impl Default for QueryFilter2D {
    fn default() -> Self {
        Self {
            mask: u32::MAX,
            include_static: true,
            include_kinematic: true,
            include_dynamic: true,
            include_sensors: false,
            include_one_way: true,
            ignore_body: BodyId2D::INVALID,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactEventKind2D { Begin, End, Hit }

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactEvent2D {
    pub kind: ContactEventKind2D,
    pub a: BodyId2D,
    pub b: BodyId2D,
    pub is_sensor: bool,
    pub point: Vec2,
    pub normal: Vec2,
    pub speed: f32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhysicsError2D {
    pub msg: String,
}

impl PhysicsError2D {
    pub fn new(msg: impl Into<String>) -> Self { Self { msg: msg.into() } }
}

impl std::fmt::Display for PhysicsError2D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.msg) }
}

impl std::error::Error for PhysicsError2D {}

#[inline] pub(crate) fn clean_f32(v: f32, fb: f32) -> f32 { if v.is_finite() { v } else { fb } }
#[inline]
pub(crate) fn clean_nonneg(v: f32, fb: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { fb }
}
#[inline] pub(crate) fn clean_vec2(v: Vec2) -> Vec2 { if v.is_finite() { v } else { Vec2::ZERO } }
#[inline] pub(crate) fn fmax(a: f32, b: f32) -> f32 { if a > b { a } else { b } }

#[inline]
pub(crate) fn rot2(v: Vec2, c: f32, s: f32) -> Vec2 {
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

#[inline]
pub(crate) fn inv_rot2(v: Vec2, c: f32, s: f32) -> Vec2 {
    Vec2::new(v.x * c + v.y * s, -v.x * s + v.y * c)
}

#[inline]
pub(crate) fn hash_u64(state: &mut u64, v: u64) {
    *state ^= v;
    *state = state.wrapping_mul(0x100_0000_01b3);
}

#[inline]
pub(crate) fn hash_u32(state: &mut u64, v: u32) { hash_u64(state, v as u64); }

#[inline]
pub(crate) fn hash_f32(state: &mut u64, v: f32) {
    hash_u32(state, if v == 0.0 { 0 } else { v.to_bits() });
}

#[inline]
pub(crate) fn hash_vec2(state: &mut u64, v: Vec2) { hash_f32(state, v.x); hash_f32(state, v.y); }
