//! Generation-checked handles and core settings for the 3D physics world.

use aero_math::Vec3;

/// Generation-checked handle for a body stored in a `World`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyId {
    pub index: u32,
    pub gen: u32,
}

impl BodyId {
    pub const INVALID: Self = Self { index: u32::MAX, gen: u32::MAX };

    /// True if this handle does not refer to the sentinel invalid slot.
    pub fn is_valid(self) -> bool {
        self.index != u32::MAX
    }
}

impl Default for BodyId {
    fn default() -> Self {
        Self::INVALID
    }
}

/// Generation-checked handle for a shape registered in a `World`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShapeId {
    pub index: u32,
    pub gen: u32,
}

impl ShapeId {
    pub const INVALID: Self = Self { index: u32::MAX, gen: u32::MAX };
}

/// Generation-checked handle for a joint stored in a `World`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JointId {
    pub index: u32,
    pub gen: u32,
}

impl JointId {
    pub const INVALID: Self = Self { index: u32::MAX, gen: u32::MAX };
}

/// Motion type controlling how a body responds to gravity, impulses, and contacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BodyKind {
    Static = 0,
    Kinematic = 1,
    Dynamic = 2,
}

impl BodyKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Static),
            1 => Some(Self::Kinematic),
            2 => Some(Self::Dynamic),
            _ => None,
        }
    }
}

/// Surface material identifiers carried into `Impact` events for audio and effects.
pub const MAT_STONE: u8 = 0;
pub const MAT_WOOD: u8 = 1;
pub const MAT_METAL: u8 = 2;
pub const MAT_GLASS: u8 = 3;
pub const MAT_FLESH: u8 = 4;
pub const MAT_DIRT: u8 = 5;
pub const MAT_BRICK: u8 = 6;
pub const MAT_WATER: u8 = 7;

/// Maximum number of ranked impacts retained per tick.
pub const MAX_IMPACTS: usize = 64;

/// Maps a material identifier (`MAT_*`) to its canonical name.
pub fn material_name(kind: u8) -> &'static str {
    match kind {
        MAT_WOOD => "wood",
        MAT_METAL => "metal",
        MAT_GLASS => "glass",
        MAT_FLESH => "flesh",
        MAT_DIRT => "dirt",
        MAT_BRICK => "brick",
        MAT_WATER => "water",
        _ => "stone",
    }
}

/// Maps a material name string to its `MAT_*` identifier.
pub fn material_kind_from_name(name: &str) -> u8 {
    match name {
        "wood" => MAT_WOOD,
        "metal" | "steel" | "iron" => MAT_METAL,
        "glass" => MAT_GLASS,
        "flesh" | "skin" | "body" => MAT_FLESH,
        "dirt" | "soil" | "sand" | "grass" | "mud" | "snow" => MAT_DIRT,
        "brick" => MAT_BRICK,
        "water" => MAT_WATER,
        _ => MAT_STONE,
    }
}

/// Ranked collision or footstep impulse exposed to audio, effects, and gameplay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impact {
    pub point: Vec3,
    pub normal: Vec3,
    pub impulse: f32,
    pub speed: f32,
    pub mat_a: u8,
    pub mat_b: u8,
    pub body_a: BodyId,
    pub body_b: BodyId,
    pub is_footstep: bool,
}

/// Collision surface material attached to each body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub friction: f32,
    pub restitution: f32,
    pub rolling_resistance: f32,
    /// Tangent linear velocity imparted to contacting bodies (conveyor belts).
    pub surface_velocity: Vec3,
    /// Acoustic/effects surface kind (`MAT_STONE` .. `MAT_WATER`).
    pub kind: u8,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            friction: 0.6,
            restitution: 0.0,
            rolling_resistance: 0.0,
            surface_velocity: Vec3::ZERO,
            kind: MAT_STONE,
        }
    }
}

impl Material {
    /// Clamps non-finite or negative parameters so solver math stays bounded.
    pub fn sanitize(self) -> Self {
        Self {
            friction: clean_nonneg(self.friction, 0.6).min(10.0),
            restitution: clean_nonneg(self.restitution, 0.0).min(1.0),
            rolling_resistance: clean_nonneg(self.rolling_resistance, 0.0).min(10.0),
            surface_velocity: clean_vec3(self.surface_velocity),
            kind: self.kind.min(MAT_WATER),
        }
    }
}

/// World-level tuning parameters. Defaults aim for crisp, quiet 60 Hz stacking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldSettings {
    pub gravity: Vec3,
    pub sub_steps: u32,
    /// Symmetric Gauss-Seidel contact/joint iterations per substep.
    pub velocity_iterations: u32,
    /// Soft contact natural frequency in Hz (TGS soft constraint when `sub_steps > 1`).
    pub contact_hertz: f32,
    pub contact_damping: f32,
    /// Relative closing speed below which restitution is suppressed (m/s).
    pub restitution_threshold: f32,
    /// Maximum positional push-out speed for deep overlaps (m/s).
    pub max_depenetration_speed: f32,
    /// Distance beyond contact where speculative contacts are generated (m).
    pub speculative_distance: f32,
    pub enable_sleeping: bool,
    pub sleep_linear_speed: f32,
    pub sleep_angular_speed: f32,
    pub sleep_time: f32,
    pub enable_ccd: bool,
    /// Minimum linear speed before automatic CCD activates for marked bodies (m/s).
    pub ccd_speed_threshold: f32,
}

impl Default for WorldSettings {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            sub_steps: 4,
            velocity_iterations: 2,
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
            ccd_speed_threshold: 10.0,
        }
    }
}

impl WorldSettings {
    pub fn sanitize(self) -> Self {
        Self {
            gravity: clean_vec3(self.gravity),
            sub_steps: self.sub_steps.clamp(1, 16),
            velocity_iterations: self.velocity_iterations.clamp(1, 32),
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
            ccd_speed_threshold: clean_nonneg(self.ccd_speed_threshold, 10.0),
        }
    }
}

/// Per-phase millisecond timings returned by `World::step_timed`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepTimings {
    pub broadphase_ms: f64,
    pub pair_cache_ms: f64,
    pub narrowphase_ms: f64,
    pub coloring_ms: f64,
    pub solver_ms: f64,
    pub ccd_ms: f64,
    pub tree_update_ms: f64,
    pub sleeping_ms: f64,
    pub total_ms: f64,
    pub pairs_tested: usize,
    pub pairs_reused: usize,
    /// Number of active still-neighbour weld clusters and total joined bodies.
    pub weld_clusters: usize,
    pub welded_bodies: usize,
}

/// Bitmask filter applied to contacts and scene queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    pub mask: u32,
    pub include_static: bool,
    pub include_kinematic: bool,
    pub include_dynamic: bool,
    pub include_sensors: bool,
    pub ignore_body: BodyId,
    /// Leaves out the bodies of this group, if it isn't 0.
    pub ignore_group: u32,
}

impl Default for QueryFilter {
    fn default() -> Self {
        Self {
            mask: u32::MAX,
            include_static: true,
            include_kinematic: true,
            include_dynamic: true,
            include_sensors: false,
            ignore_body: BodyId::INVALID,
            ignore_group: 0,
        }
    }
}

/// Event emitted in deterministic order at the end of a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContactEventKind {
    Begin,
    End,
    Hit,
}

/// Contact or sensor transition event sorted canonically by `(a, b, kind)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactEvent {
    pub kind: ContactEventKind,
    pub a: BodyId,
    pub b: BodyId,
    pub is_sensor: bool,
    pub point: Vec3,
    pub normal: Vec3,
    /// Closing speed along the contact normal (m/s).
    pub speed: f32,
}

/// Error returned by shape builders and snapshot restoration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhysicsError {
    pub msg: String,
}

impl PhysicsError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { msg: msg.into() }
    }
}

impl std::fmt::Display for PhysicsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for PhysicsError {}

/// Replaces non-finite or negative scalars with `fallback`.
#[inline]
pub(crate) fn clean_nonneg(v: f32, fallback: f32) -> f32 {
    if v.is_finite() && v >= 0.0 { v } else { fallback }
}

/// Replaces non-finite scalars with `fallback`.
#[inline]
pub(crate) fn clean_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() { v } else { fallback }
}

/// Zeroes non-finite components so NaNs never enter world state.
#[inline]
pub(crate) fn clean_vec3(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}

/// Clamps any NaN quaternion to identity and normalizes finite ones.
#[inline]
pub(crate) fn clean_quat(q: aero_math::Quat) -> aero_math::Quat {
    if q.x.is_finite() && q.y.is_finite() && q.z.is_finite() && q.w.is_finite() {
        q.normalize()
    } else {
        aero_math::Quat::IDENTITY
    }
}

/// Mixing step for FNV-1a-style deterministic 64-bit state hashing.
#[inline]
pub(crate) fn hash_u64(state: &mut u64, v: u64) {
    *state ^= v;
    *state = state.wrapping_mul(0x100_0000_01b3);
}

#[inline]
pub(crate) fn hash_u32(state: &mut u64, v: u32) {
    hash_u64(state, v as u64);
}

/// Normalizes `-0.0` to `+0.0` so signed zero never diverges hashes.
#[inline]
pub(crate) fn hash_f32(state: &mut u64, v: f32) {
    let bits = if v == 0.0 { 0u32 } else { v.to_bits() };
    hash_u32(state, bits);
}

#[inline]
pub(crate) fn hash_vec3(state: &mut u64, v: Vec3) {
    hash_f32(state, v.x);
    hash_f32(state, v.y);
    hash_f32(state, v.z);
}

#[inline]
pub(crate) fn hash_quat(state: &mut u64, q: aero_math::Quat) {
    hash_f32(state, q.x);
    hash_f32(state, q.y);
    hash_f32(state, q.z);
    hash_f32(state, q.w);
}

/// Deterministic `min` returning the second argument if either is NaN (matches AVX2).
#[inline]
pub(crate) fn fmin(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// Deterministic `max` returning the second argument if either is NaN (matches AVX2).
#[inline]
pub(crate) fn fmax(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// World-space inverse inertia tensor for a body rotated by `rot`.
#[inline]
pub(crate) fn rotate_inertia_inv(rot: aero_math::Quat, inv_diag: Vec3) -> aero_math::Mat3 {
    let r = aero_math::Mat3::from_quat(rot);
    let rt = r.transpose();
    let scaled = aero_math::Mat3 {
        x: r.x * inv_diag.x,
        y: r.y * inv_diag.y,
        z: r.z * inv_diag.z,
    };
    scaled * rt
}
