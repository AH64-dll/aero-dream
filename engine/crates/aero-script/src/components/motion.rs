//! Character motion, secondary springs, and told scene timelines.
use crate::component;
use aero_math::{Vec2, Vec3};
use aero_world::{Entity, Text};

component! {
    /// Drives a character's clips or procedural humanoid gait from its real speed, direction and ground.
    /// Leave clip fields empty to match clips by name (idle, walk, run, strafe, turn, jump, fall, land).
    pub struct Locomotion("locomotion") {
        /// Optional override clip names. Empty auto-discovers from the model's clips.
        idle: Text = Text(0);
        walk: Text = Text(0);
        run: Text = Text(0);
        strafe_left: Text = Text(0);
        strafe_right: Text = Text(0);
        back: Text = Text(0);
        turn_left: Text = Text(0);
        turn_right: Text = Text(0);
        jump: Text = Text(0);
        fall: Text = Text(0);
        land: Text = Text(0);
        crouch: Text = Text(0);
        /// Which recordings a person moves like. Empty for the engine's own ones, `code` for movement without recordings,
        /// else a name: `old` reads `old.amov`, or all of `old_*.bvh`, in the game's `motions` folder.
        style: Text = Text(0);
        /// Reference metres/second for the walk clip, so feet don't slide.
        walk_speed: f32 = 1.6, 0.05..=20.0;
        /// Reference metres/second for the run clip.
        run_speed: f32 = 4.5, 0.1..=40.0;
        /// Turning stiffness in radians/second-ish when aligning gait lean.
        turn_rate: f32 = 10.0, 0.1..=40.0;
        /// 1 plants feet on slopes and stairs using rays and lowers the hips to match.
        foot_ik: u32 = 1, 0.0..=1.0;
        /// Optional entity for the head (and torso) to track.
        look_at: Entity = Entity::NONE;
        /// 1 gently turns head and eyes toward nearby moving things or people (off by default).
        look_near: u32 = 0, 0.0..=1.0;
        /// 1 holds a crouching gait.
        crouching: u32 = 0, 0.0..=1.0;
        /// Set it to a blow, in metres per second: the body gives way in that direction and comes back. The engine puts it
        /// back to 0. Blasts, things that hit it, walls and landings do that by themselves.
        jolt: Vec3 = Vec3::ZERO;
        /// Simulation-owned normalized gait cycle (0..1), saved with the world.
        phase: f32 = 0.0;
        /// Simulation-owned seconds airborne and landing recovery timer.
        air_time: f32 = 0.0;
        land_time: f32 = 0.0;
        /// Distance in metres past which poses update less often for speed.
        lod_far: f32 = 35.0, 1.0..=500.0;
    }

    /// Several clips at once, more of one or the other by how fast it goes. It is seen while `animator.clip` is empty, and in
    /// place of `locomotion`. `clips="idle=0 walk=1.6 run=4.5"` says at which speed each clip is right, and
    /// `clips="idle=0,0 walk=0,1.6 back=0,-1.2 left=-1.4,0 right=1.4,0"` how fast to the right and ahead. The clips are those of the
    /// model, or the moves that `animator` knows. All are at the same part of their cycle, so the feet of a walk and a run agree.
    pub struct Blending("blend") {
        clips: Text = Text(0);
        /// Where it should be between the clips, if `follows` is 0: X alone, or X and Y.
        at: Vec2 = Vec2::ZERO;
        /// 1 goes by the speed of its `walker` or `body`. 0 leaves `at` to scripts and tweens, such as for aiming up and down.
        follows: u32 = 1, 0.0..=1.0;
        /// Seconds until it is about where it should be.
        smooth: f32 = 0.12, 0.0..=10.0;
        speed: f32 = 1.0, -10.0..=10.0;
        /// Seconds to a clip of `animator` and back.
        fade: f32 = 0.2, 0.0..=5.0;
        /// The engine says where it is, how far in the cycle (0 to 1), and how much of it is seen.
        now: Vec2 = Vec2::ZERO;
        phase: f32 = 0.0;
        share: f32 = 1.0, 0.0..=1.0;
    }

    /// Which clip somebody plays and what leads to another one, without a script. `rules` has one line for each state and each way
    /// between them, or `;` in between:
    /// "idle; run clip=run speed=1.2; jump clip=jump once; idle>run walker.velocity>1 fade=0.3; run>idle walker.velocity<1;
    /// *>jump walker.grounded=0; jump>idle done walker.grounded=1; *>hurt !hit; hurt clip=hit_front once; hurt>idle done".
    /// A state has `clip=` for `animator` (none leaves the body to `blend` or `locomotion`), `once`, `speed=`, `COMPONENT.FIELD=VALUE` to set and
    /// `!EVENT` to send when it begins. The first one is the beginning. A way is taken when all behind it is true: COMPONENT.FIELD with
    /// > < >= <= = or != (of a vector its length, or .x .y .z), `done` when the clip has ended, `after=SECONDS`, or an `!EVENT` to it or from it.
    /// `*` is any other state, and `fade=` the seconds from clip to clip. Ways that come first go first.
    pub struct States("states") {
        rules: Text = Text(0);
        /// The engine says which one it is in, and since when. Scripts may write another one.
        state: Text = Text(0);
        time: f32 = 0.0;
    }

    /// Lets a `walker` get over things by itself, without marks in the level: it vaults low walls that it runs against,
    /// climbs on higher ones, leaps over gaps, ducks below beams and rolls off a fall. `walker.wish` says where it wants to go.
    pub struct Agile("agile") {
        /// How high a thin wall may be for a vault, in metres.
        over: f32 = 1.2, 0.0..=3.0;
        /// The highest edge it climbs on. 0 never climbs.
        climb: f32 = 2.2, 0.0..=4.0;
        /// The widest gap it leaps over, if there is ground beyond. 0 never leaps.
        leap: f32 = 3.5, 0.0..=10.0;
        /// 1 ducks below what is at the height of its head.
        duck: u32 = 1, 0.0..=1.0;
        /// How fast a fall has to be for a roll, in metres per second. 0 never rolls.
        roll: f32 = 6.5, 0.0..=100.0;
        /// The engine says what it does (`vault`, `climb`, `leap`, `duck`, `roll`, `ladder`), or nothing. Meanwhile `walker.flying` is 2.
        doing: Text = Text(0);
        /// Seconds since it began, and how long all of it takes.
        time: f32 = 0.0;
        long: f32 = 0.0;
        /// Where its feet were, the top of what is in the way, and where its feet will be.
        from: Vec3 = Vec3::ZERO;
        edge: Vec3 = Vec3::ZERO;
        to: Vec3 = Vec3::ZERO;
        /// How fast it falls.
        fall: f32 = 0.0;
        /// The ladder that it is on. `edge` is then the side of it, how high the feet are on it, and how fast it climbs.
        on: Entity = Entity::NONE;
    }

    /// Chains of joints that hang loosely: hair, tails, shirts, cables, antennas. Gravity and wind of the world move them, and so
    /// does it when the figure speeds up, brakes or turns.
    pub struct SpringBone("spring_bone") {
        /// Where a chain begins; it goes on with the first child of each joint. Several: `jacket_1*3 cable_1*4 hair_1`, each with
        /// how many joints it has if that isn't `count`.
        joint: Text = Text(0);
        /// Joints in the chain, starting at `joint`.
        count: u32 = 3, 1.0..=16.0;
        stiffness: f32 = 18.0, 0.1..=200.0;
        damping: f32 = 0.18, 0.0..=1.0;
        gravity: f32 = 9.81, -50.0..=50.0;
        /// How much moves them: `sky.wind`, and the air that the figure goes through.
        wind: f32 = 1.0, 0.0..=10.0;
        /// How much they feel the figure's own movement. 0 leaves only gravity and `sky.wind`.
        feels: f32 = 1.0, 0.0..=4.0;
        /// Approximate body keep-out radius in metres (0 disables).
        radius: f32 = 0.0, 0.0..=2.0;
    }

    /// Plays a `.scene` text file: keyframes, easing, camera cuts/rails, clips, sounds, captions and skip.
    /// Live commands: `scene play|stop|at 3.5|skip NAME` and `scene film NAME FILE`.
    pub struct Timeline("timeline") {
        /// Scene name or path (e.g. `intro` reads `intro.scene`). Reloads automatically when saved.
        file: Text = Text(0);
        playing: u32 = 1, 0.0..=1.0;
        /// Seconds into the scene.
        time: f32 = 0.0;
        speed: f32 = 1.0, -10.0..=10.0;
        looping: u32 = 0, 0.0..=1.0;
        /// 1 takes controls away while playing and restores them when finished or stopped.
        lock_controls: u32 = 1, 0.0..=1.0;
        /// Set to 1 to jump to the end, apply final states, and give controls back.
        skip: u32 = 0, 0.0..=1.0;
        /// The engine sets 1 when a non-looping scene finishes.
        ended: u32 = 0, 0.0..=1.0;
    }
}
