//! `aero-minds` world components declared with `aero_script::component!`.

use aero_math::Vec3;
use aero_script::{component, Component};
use aero_world::{Entity, Schema, Text};

component! {
    /// Navigation goal steering an entity's `Walker` along a path around others.
    pub struct Goal("goal") {
        /// 1 enables navigation toward `target` or `position`.
        active: u32 = 1, 0.0..=1.0;
        /// Entity to follow; when `Entity::NONE`, uses `position`.
        target: Entity = Entity::NONE;
        /// World-space destination when `target` is none.
        position: Vec3 = Vec3::ZERO;
        /// Desired walk speed (m/s).
        speed: f32 = 3.5, 0.0..=50.0;
        /// Avoidance radius (m).
        radius: f32 = 0.4, 0.1..=5.0;
        /// Distance considered arrived (m).
        stop_dist: f32 = 0.6, 0.05..=20.0;
        /// 0 idle, 1 moving, 2 traversing link, 3 arrived, 4 stuck (engine-owned).
        state: u32 = 0, 0.0..=4.0;
        /// Set to 1 to force a fresh path query (engine resets to 0).
        repath: u32 = 0, 0.0..=1.0;
        /// Upward speed written to `Walker.jump` when crossing a jump link.
        jump_speed: f32 = 5.0, 0.0..=50.0;
    }

    /// Sight cone with line-of-sight ray occlusion and fading memory.
    pub struct Eyes("eyes") {
        range: f32 = 20.0, 0.1..=500.0;
        /// Horizontal half-FOV angle (rad).
        half_fov: f32 = 0.9, 0.05..=3.14;
        /// Vertical half-FOV angle (rad).
        half_pitch: f32 = 0.6, 0.05..=1.57;
        /// Vertical offset above `Place.position` for the eye ray origin.
        eye_height: f32 = 1.5, -5.0..=20.0;
        /// Seconds remembered after losing direct sight.
        memory_time: f32 = 4.0, 0.0..=120.0;
        /// Bitmask tested against `SenseTag.bits` when tags exist.
        mask: u32 = 1;
        /// Highest-confidence seen or remembered entity (engine-owned).
        best_target: Entity = Entity::NONE;
        /// Last known position of `best_target` (engine-owned).
        best_pos: Vec3 = Vec3::ZERO;
        /// 1 while actively seeing `best_target` this tick (engine-owned).
        seeing: u32 = 0, 0.0..=1.0;
    }

    /// Hearing receiver detecting `Noise` emissions with distance falloff and memory.
    pub struct Ears("ears") {
        threshold: f32 = 0.05, 0.0..=10.0;
        range_mult: f32 = 1.0, 0.0..=10.0;
        memory_time: f32 = 3.0, 0.0..=120.0;
        /// Most recent or strongest remembered sound source (engine-owned).
        last_source: Entity = Entity::NONE;
        /// Position of that sound (engine-owned).
        last_pos: Vec3 = Vec3::ZERO;
        /// Perceived loudness of that sound (engine-owned).
        heard_loudness: f32 = 0.0;
    }

    /// Opt-in visibility tag matched against `Eyes.mask`.
    pub struct SenseTag("sense_tag") {
        bits: u32 = 1;
    }

    /// Sound emission heard by nearby `Ears`.
    pub struct Noise("noise") {
        radius: f32 = 20.0, 0.0..=500.0;
        loudness: f32 = 1.0, 0.0..=100.0;
        tag: u32 = 0;
        /// Bump to emit a single sound pulse.
        trigger: u32 = 0;
    }

    /// Off-mesh door link joining two walkable areas; toggle `open` while the game runs.
    pub struct NavDoor("nav_door") {
        end_offset: Vec3 = Vec3::new(0.0, 0.0, 2.0);
        open: u32 = 1, 0.0..=1.0;
        cost: f32 = 1.0, 0.01..=100.0;
        bidirectional: u32 = 1, 0.0..=1.0;
    }

    /// Off-mesh jump link connecting ledges or gaps.
    pub struct NavJump("nav_jump") {
        end_offset: Vec3 = Vec3::new(0.0, 0.0, 3.0);
        enabled: u32 = 1, 0.0..=1.0;
        cost: f32 = 1.5, 0.01..=100.0;
        bidirectional: u32 = 0, 0.0..=1.0;
    }

    /// Short-text behaviour tree compiled and hot-reloaded while the game runs.
    pub struct Mind("mind") {
        /// Text DSL stored in `World::texts`.
        tree: Text = Text(0);
        active: u32 = 1, 0.0..=1.0;
        /// 0 success, 1 failure, 2 running (engine-owned).
        status: u32 = 0, 0.0..=2.0;
        /// Name of the active leaf action (engine-owned).
        action: Text = Text(0);
        /// Bump to force recompile even if the `Text` id stayed identical.
        version: u32 = 0;
    }
}

/// All schemas owned by `aero-minds`, to define alongside `engine_schemas()`.
pub fn minds_schemas() -> Vec<Schema> {
    vec![
        Goal::schema(),
        Eyes::schema(),
        Ears::schema(),
        SenseTag::schema(),
        Noise::schema(),
        NavDoor::schema(),
        NavJump::schema(),
        Mind::schema(),
    ]
}
