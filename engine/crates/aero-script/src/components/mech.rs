//! Joints, doors, cars and what else moves by itself.
use crate::component;
use aero_math::*;
use aero_world::{Entity, Text};

component! {
    /// Connects this entity's `Body` to `target`'s `Body` with a physics joint.
    pub struct JointLink("joint_link") {
        /// Other entity (must have a `Body`).
        target: Entity = Entity::NONE;
        /// 0 fixed, 1 hinge, 2 slider, 3 ball, 4 rope, 5 spring (distance).
        kind: u32 = 0, 0.0..=5.0;
        /// Local anchor offset on this entity.
        anchor_a: Vec3 = Vec3::ZERO;
        /// Local anchor offset on `target`.
        anchor_b: Vec3 = Vec3::ZERO;
        /// Local axis on this entity (hinge axis, slider axis, or ball cone axis).
        axis: Vec3 = Vec3::Y;
        /// 1 enables limits (angle, slide distance, or ball cone/twist).
        limit_on: u32 = 0, 0.0..=1.0;
        /// Min angle (rad), min slide (m), or ball twist limit (rad).
        min_val: f32 = -1.57;
        /// Max angle (rad), max slide (m), max rope length (m), or ball cone limit (rad).
        max_val: f32 = 1.57;
        /// Rest length for spring/distance joints (m).
        rest_len: f32 = 1.0, 0.0..=1000.0;
        /// Spring stiffness in Hz (0 disables spring softness).
        spring_hz: f32 = 0.0, 0.0..=60.0;
        /// Spring damping ratio.
        spring_damp: f32 = 0.5, 0.0..=10.0;
        /// 1 enables the hinge or slider motor.
        motor_on: u32 = 0, 0.0..=1.0;
        /// Target motor speed (rad/s for hinge, m/s for slider).
        motor_speed: f32 = 0.0, -100.0..=100.0;
        /// Maximum motor torque (N*m) or force (N).
        motor_force: f32 = 50.0, 0.0..=100000.0;
        /// Force threshold at which the joint breaks (0 is unbreakable).
        break_force: f32 = 0.0, 0.0..=1000000.0;
        /// Torque threshold at which the joint breaks (0 is unbreakable).
        break_torque: f32 = 0.0, 0.0..=1000000.0;
        /// 1 suppresses collisions between the two joined bodies.
        ignore_pair: u32 = 1, 0.0..=1.0;
        /// Written to 1 by the engine once the joint has broken.
        broken: u32 = 0, 0.0..=1.0;
    }

    /// Hinged door driven toward closed (0) or `open_angle` (open = 1).
    pub struct Door("door") {
        /// Frame entity the door hangs from (must have a `Body`). Empty takes what stands still at the hinge.
        frame: Entity = Entity::NONE;
        /// Hinge anchor offset in this door's local space.
        hinge_offset: Vec3 = Vec3::ZERO;
        /// Hinge rotation axis in local space.
        axis: Vec3 = Vec3::Y;
        /// Angle in radians when open.
        open_angle: f32 = 1.57, -3.14..=3.14;
        /// Swing speed in rad/s.
        speed: f32 = 3.0, 0.1..=20.0;
        /// Motor torque holding or swinging the door.
        torque: f32 = 120.0, 0.0..=100000.0;
        /// Set to 1 to open, 0 to close.
        open: u32 = 0, 0.0..=1.0;
        /// Metres from which it opens for whoever walks up to it, away from them, and it closes behind them. 0 for not by itself.
        near: f32 = 0.0, 0.0..=50.0;
        /// Current angle relative to closed, written by engine.
        angle: f32 = 0.0;
    }

    /// Motorized lift sliding along `axis` between `min_height` and `max_height`.
    pub struct Lift("lift") {
        /// Anchor/rail entity (must have a `Body`, usually static).
        rail: Entity = Entity::NONE;
        /// Slide axis in rail local space.
        axis: Vec3 = Vec3::Y;
        /// Minimum displacement along `axis` (m).
        min_height: f32 = 0.0;
        /// Maximum displacement along `axis` (m).
        max_height: f32 = 4.0;
        /// Travel speed in m/s.
        speed: f32 = 2.0, 0.05..=50.0;
        /// Maximum actuator force (N).
        force: f32 = 2000.0, 0.0..=1000000.0;
        /// Target displacement along `axis` (m).
        target: f32 = 0.0;
        /// Current displacement along `axis`, written by engine.
        position: f32 = 0.0;
    }

    /// Something to drive, on an entity with a moving `Body` that looks along -Z. With `controls mover=` on it whoever plays
    /// drives it. The command `wheels NAME` gives it wheels that one sees.
    pub struct Car("car") {
        /// 0 car, 1 motorbike, 2 boat, 3 hovercraft, 4 plane.
        kind: u32 = 0, 0.0..=4.0;
        /// Below 0 it goes backwards, or brakes while it still rolls forwards.
        throttle: f32 = 0.0, -1.0..=1.0;
        brake: f32 = 0.0, 0.0..=1.0;
        /// 1 to the right.
        steer: f32 = 0.0, -1.0..=1.0;
        /// Of a plane: 1 raises its nose, -1 lowers it.
        pitch: f32 = 0.0, -1.0..=1.0;
        handbrake: u32 = 0, 0.0..=1.0;
        wheel_radius: f32 = 0.4, 0.05..=5.0;
        wheel_base: f32 = 2.6, 0.2..=20.0;
        track_width: f32 = 1.6, 0.2..=10.0;
        rest_length: f32 = 0.35, 0.05..=5.0;
        suspension: f32 = 35000.0, 100.0..=500000.0;
        damping: f32 = 4500.0, 10.0..=50000.0;
        engine_torque: f32 = 450.0, 0.0..=50000.0;
        /// Current gear, written by engine.
        gear: i32 = 1;
        /// Current engine RPM, written by engine.
        rpm: f32 = 900.0;
        /// Count of wheels touching ground, written by engine.
        grounded_wheels: u32 = 0, 0.0..=4.0;
    }

    /// One wheel of the `car` that is its parent: it turns, steers and springs as that does. Its model has its axis along X.
    pub struct Wheel("wheel") {
        /// 0 front left, 1 front right, 2 rear left, 3 rear right. Of a motorbike 0 is the front one and 1 the rear one.
        number: u32 = 0, 0.0..=3.0;
    }

    /// Water in a box: it has a surface with waves, flows over what stands in it and through holes, and carries what is
    /// lighter. Bodies, walkers and blasts move it. It is under the surface that it is in `Walker`s' way.
    pub struct Water("water") {
        /// Half sizes in metres. The place is in the middle. The sides hold it, and so do walls.
        half: Vec3 = Vec3::new(10.0, 2.0, 10.0), 0.01..=10000.0;
        /// Metres of water above the bottom of the box. 0 fills it to the top.
        full: f32 = 0.0, 0.0..=10000.0;
        /// Where it starts to fill, from the middle of the box: only what is connected to there gets wet.
        from: Vec3 = Vec3::ZERO;
        /// Cubic metres that come out at `from` in a second, or go away there.
        pours: f32 = 0.0, -1000.0..=1000.0;
        /// 1 lets waves go on over the sides, as in the sea.
        open: u32 = 0, 0.0..=1.0;
        /// kg/m^3.
        density: f32 = 1000.0, 1.0..=20000.0;
        linear_drag: f32 = 2.5, 0.0..=50.0;
        angular_drag: f32 = 1.5, 0.0..=50.0;
        /// How fast all of it goes by, as in a river.
        flow: Vec3 = Vec3::ZERO;
        /// Metres from the middle to the crest of waves that come from far away.
        wave_amp: f32 = 0.0, 0.0..=10.0;
        /// Radians per second of the longest of them. Slower ones are longer.
        wave_freq: f32 = 1.0, 0.05..=10.0;
        /// Waves that roll that way one after the other, get steep, break and run up a beach. Its length is their height,
        /// about 0.3. They come in over the sides, so it needs `open=1`, a slope on the far side and 10 s to get there.
        surf: Vec3 = Vec3::ZERO;
        /// Seconds from one of these to the next.
        surf_gap: f32 = 5.0, 0.5..=60.0;
        color: Vec3 = Vec3::new(0.02, 0.1, 0.12), 0.0..=1.0;
        /// Metres that one can see through it.
        clear: f32 = 4.0, 0.01..=1000.0;
        /// How bright the net of sunlight is on the ground below. 1 is as in nature, 2 to 4 the wide, sharp net of postcards.
        net: f32 = 1.0, 0.0..=10.0;
        /// Glints of the sun that flash up all over it, more towards the sun. 1 is a sea at noon.
        glints: f32 = 0.0, 0.0..=10.0;
        /// How much it mirrors. Below 1 one sees more of the ground than in nature, as on postcards.
        mirror: f32 = 1.0, 0.0..=1.0;
        /// 0.1 to 8 times as many cells as usual, for finer waves.
        detail: f32 = 1.0, 0.1..=8.0;
    }

    /// Articulated humanoid ragdoll spawned from an animated pose and velocity.
    pub struct RagdollRig("ragdoll") {
        /// Set to 1 to activate physics ragdoll from current pose and speed.
        active: u32 = 0, 0.0..=1.0;
        scale: f32 = 1.0, 0.1..=10.0;
        velocity: Vec3 = Vec3::ZERO;
        spin: Vec3 = Vec3::ZERO;
        /// Written to 1 once physics bones are active.
        spawned: u32 = 0, 0.0..=1.0;
        /// Written to 1 when every bone is asleep.
        asleep: u32 = 0, 0.0..=1.0;
        /// Gets up by itself after it has lain still for so many seconds. 0 waits until `active` is set to 0.
        rises: f32 = 0.0, 0.0..=1000.0;
        lying: f32 = 0.0;
    }

    /// XPBD cloth grid reacting to gravity, wind, and world collisions.
    pub struct Cloth("cloth") {
        cols: u32 = 6, 2.0..=64.0;
        rows: u32 = 6, 2.0..=64.0;
        spacing: f32 = 0.25, 0.02..=5.0;
        node_mass: f32 = 0.1, 0.001..=100.0;
        /// Stretch ratio that tears a link (0 is untearable).
        tear_ratio: f32 = 0.0, 0.0..=20.0;
        /// 1 pins the top row to `Place` or `pin_body`, 2 the left edge, as a flag at its pole.
        pin_top: u32 = 1, 0.0..=2.0;
        pin_body: Entity = Entity::NONE;
        wind_drag: f32 = 1.5, 0.0..=20.0;
        /// Torn constraint count, written by engine.
        torn: u32 = 0;
    }

    /// XPBD rope chain reacting to gravity, wind, and world collisions.
    pub struct Rope("rope") {
        /// End offset relative to `Place.position` on creation.
        end_offset: Vec3 = Vec3::new(0.0, -3.0, 0.0);
        segments: u32 = 8, 1.0..=128.0;
        node_mass: f32 = 0.1, 0.001..=100.0;
        /// Stretch ratio that tears a link (0 is untearable).
        tear_ratio: f32 = 0.0, 0.0..=20.0;
        pin_start: u32 = 1, 0.0..=1.0;
        pin_end: u32 = 0, 0.0..=1.0;
        start_body: Entity = Entity::NONE;
        end_body: Entity = Entity::NONE;
        /// Torn constraint count, written by engine.
        torn: u32 = 0;
    }

    /// Swept fight hitbox reporting each hit entity once per `trigger` with place and direction.
    pub struct HitSweep("hit_sweep") {
        active: u32 = 0, 0.0..=1.0;
        /// Increment to start a fresh swing and clear already-hit entities.
        trigger: u32 = 0;
        /// 0 sphere, 1 box, 2 capsule.
        shape: u32 = 0, 0.0..=2.0;
        half: Vec3 = Vec3::new(0.4, 0.4, 0.4), 0.01..=50.0;
        /// Sweep displacement relative to entity orientation.
        move_vec: Vec3 = Vec3::new(0.0, 0.0, -2.0);
        /// Attacker entity ignored by this sweep.
        ignore: Entity = Entity::NONE;
        /// Unique entities hit during the current trigger, written by engine.
        hits: u32 = 0;
    }

    /// A `body` that breaks into pieces where something hits it, and falls where nothing carries it any more.
    pub struct Breakable("breakable") {
        /// stone, brick, wood or glass.
        kind: Text = Text(0);
        /// About how long a piece is, in metres.
        piece: f32 = 0.4, 0.02..=100.0;
        /// How much more than usual it holds.
        strength: f32 = 1.0, 0.001..=1000.0;
        /// Another number breaks it in another way.
        seed: u32 = 1;
        /// Set it to 1, and everything falls apart.
        shatter: u32 = 0, 0.0..=1.0;
        /// Pieces that came off, written by the engine.
        loose: u32 = 0;
    }

    /// A box of air in which smoke, dust and mist flow for real: walkers and bodies part it and drag it along, walls
    /// hold it, blasts and wind drive it. An `effect` of kind smoke, dust or fire in the box feeds it. Blasts bring
    /// their own if there is none. Smaller boxes show finer swirls.
    pub struct Smoke("smoke") {
        /// Half sizes in metres. The place is in the middle.
        half: Vec3 = Vec3::new(4.0, 2.0, 4.0), 0.1..=500.0;
        /// Of the smoke and mist.
        color: Vec3 = Vec3::splat(0.75), 0.0..=1.0;
        /// Mist that lies here from the start: 0.1 is haze, 3 hides a hand.
        mist: f32 = 0.0, 0.0..=50.0;
        /// Metres above the bottom of the box up to which the mist reaches. 0 fills the box.
        height: f32 = 0.0, 0.0..=1000.0;
        /// Seconds in which mist comes back to where something has pushed it away.
        back: f32 = 8.0, 0.1..=1000.0;
        /// Smoke that comes out of `from`, as thick as this.
        flow: f32 = 0.0, 0.0..=100.0;
        /// Where it comes out, from the middle of the box.
        from: Vec3 = Vec3::ZERO;
        /// The radius of what it comes out of.
        width: f32 = 0.3, 0.01..=50.0;
        /// How fast it comes out.
        speed: Vec3 = Vec3::new(0.0, 0.5, 0.0);
        /// How hot it is, so that it rises. Above 0.4 it burns.
        heat: f32 = 0.1, 0.0..=2.0;
        /// Seconds until smoke is thin.
        lasts: f32 = 12.0, 0.1..=1000.0;
        /// Dust that fast air and feet pick up from floors.
        dusty: f32 = 0.0, 0.0..=10.0;
        /// 0.1 to 4 times as many cells as usual.
        detail: f32 = 1.0, 0.1..=4.0;
    }

    /// Power over all that is loose around its place: `body` things, pieces of broken walls, and walkers. Hang it before a camera
    /// with `place parent=eye position=0,0,-5`, and switch `on` with a key. `throw` lets go of all at once.
    pub struct Force("force") {
        /// pull, push, hold (a ball of things in the air), orbit, lift, freeze, weight (`way` is the gravity in there), wind (`way` is
        /// its speed), break (all that is `breakable`, and its pieces fly along `way`), or mend (broken things fly together again, others go back to where they began).
        does: Text = Text(0);
        on: u32 = 1, 0.0..=1.0;
        /// Metres around the place.
        reach: f32 = 8.0, 0.1..=1000.0;
        /// Metres per second each second for pull and push, the speed for hold, orbit and lift. For mend 10 takes 2 seconds, 20 one.
        strength: f32 = 10.0, 0.0..=1000.0;
        /// For weight and wind, as its place is turned.
        way: Vec3 = Vec3::ZERO, -500.0..=500.0;
        /// Set it to a speed, such as 0,2,-25 for ahead: all that it rules flies off, and `on` becomes 0. Sends `thrown`.
        throw: Vec3 = Vec3::ZERO, -500.0..=500.0;
        /// How many things at most, the nearest first.
        most: u32 = 400, 0.0..=20000.0;
        /// Kilograms that are too heavy for it.
        heaviest: f32 = 4000.0, 0.0..=1000000.0;
        /// 0 takes all, 1 only pieces of broken things, 2 only whole things.
        takes: u32 = 0, 0.0..=2.0;
        /// 0 leaves walkers alone.
        walkers: u32 = 1, 0.0..=1.0;
        /// Never moves this one: whoever uses it.
        spares: Entity = Entity::NONE;
        /// The engine says how many it moves.
        held: u32 = 0;
    }

    /// An explosion. It throws bodies and walkers, breaks what is `breakable`, and pushes smoke and water away.
    pub struct Blast("blast") {
        /// Kilograms of explosive: a grenade has 0.2, a car bomb 100.
        power: f32 = 5.0, 0.001..=100000.0;
        /// How much further than usual it throws things.
        push: f32 = 1.0, 0.0..=100.0;
        /// Goes up for one explosion. One that begins with 1 goes off at once.
        go: u32 = 0;
        /// How black it leaves what is around. 0 leaves no soot.
        soot: f32 = 1.0, 0.0..=1.0;
    }
}
