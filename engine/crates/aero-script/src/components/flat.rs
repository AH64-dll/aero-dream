//! Flat worlds.
use crate::component;
use aero_math::*;
use aero_world::{Entity, Text};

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

    /// Bends the `sprite` of the same entity like a body. Each bone is something with a `place` that hangs at the picture or at another
    /// bone: `add hero sprite image=hero.png size=1,2 bones_2d bones="chest=0,0.2,0,0.7 arm=0.2,0.6,0.45,0.1"`, then
    /// `add chest place parent=hero position=0,0.2,0` and `add arm place parent=chest position=0.2,0.4,0`. Turning arm.place.rotation, by a
    /// tween, a script or a scene, swings that part of the picture.
    pub struct Bones2D("bones_2d") {
        /// NAME=X,Y,X2,Y2 for each: where it begins and ends on the picture while it is at rest, in metres from the middle. At rest a
        /// bone lies at its beginning and isn't turned. NAME=X,Y is a round one, such as a head.
        bones: Text = Text(0);
        /// Columns and rows of the grid that bends. More are smoother.
        cells: Vec2 = Vec2::new(8.0, 8.0), 1.0..=32.0;
    }

    /// A level made of squares. The place is its lower left corner. Solid tiles hold bodies and walkers of a flat world,
    /// without edges between them that something could trip over.
    pub struct TileMap2D("tile_map2d") {
        /// The rows from the top to the bottom, with | between them: "......|..==..|######". A dot is empty.
        /// At most 256 rows of 256.
        rows: Text = Text(0);
        /// Which letter is which picture of the sheet: with "#=", # is the first and = the second.
        letters: Text = Text(0);
        /// Letters that are only seen, such as grass and clouds. All others are solid.
        open: Text = Text(0);
        /// An image asset with all tiles. Empty draws plain squares.
        image: Text = Text(0);
        /// Columns and rows of the image.
        sheet: Vec2 = Vec2::ONE, 1.0..=256.0;
        tint: Vec4 = Vec4::ONE, 0.0..=10.0;
        /// Higher is in front, as with sprites.
        layer: i32 = 0;
        /// Metres on each side of a tile.
        tile_size: f32 = 1.0, 0.05..=100.0;
        /// Another number builds the tiles again. Only for engine code that calls `set_tile_map` instead of giving rows.
        version: u32 = 0;
    }

    /// Something to climb on, for every `walker` that goes at it. `add l place position=0,2,0 ladder half=0.25,2 model
    /// shape="ladder 0.5 4"` stands along Y with its front to +Z, and may lean, move or hang at something that moves.
    /// Going at it is up, going away from it down, a jump lets go. At its top people get off where there is ground, and from
    /// there they get on by walking out over it. In flat worlds it is a rectangle in which `walker.wish` goes up and down.
    pub struct Ladder("ladder") {
        /// Half of its width and height, in metres.
        half: Vec2 = Vec2::new(0.5, 2.0), 0.05..=100.0;
        /// Metres per second. In 3D nobody is faster than 1.6.
        climb_speed: f32 = 4.0, 0.1..=50.0;
        /// From one rung to the next, in metres. The first is so high above its lower end.
        rung: f32 = 0.3, 0.1..=1.0;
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
