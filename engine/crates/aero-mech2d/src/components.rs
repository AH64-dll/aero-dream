//! `aero-mech2d` world components declared with `aero_script::component!`.

use aero_math::Vec2;
use aero_script::{component, Component};
use aero_world::{Entity, Schema};

component! {
    /// Marks a world as flat (2D XY). Put on entity `"sky"` (or any entity) to activate `aero-mech2d`.
    pub struct FlatWorld("flat_world") {
        /// 1 enables flat 2D simulation.
        enabled: u32 = 1, 0.0..=1.0;
        /// Gravity magnitude along -Y (m/s^2).
        gravity: f32 = 9.81, -100.0..=100.0;
    }

    /// Static one-way platform segment solid only when landed on from above.
    pub struct OneWayPlatform("one_way") {
        /// Half width along local X (m).
        half_width: f32 = 2.0, 0.05..=1000.0;
    }

    /// Tile grid collider built as smooth ghost-vertex `Shape2D::chain` contours.
    /// Supply solid bits via `Mechanics2D::set_tile_map`.
    pub struct TileMap2D("tile_map2d") {
        width: u32 = 16, 1.0..=256.0;
        height: u32 = 16, 1.0..=256.0;
        tile_size: f32 = 1.0, 0.05..=100.0;
        /// Bump after editing tile data externally (or call `set_tile_map`).
        version: u32 = 0;
    }

    /// Climbable rectangular ladder volume suppressing gravity for overlapping `Walker`s.
    pub struct Ladder("ladder") {
        half: Vec2 = Vec2::new(0.5, 2.0), 0.05..=100.0;
        climb_speed: f32 = 4.0, 0.1..=50.0;
    }

    /// Optional 2D platformer tuning and state companion for a `Walker` entity.
    pub struct WalkerExtra2D("walker_2d") {
        /// Grace seconds after leaving a ledge where jump still works.
        coyote_time: f32 = 0.12, 0.0..=1.0;
        /// Grace seconds before landing where a queued jump fires on touchdown.
        jump_buffer: f32 = 0.12, 0.0..=1.0;
        /// Set to 1 to drop through one-way platforms briefly (reset to 0 by engine).
        drop_through: u32 = 0, 0.0..=1.0;
        /// Written to 1 while overlapping a `Ladder`.
        on_ladder: u32 = 0, 0.0..=1.0;
        /// Written to 1 while grounded or inside coyote time.
        coyote_ready: u32 = 0, 0.0..=1.0;
        /// Written to 1 while a jump press is buffered.
        buffered_jump: u32 = 0, 0.0..=1.0;
    }

    /// Connects this entity's 2D `Body` to `target`'s 2D `Body`.
    pub struct JointLink2D("joint_2d") {
        target: Entity = Entity::NONE;
        /// 0 fixed, 1 hinge, 2 slider, 3 distance, 4 rope, 5 spring.
        kind: u32 = 0, 0.0..=5.0;
        anchor_a: Vec2 = Vec2::ZERO;
        anchor_b: Vec2 = Vec2::ZERO;
        axis: Vec2 = Vec2::X;
        limit_on: u32 = 0, 0.0..=1.0;
        min_val: f32 = -1.57;
        max_val: f32 = 1.57;
        rest_len: f32 = 1.0, 0.0..=1000.0;
        spring_hz: f32 = 0.0, 0.0..=60.0;
        spring_damp: f32 = 0.5, 0.0..=10.0;
        motor_on: u32 = 0, 0.0..=1.0;
        motor_speed: f32 = 0.0, -100.0..=100.0;
        motor_force: f32 = 50.0, 0.0..=100000.0;
        break_force: f32 = 0.0, 0.0..=1000000.0;
        ignore_pair: u32 = 1, 0.0..=1.0;
        broken: u32 = 0, 0.0..=1.0;
    }

    /// Sets tangent conveyor speed on an entity's 2D `Body`.
    pub struct Conveyor2D("conveyor_2d") {
        speed: f32 = 2.0, -100.0..=100.0;
    }
}

/// All extra schemas owned by `aero-mech2d`, to define alongside `engine_schemas()`.
pub fn mech2d_schemas() -> Vec<Schema> {
    vec![
        FlatWorld::schema(),
        OneWayPlatform::schema(),
        TileMap2D::schema(),
        Ladder::schema(),
        WalkerExtra2D::schema(),
        JointLink2D::schema(),
        Conveyor2D::schema(),
    ]
}
