//! Components that the engine itself understands. Scripts use them like their own.
use crate::component;
use aero_math::{Quat, Vec2, Vec3, Vec4};
use aero_world::{Entity, Text};

pub mod ground;
pub mod groups;
pub mod mech;
pub mod flat;
pub mod minds;
pub mod motion;
pub mod play;
pub mod rooms;
pub mod seats;
pub mod slots;
pub mod stage;

pub use ground::*;
pub use groups::*;
pub use mech::*;
pub use flat::*;
pub use minds::*;
pub use motion::*;
pub use play::*;
pub use rooms::*;
pub use seats::*;
pub use slots::*;
pub use stage::*;

component! {
    /// Where it is, in its parent's space if it has a parent.
    pub struct Place("place") {
        /// Metres.
        position: Vec3 = Vec3::ZERO;
        rotation: Quat = Quat::IDENTITY;
        scale: Vec3 = Vec3::ONE, -10000.0..=10000.0;
        parent: Entity = Entity::NONE;
        /// Optional joint or socket name on the parent (e.g. hand_r, hand_l, head). Empty uses the parent origin.
        joint: Text = Text(0);
    }

    /// Something to see.
    pub struct Model("model") {
        /// An asset such as robot.glb, a built-in shape (box, sphere, capsule, cylinder, cone, plane, wedge), something ready-made such as chair, or words: "box 1 2 1 mat oak | minus sphere 0.6". `help shape`.
        shape: Text = Text(0);
        /// A look such as brick, concrete or "oak planks=4" (`looks` lists them), or the name of an entity with a material. Empty uses this entity's own, or else the model's.
        material: Text = Text(0);
        /// Multiplies the material's colour. The last number is opacity.
        tint: Vec4 = Vec4::ONE, 0.0..=4.0;
        /// Light that it gives off, times its colour.
        glow: f32 = 0.0, 0.0..=1000.0;
        /// Surface detail independent of tint and emission. 0 ordinary, 1 grass blades (UV.x root 0 to tip 1),
        /// 2 meadow, 3 stone, 4 wood, 5 ceramic, 6 water-filled acrylic, 7 thin glass (set material.clear), 8 flowers and leaves that
        /// bend in the wind like grass, 9 falling water (UV.x metres to the side, UV.y metres below the edge; tint opacity is how much),
        /// 10 a sheet of the moving light that water throws at walls (UV in metres; give it glow and some tint opacity).
        /// For 1 and 8, UV.x is 0 where a blade is held and 1 at its free end, and UV.y its length in whole centimetres.
        profile: u32 = 0, 0.0..=10.0;
        visible: u32 = 1, 0.0..=1.0;
    }

    /// A look for this entity's model and for models that name it.
    pub struct Material("material") {
        color: Vec3 = Vec3::splat(0.8), 0.0..=1.0;
        /// 0 is a mirror, 1 is chalk.
        roughness: f32 = 0.6, 0.0..=1.0;
        metal: f32 = 0.0, 0.0..=1.0;
        /// How much light it lets through, as glass does. Its colour tints what is seen through it, and roughness frosts it.
        clear: f32 = 0.0, 0.0..=1.0;
        /// An image asset, or a recipe for one: `oak planks=6 wear=0.3`, `old brick | moss 0.4`,
        /// `mix granite moss by height | wet 0.3`. It comes with bumps and roughness. Empty for none.
        image: Text = Text(0);
        /// Procedural `aero-paint` look name or recipe (e.g. `oak planks=4 wear=0.3`). Empty for none.
        look: Text = Text(0);
        /// How often a look repeats per metre, and an image on each side of a box or plane.
        repeat: Vec2 = Vec2::ONE, 0.001..=1000.0;
        /// A clear smooth layer on top: varnish, car paint, wet things. It mirrors, whatever is below.
        coat: f32 = 0.0, 0.0..=1.0;
        /// Soft fibres that shine at the edges: velvet, cloth, moss.
        fuzz: f32 = 0.0, 0.0..=1.0;
        /// Light goes into it and comes out elsewhere: leaves, skin, wax, marble, snow. Thin parts glow against the light.
        waxy: f32 = 0.0, 0.0..=1.0;
    }

    /// A lamp. The sun is the light of kind 2.
    pub struct Light("light") {
        /// 0 shines all around, 1 is a spot along -Z, 2 is a sun along -Z.
        kind: u32 = 0, 0.0..=2.0;
        color: Vec3 = Vec3::ONE, 0.0..=1.0;
        /// Candela. For a sun 100 is daylight, and 1 a bright moon.
        power: f32 = 100.0, 0.0..=200000.0;
        /// Metres to where it ends.
        reach: f32 = 10.0, 0.01..=1000.0;
        /// Half the angle of a spot, in radians.
        angle: f32 = 0.6, 0.01..=1.55;
        /// The size of the lamp in metres. Larger gives softer shadows.
        size: f32 = 0.05, 0.0..=10.0;
        shadows: u32 = 1, 0.0..=1.0;
    }

    /// An eye. The one with the highest rank is what the screen shows.
    pub struct Camera("camera") {
        /// The whole vertical angle, in radians.
        angle: f32 = 1.05, 0.05..=3.0;
        near: f32 = 0.05, 0.001..=10.0;
        /// Above 0 there is no perspective, and this many metres fit in the height. For 2D and 2.5D.
        flat: f32 = 0.0, 0.0..=10000.0;
        /// Stops of exposure, on top of the automatic one.
        exposure: f32 = 0.0, -10.0..=10.0;
        /// How much the exposure follows the light in the picture. 1 does as eyes do. 0 leaves it to `exposure` alone,
        /// where 0 is right for a sunny day and 6 for a lit room: nothing that comes into view makes the rest darker.
        metered: f32 = 1.0, 0.0..=1.0;
        /// How many times as fast as eyes it follows. 0 keeps what it was in the first picture.
        adapt: f32 = 1.0, 0.0..=100.0;
        /// Metres to what is sharp. 0 keeps everything sharp.
        focus: f32 = 0.0, 0.0..=10000.0;
        /// How wide the lens is open, in metres: how much things blur before and behind the focus. An eye has 0.004.
        lens: f32 = 0.03, 0.0..=1.0;
        rank: i32 = 0;
        /// How soft things get that are out of focus. 1 is a usual portrait lens.
        soft: f32 = 1.0, 0.0..=10.0;
        /// Whose eye it is when several play together. The host is 0. With a higher rank, 0's is seen by all.
        player: u32 = 0, 0.0..=15.0;
    }

    /// A solid thing that falls, collides and is pushed.
    pub struct Body("body") {
        /// 0 never moves, 1 is moved by scripts and pushes others, 2 obeys physics.
        kind: u32 = 2, 0.0..=2.0;
        /// 0 fits the model (its true faces where it stands still, else a box, ball, cylinder or hull), 1 box, 2 sphere, 3 capsule, 4 cylinder, 5 the hull, 6 every triangle.
        shape: u32 = 0, 0.0..=6.0;
        /// Half sizes in metres. For round shapes X is the radius and Y half the height. 0 takes the model's.
        half: Vec3 = Vec3::ZERO, 0.0..=1000.0;
        velocity: Vec3 = Vec3::ZERO;
        /// Radians per second about each axis.
        spin: Vec3 = Vec3::ZERO;
        /// Kilograms per cubic metre. Water has 1000.
        density: f32 = 400.0, 0.1..=30000.0;
        friction: f32 = 0.6, 0.0..=5.0;
        bounce: f32 = 0.0, 0.0..=1.0;
        /// Multiplies gravity.
        gravity: f32 = 1.0, -10.0..=10.0;
        /// Notices others (including moving `walker`s) with `enter` and `leave` events, without stopping them.
        sensor: u32 = 0, 0.0..=1.0;
        /// 1 keeps it upright.
        upright: u32 = 0, 0.0..=1.0;
        /// How it sounds and what flies off when it is hit: stone, wood, metal, glass, flesh, dirt, brick or water. Empty guesses it from `material` and `density`.
        made: Text = Text(0);
    }

    /// Walks: slides along walls, climbs steps, stays on slopes, and sets off `sensor` bodies. Needs a place, and no body.
    pub struct Walker("walker") {
        radius: f32 = 0.35, 0.05..=10.0;
        height: f32 = 1.8, 0.1..=50.0;
        /// The highest step it climbs, in metres.
        step: f32 = 0.35, 0.0..=5.0;
        /// The steepest slope it stands on, in radians.
        slope: f32 = 0.87, 0.0..=1.5;
        /// Where a script wants it to go, in metres per second. Y counts only if `flying`, or where it swims: then it dives.
        wish: Vec3 = Vec3::ZERO;
        /// What it really does.
        velocity: Vec3 = Vec3::ZERO;
        /// Set it to leave the ground at this speed. The engine puts it back to 0.
        jump: f32 = 0.0, 0.0..=100.0;
        /// 1 flies. 2 is for whoever moves it by its place: it neither walks nor falls then.
        flying: u32 = 0, 0.0..=2.0;
        /// The engine says 1 while it stands on something.
        grounded: u32 = 0, 0.0..=1.0;
        /// The engine says how many metres of water are above its soles. It swims from 1.2 on if it can't stand.
        depth: f32 = 0.0;
    }

    /// Gives a `walker` weight: it speeds up downhill, tires uphill, flies off ramps, keeps its speed in jumps, and wind, currents,
    /// blasts and slippery ground (`body friction=0.05`) move it. Every number can be turned down to 0 or up.
    pub struct Momentum("momentum") {
        /// How well shoes hold: less starts and stops later.
        grip: f32 = 1.0, 0.0..=10.0;
        /// How much it steers in the air.
        air: f32 = 0.35, 0.0..=2.0;
        /// How much hills speed it up and slow it down.
        slope: f32 = 1.0, 0.0..=5.0;
        /// How much `sky.wind` pushes it, less behind walls. A storm of 30 moves whoever stands.
        wind: f32 = 1.0, 0.0..=10.0;
        /// How much a current takes it along.
        water: f32 = 1.0, 0.0..=5.0;
        /// The fastest it gets, in metres per second.
        most: f32 = 30.0, 0.5..=200.0;
        /// 1 slides on its shoes: hardly any friction, and it only leans into curves. A `mover` sets it while crouch is held.
        slide: u32 = 0, 0.0..=1.0;
    }

    /// Moves by itself, without a script: it turns, swings, bobs, and goes along a path. A fan is `moving spin=0,200,0`, a swing at its
    /// branch `moving rock=0,0,9 every=2.6`, a float `moving rock=3,0,4 bob=0.1,0.03,0`, a bird `moving path=way speed=6 bank=1`.
    /// With `body kind=1` it pushes and carries others.
    pub struct Moving("moving") {
        /// Degrees a second about its own X, Y and Z.
        spin: Vec3 = Vec3::ZERO;
        /// Degrees to each side about its own X, Y and Z, softly there and back.
        rock: Vec3 = Vec3::ZERO, -180.0..=180.0;
        /// Metres to each side along X, Y and Z.
        bob: Vec3 = Vec3::ZERO;
        /// Seconds for once there and back.
        every: f32 = 3.0, 0.02..=10000.0;
        /// Where it goes, in a smooth curve: `way` for the places of way-1, way-2 and so on, or the places themselves: "0,1,0 4,2,0 8,1,-3".
        path: Text = Text(0);
        /// Metres a second along the path.
        speed: f32 = 1.0, 0.0..=1000.0;
        /// 0 ends where the path does, 1 goes around, 2 there and back.
        rounds: u32 = 1, 0.0..=2.0;
        /// 1 looks (-Z) where it goes.
        face: u32 = 1, 0.0..=1.0;
        /// How much it leans into curves, as birds and planes do.
        bank: f32 = 0.0, 0.0..=5.0;
        /// Seconds before it sets off along the path.
        wait: f32 = 0.0, 0.0..=10000.0;
        /// Seconds until it has its speed, and before the end of a path in which it loses it.
        soft: f32 = 0.0, 0.0..=100.0;
        on: u32 = 1, 0.0..=1.0;
        /// Seconds since it began. Another number at the start puts it out of step with its neighbours.
        time: f32 = 0.0;
        /// Metres it has gone along the path.
        gone: f32 = 0.0;
    }

    /// Lets `controls` drive this `car`, or walk this `walker`, without a script: a whole player is `place walker controls mover`, and a camera with `place parent=NAME position=0,0.7,0`.
    pub struct Mover("mover") {
        /// 0 through its eyes, 1 from behind, 2 from the side, 3 from above. For 0 and 1 a camera whose parent this is looks where it looks.
        view: u32 = 0, 0.0..=3.0;
        /// Metres per second.
        speed: f32 = 4.0, 0.0..=200.0;
        /// Times the speed while sprint is held.
        sprint: f32 = 1.7, 0.0..=20.0;
        /// The speed at which it leaves the ground. 0 never jumps.
        jump: f32 = 5.0, 0.0..=100.0;
        /// How far behind it the camera is, in metres. Walls bring it nearer. Behind a car it starts at the rear wheels.
        back: f32 = 4.0, 0.3..=100.0;
        /// Where it looks, in radians.
        turn: f32 = 0.0;
        tilt: f32 = 0.0, -1.5..=1.5;
        /// How much its camera gives way: it follows a bit later, glides over stairs, dips after a fall and leans in curves.
        /// 0 is fixed to the body.
        feel: f32 = 1.0, 0.0..=3.0;
        /// Kept by the engine.
        kept: Vec3 = Vec3::ZERO;
        seen: Vec3 = Vec3::ZERO;
        dip: Vec3 = Vec3::ZERO;
        dipping: f32 = 0.0;
    }

    /// Plays animations of its model. People have recorded moves. Those that go on until another clip is asked for: `wave`, `cheer`,
    /// `talk`, `laugh`, `cry`, `sit` (the seat is 0.45 high and 0.4 behind the place), `guard`, `block`, `aim`, `dance`, `dance2`. They sit
    /// down and get up by themselves, `active` tells it. Those that end, and leave the body to `locomotion` again: `punch`, `punch2`,
    /// `punch3`, `kick`, `kick2`, `slash1`, `slash2`, `slash3`, `throw`, `pickup`, `drink`, `yawn`. Once more: `time` 0. Made by code: `point`,
    /// `shoot`, `push`, `crouch`, `climb`, `swim`, `hit_front`, `hit_back`, `hit_left`, `hit_right`, `die1`, `die2`, `idle1` to `idle3`.
    /// While somebody walks: `layer_clip=wave layer_mask=upper_arm_r`, or `layer_mask=torso`. `motions/moves_salute.bvh` in the game is
    /// one more, `salute`, and with `_loop` at the end of the name it goes on.
    pub struct Animator("animator") {
        /// Request a clip. Returning to the outgoing clip reverses the fade. A third one begins at once, and fades from the mix
        /// that is shown then; only the moves of people wait for the end of the fade. Set blend to zero for a cut.
        clip: Text = Text(0);
        speed: f32 = 1.0, -10.0..=10.0;
        /// Seconds to blend.
        blend: f32 = 0.2, 0.0..=5.0;
        looping: u32 = 1, 0.0..=1.0;
        /// Simulation-owned playback state, saved with the world for mid-fade replays.
        active: Text = Text(0);
        active_shape: Text = Text(0);
        previous: Text = Text(0);
        previous_time: f32 = 0.0;
        blend_elapsed: f32 = 0.0;
        /// What `previous` was still fading from, and how far that was.
        older: Text = Text(0);
        older_time: f32 = 0.0;
        older_share: f32 = 0.0;
        /// Seconds into the clip.
        time: f32 = 0.0;
        /// The engine says 1 when a clip that doesn't loop has ended.
        ended: u32 = 0, 0.0..=1.0;
        /// Optional second clip blended over `layer_mask` (e.g. wave or aim while legs walk).
        layer_clip: Text = Text(0);
        /// Joint name whose subtree receives `layer_clip`. Empty affects all joints.
        layer_mask: Text = Text(0);
        layer_weight: f32 = 1.0, 0.0..=1.0;
        layer_time: f32 = 0.0;
        layer_speed: f32 = 1.0, -10.0..=10.0;
        layer_looping: u32 = 1, 0.0..=1.0;
        /// Seconds to fade from one `layer_clip` to another, or in from none and out to none. Leave weight and mask as they are.
        layer_blend: f32 = 0.0, 0.0..=5.0;
        /// Kept by the engine for that fade.
        layer_active: Text = Text(0);
        layer_active_time: f32 = 0.0;
        layer_previous: Text = Text(0);
        layer_previous_time: f32 = 0.0;
        layer_elapsed: f32 = 0.0;
        /// Optional additive clip (e.g. hit reaction) applied on top of base and layer poses.
        additive_clip: Text = Text(0);
        additive_weight: f32 = 1.0, 0.0..=1.0;
        additive_time: f32 = 0.0;
        additive_speed: f32 = 1.0, -10.0..=10.0;
        additive_looping: u32 = 0, 0.0..=1.0;
        /// The second of that clip which adds nothing. What is added is how it differs from there.
        additive_from: f32 = 0.0;
        /// Another one on top, so that a recoil can come over an aim.
        added_2_clip: Text = Text(0);
        added_2_weight: f32 = 1.0, 0.0..=1.0;
        added_2_time: f32 = 0.0;
        added_2_speed: f32 = 1.0, -10.0..=10.0;
        added_2_looping: u32 = 0, 0.0..=1.0;
        added_2_from: f32 = 0.0;
    }

    /// The hands of a person with `locomotion` hold things or lie on them: a door handle, a wheel, the front of a gun that hangs at the
    /// other hand. They let go of what is out of reach. Whoever pushes against a wall puts the hands on it without this.
    pub struct Reach("reach") {
        /// What each hand is on. Nobody lets go.
        left: Entity = Entity::NONE;
        right: Entity = Entity::NONE;
        /// Where on it, seen from it and in its own size.
        left_at: Vec3 = Vec3::ZERO;
        right_at: Vec3 = Vec3::ZERO;
        /// Where the palms look, seen from it. 0,0,0 leaves the hands turned as they were.
        palm: Vec3 = Vec3::ZERO;
        /// How far the fingers are closed.
        closed: f32 = 0.6, 0.0..=1.0;
    }

    /// Makes a sound from its place.
    pub struct Sound("sound") {
        /// A sound asset or a built-in one such as step, impact, wind, rain, fire, engine, magic.
        source: Text = Text(0);
        volume: f32 = 1.0, 0.0..=4.0;
        pitch: f32 = 1.0, 0.1..=8.0;
        looping: u32 = 0, 0.0..=1.0;
        /// Metres to where it can't be heard. 0 is everywhere, as for music.
        reach: f32 = 30.0, 0.0..=10000.0;
        /// Goes up to play it again.
        play: u32 = 1;
    }

    /// Sends out particles.
    pub struct Effect("effect") {
        /// fire (gives light by itself; size 0.25 is a torch, 1 a campfire, 5 a burning shed), smoke, sparks, explosion, dust, rain, snow, magic, splash, spray (a jet of water along its Y), portal or leaves.
        kind: Text = Text(0);
        amount: f32 = 1.0, 0.0..=10.0;
        size: f32 = 1.0, 0.01..=100.0;
        color: Vec3 = Vec3::ONE, 0.0..=10.0;
        on: u32 = 1, 0.0..=1.0;
        /// Goes up for one burst.
        burst: u32 = 0;
        /// The next ones make a kind of your own out of it, as times what is usual. How long a particle lives.
        life: f32 = 1.0, 0.02..=50.0;
        speed: f32 = 1.0, 0.0..=50.0;
        /// How heavy they are: 0 floats, -1 falls up.
        weight: f32 = 1.0, -20.0..=20.0;
        /// How much they swirl. Kinds that don't by themselves begin at 0.
        swirl: f32 = 0.0, 0.0..=100.0;
        /// Metres around the place in which they begin. 0 is as usual.
        around: f32 = 0.0, 0.0..=500.0;
        /// Pulls them to the place, or below 0 away from it.
        pull: f32 = 0.0, -500.0..=500.0;
    }

    /// Words, in the world or on the screen. In the world they turn to the camera.
    pub struct Label("label") {
        text: Text = Text(0);
        /// Metres in the world, or parts of the screen's height.
        size: f32 = 0.05, 0.001..=100.0;
        color: Vec4 = Vec4::ONE, 0.0..=10.0;
        /// 0 is in the world, 1 on the screen, where the place goes from 0,0 at the top left to 1,1.
        screen: u32 = 0, 0.0..=1.0;
        /// 0 starts at the place, 0.5 is centred on it, 1 ends there.
        align: f32 = 0.5, 0.0..=1.0;
        /// A .ttf or .otf file of the game. Empty is the engine's own. Letters that it lacks, such as Arabic ones, come
        /// from the game's other fonts, or else from the computer's.
        font: Text = Text(0);
    }

    /// A flat picture, for 2D games and signs.
    pub struct Sprite("sprite") {
        /// An image asset. Empty is plain, coloured by the tint, for bars and panels.
        image: Text = Text(0);
        /// Metres.
        size: Vec2 = Vec2::ONE, 0.0..=10000.0;
        tint: Vec4 = Vec4::ONE, 0.0..=10.0;
        /// Columns and rows of a sheet.
        sheet: Vec2 = Vec2::ONE, 1.0..=256.0;
        frame: u32 = 0;
        /// Higher is in front, whatever the depth.
        layer: i32 = 0;
        /// 1 always turns to the camera.
        facing: u32 = 0, 0.0..=1.0;
        /// 1 is as bright as the lamps, the sun and the sky make it. 0 shows its own colours.
        lit: u32 = 0, 0.0..=1.0;
        /// 1 is on the screen, where the place goes from 0,0 at the top left to 1,1, and sizes are parts of its height.
        screen: u32 = 0, 0.0..=1.0;
    }

    /// What the player holds down. One for each player, on the entity that they control.
    pub struct Controls("controls") {
        /// Right and forward, up to a length of 1.
        walk: Vec2 = Vec2::ZERO, -1.0..=1.0;
        /// Turning since the last tick, in radians: right and up.
        look: Vec2 = Vec2::ZERO, -3.2..=3.2;
        /// One bit for each action. See `Controls::JUMP` and the others.
        held: u32 = 0;
        /// Those that went down in this tick.
        pressed: u32 = 0;
        /// Those that went up in this tick.
        released: u32 = 0;
        /// Who controls it when several play together. The host, or who plays alone, is 0.
        player: u32 = 0, 0.0..=15.0;
        /// Like `held`, but also while a scene keeps the player from doing anything.
        down: u32 = 0;
    }

    /// On the entity that player 0 controls: whoever joins the game gets a copy of it, with all that hangs on it and
    /// its camera. The copies of `hero` are called `hero-p1`, `hero-p2`.. and go when their player leaves. An entity
    /// with settings, such as `keys` and `loudness`, is copied too, and each player keeps their own values.
    pub struct Guests("guests") {
        /// With the host.
        most: u32 = 8, 1.0..=16.0;
        /// Metres from one player to the next when they come.
        apart: Vec3 = Vec3::new(1.5, 0.0, 0.0);
        /// What this is a copy of.
        copy_of: Entity = Entity::NONE;
        /// Whose copy it is.
        player: u32 = 0, 0.0..=15.0;
    }

    /// Air, light from the sky, and gravity. Put one on an entity called `sky`.
    pub struct Sky("sky") {
        /// Hours, from 0 to 24. It turns the sun, and at night the moon and the stars shine, unless a light of kind 2 exists.
        hour: f32 = 15.0, 0.0..=24.0;
        /// 0 is clear, 1 is covered.
        clouds: f32 = 0.3, 0.0..=1.0;
        /// How dark the shadows of clouds are that move over the land. 0 is none.
        shade: f32 = 0.3, 0.0..=1.0;
        /// 0 is a layer of flat ones, 1 is single ones that grow to towers with much blue between them.
        towers: f32 = 0.0, 0.0..=1.0;
        /// Thin white clouds of ice, far above the others. 0 is none, 0.5 a fine summer day, 1 nearly all of the sky.
        high: f32 = 0.0, 0.0..=1.0;
        /// 0 draws them out to long threads, 1 leaves small torn patches.
        high_torn: f32 = 0.3, 0.0..=1.0;
        /// Degrees that the threads are turned. 0 lets them run from north to south.
        high_way: f32 = 0.0, -360.0..=360.0;
        /// Every number puts the clouds elsewhere.
        seed: u32 = 0;
        /// Colours the air, not the clouds and hardly the light in the shade: 0.3,0.6,1.5 is the deep blue of postcards.
        tint: Vec3 = Vec3::ONE, 0.0..=4.0;
        /// Metres until fog hides half of the light. 0 is none.
        fog: f32 = 0.0, 0.0..=100000.0;
        fog_color: Vec3 = Vec3::new(0.6, 0.7, 0.8), 0.0..=1.0;
        /// Metres above 0 at which it is half as thick. 0 is the same at every height.
        fog_height: f32 = 80.0, 0.0..=100000.0;
        /// Multiplies the light of the sky.
        light: f32 = 1.0, 0.0..=10.0;
        wind: Vec3 = Vec3::new(2.0, 0.0, 0.5), -100.0..=100.0;
        /// How much of it falls. It brings its own clouds, the ground gets wet or white and later dry again, and what is
        /// under a roof stays as it is. No `effect` is needed.
        rain: f32 = 0.0, 0.0..=1.0;
        snow: f32 = 0.0, 0.0..=1.0;
        /// How wet the ground always is, with puddles above 0.5, and how much snow always lies.
        wet: f32 = 0.0, 0.0..=1.0;
        white: f32 = 0.0, 0.0..=1.0;
        gravity: f32 = 9.81, -100.0..=100.0;
        /// Turns the way of the sun and the moon, in radians: where shadows fall at a given hour. 0 has noon at +Z.
        turn: f32 = 0.0, -6.2832..=6.2832;
    }

    /// Something on the surfaces around it: soot, a crack, paint, a puddle or a picture. It lies on floors, walls and
    /// ground by itself, whichever way they face, but not on what moves. With a parent it is only on that one.
    pub struct Mark("mark") {
        /// soot, crack, splat, puddle, hole, scratch or dirt.
        kind: Text = Text(0);
        /// A picture instead, with holes where it is transparent.
        image: Text = Text(0);
        /// Metres across.
        size: f32 = 1.0, 0.01..=1000.0;
        /// Of splats, dirt and pictures.
        color: Vec3 = Vec3::ONE, 0.0..=1.0;
        strength: f32 = 1.0, 0.0..=1.0;
        /// Light that comes from it. Soot has embers then.
        glow: f32 = 0.0, 0.0..=1000.0;
        /// How far it reaches into things, in metres. 0 is a quarter of its size. Keep it below the thickness of a wall.
        deep: f32 = 0.0, 0.0..=1000.0;
        /// After so many it is gone. 0 stays.
        seconds: f32 = 0.0, 0.0..=100000.0;
        /// How old it is. The engine counts.
        age: f32 = 0.0;
    }

    /// A band that stays for a moment where this went: behind blades, shots, tyres and magic.
    pub struct Trail("trail") {
        /// Until its end is gone.
        seconds: f32 = 0.4, 0.02..=60.0;
        width: f32 = 0.15, 0.001..=100.0;
        /// Of its end, as a part of its width.
        tail: f32 = 0.0, 0.0..=1.0;
        /// Colours above 1 shine.
        color: Vec4 = Vec4::new(1.0, 1.0, 1.0, 0.8), 0.0..=100.0;
        /// Its width as a way on the thing itself, such as 0,1.2,0 for a blade that is 1.2 m long. With 0,0,0 it faces the camera.
        across: Vec3 = Vec3::ZERO;
    }

    /// The last look of the picture.
    pub struct Look("look") {
        bloom: f32 = 0.15, 0.0..=2.0;
        contrast: f32 = 1.0, 0.0..=3.0;
        saturation: f32 = 1.0, 0.0..=3.0;
        /// Warm above 0, cold below.
        warmth: f32 = 0.0, -1.0..=1.0;
        vignette: f32 = 0.15, 0.0..=1.0;
        grain: f32 = 0.0, 0.0..=1.0;
        /// How long the shutter is open: 0 never smears, 0.5 is what films do, 1 smears all of the way.
        motion_blur: f32 = 0.3, 0.0..=1.0;
        /// 0 is black, 1 is the whole picture.
        fade: f32 = 1.0, 0.0..=1.0;
        /// Shakes the camera: 0.3 is a step of a giant, 1 a bomb nearby. It dies away by itself.
        shake: f32 = 0.0, 0.0..=1.0;
        /// Shakes only the pad in the player's hands, such as for a shot or a landing. It dies away by itself too.
        rumble: f32 = 0.0, 0.0..=1.0;
        /// Light in so many steps, as in drawings: 3 is a cartoon, 0 is real light.
        bands: f32 = 0.0, 0.0..=16.0;
        /// Width of lines around things and along their edges, for a picture 1000 lines high.
        line: f32 = 0.0, 0.0..=10.0;
        line_color: Vec3 = Vec3::ZERO, 0.0..=1.0;
        /// Shows only so many rows of large pixels, as old games did. 0 shows all.
        pixels: f32 = 0.0, 0.0..=4096.0;
        /// Steps of each colour, with a fine pattern between them, as old screens had: 32 is a game of 1998. 0 is all.
        colors: f32 = 0.0, 0.0..=256.0;
        /// Stars on everything that glints.
        sparkle: f32 = 0.0, 0.0..=4.0;
        /// Glow and coloured spots in the lens when the sun is in the picture.
        flare: f32 = 0.0, 0.0..=4.0;
        /// Shows a dark room and the bright garden through its door at once, as eyes do: 0 is a plain camera, 0.6 much of it.
        even: f32 = 0.0, 0.0..=1.0;
        /// How much dust and smoke breaking things and blasts raise. 0.2 keeps the view free when much breaks.
        dust: f32 = 1.0, 0.0..=1.0;
        /// Pictures per second to aim for. Slow GPUs draw fewer pixels to reach it. 0 always draws all of them.
        rate: f32 = 60.0, 0.0..=1000.0;
        /// Game time against real time, for slow motion and hits that stop. Scripts slow down with it, so they
        /// couldn't end a pace of 0: a menu that pauses the game stops its things instead.
        pace: f32 = 1.0, 0.02..=4.0;
    }
}

impl Place {
    pub fn at(x: f32, y: f32, z: f32) -> Self {
        Self { position: Vec3::new(x, y, z), ..Self::default() }
    }
    pub fn forward(&self) -> Vec3 {
        self.rotation * -Vec3::Z
    }
    pub fn right(&self) -> Vec3 {
        self.rotation * Vec3::X
    }
    pub fn affine(&self) -> aero_math::Affine {
        aero_math::Affine { position: self.position, rotation: self.rotation, scale: self.scale }
    }
}

impl Controls {
    pub const JUMP: u32 = 1;
    pub const ATTACK: u32 = 2;
    pub const HEAVY: u32 = 4;
    pub const BLOCK: u32 = 8;
    pub const DASH: u32 = 16;
    pub const USE: u32 = 32;
    pub const CROUCH: u32 = 64;
    pub const SPRINT: u32 = 128;
    pub const RELOAD: u32 = 256;
    pub const AIM: u32 = 512;
    pub const NEXT: u32 = 1024;
    pub const LAST: u32 = 2048;
    pub const MENU: u32 = 4096;
    pub const A: u32 = 8192;
    pub const B: u32 = 16384;
    pub const C: u32 = 32768;
    pub const D: u32 = 1 << 16;
    pub const E: u32 = 1 << 17;
    pub const F: u32 = 1 << 18;
    pub const G: u32 = 1 << 19;
    pub const H: u32 = 1 << 20;
    pub const I: u32 = 1 << 21;
    /// No action: the player used a pad last, and not keyboard or mouse. Hints should show its buttons.
    pub const PAD: u32 = 1 << 31;
    /// No action: the pad that the player used has gone, and nothing was pressed since. A good moment to open the menu.
    pub const PAD_LOST: u32 = 1 << 30;
    /// The actions without what only tells about the pad.
    pub const DOES: u32 = (1 << 22) - 1;

    /// Every action and its name, for settings and for agents.
    pub const ACTIONS: [(&'static str, u32); 22] = [
        ("jump", Self::JUMP),
        ("attack", Self::ATTACK),
        ("heavy", Self::HEAVY),
        ("block", Self::BLOCK),
        ("dash", Self::DASH),
        ("use", Self::USE),
        ("crouch", Self::CROUCH),
        ("sprint", Self::SPRINT),
        ("reload", Self::RELOAD),
        ("aim", Self::AIM),
        ("next", Self::NEXT),
        ("last", Self::LAST),
        ("menu", Self::MENU),
        ("a", Self::A),
        ("b", Self::B),
        ("c", Self::C),
        ("d", Self::D),
        ("e", Self::E),
        ("f", Self::F),
        ("g", Self::G),
        ("h", Self::H),
        ("i", Self::I),
    ];

    pub fn holds(&self, action: u32) -> bool {
        self.held & action != 0
    }
    pub fn presses(&self, action: u32) -> bool {
        self.pressed & action != 0
    }
    pub fn releases(&self, action: u32) -> bool {
        self.released & action != 0
    }
}

/// The camera that this player sees through.
pub fn view_of(world: &aero_world::World, player: u32) -> Option<Entity> {
    let (ids, all) = crate::rows::<Camera>(world);
    let mine = ids.iter().zip(all).filter(|c| c.1.player == player || c.1.player == 0);
    let best = mine.max_by_key(|(i, c)| (c.rank, c.player == player, u32::MAX - **i))?;
    world.entity(*best.0)
}

/// What this player controls.
pub fn figure_of(world: &aero_world::World, player: u32) -> Option<Entity> {
    let (ids, all) = crate::rows::<Controls>(world);
    world.entity(*ids.iter().zip(all).find(|c| c.1.player == player)?.0)
}

/// The row that belongs to the player at this computer: a copy for them, see `Guests`, or else the first.
pub fn own<T: crate::Component>(world: &aero_world::World) -> Option<T> {
    let (ids, all) = crate::rows::<T>(world);
    let is_mine = |id: &u32| crate::row_of::<Guests>(world, *id).is_some_and(|g| g.player == world.me);
    let at = if world.me == 0 { None } else { ids.iter().position(is_mine) };
    all.get(at.unwrap_or(0)).copied()
}

impl Walker {
    /// Whether it is in water that is too deep to stand in. On the ground far below the surface it still swims.
    pub fn swims(&self) -> bool {
        let stands = self.grounded != 0 && self.depth < self.height * 1.1;
        self.depth > self.height * 0.66 && !stands && self.flying == 0
    }
}

/// The cameras that somebody sees through. The same on every computer, unlike the view of the player who sits there.
pub fn views(world: &aero_world::World) -> Vec<Entity> {
    let all = crate::rows::<Camera>(world).1.iter().fold(1u32, |bits, c| bits | 1 << (c.player & 31));
    let mut out: Vec<Entity> = (0..32).filter(|p| all >> p & 1 == 1).filter_map(|p| view_of(world, p)).collect();
    out.sort_by_key(|e| e.index);
    out.dedup();
    out
}

/// All of the above.
pub fn engine_components() -> Vec<crate::parts::Needed> {
    use crate::parts::Needed;
    vec![
        Needed::of::<Place>(),
        Needed::of::<Model>(),
        Needed::of::<Material>(),
        Needed::of::<Light>(),
        Needed::of::<Camera>(),
        Needed::of::<Body>(),
        Needed::of::<Walker>(),
        Needed::of::<Momentum>(),
        Needed::of::<Force>(),
        Needed::of::<Seat>(),
        Needed::of::<Sits>(),
        Needed::of::<Mover>(),
        Needed::of::<Moving>(),
        Needed::of::<Animator>(),
        Needed::of::<Locomotion>(),
        Needed::of::<Blending>(),
        Needed::of::<States>(),
        Needed::of::<Agile>(),
        Needed::of::<SpringBone>(),
        Needed::of::<Timeline>(),
        Needed::of::<Reach>(),
        Needed::of::<Sound>(),
        Needed::of::<Effect>(),
        Needed::of::<Mark>(),
        Needed::of::<Label>(),
        Needed::of::<Sprite>(),
        Needed::of::<Controls>(),
        Needed::of::<Guests>(),
        Needed::of::<Sky>(),
        Needed::of::<Look>(),
        Needed::of::<Graphics>(),
        Needed::of::<Trail>(),
        Needed::of::<JointLink>(),
        Needed::of::<Door>(),
        Needed::of::<Lift>(),
        Needed::of::<Car>(),
        Needed::of::<Wheel>(),
        Needed::of::<Terrain>(),
        Needed::of::<Earth>(),
        Needed::of::<Water>(),
        Needed::of::<RagdollRig>(),
        Needed::of::<Cloth>(),
        Needed::of::<Rope>(),
        Needed::of::<HitSweep>(),
        Needed::of::<Breakable>(),
        Needed::of::<Blast>(),
        Needed::of::<Smoke>(),
        Needed::of::<FlatWorld>(),
        Needed::of::<OneWayPlatform>(),
        Needed::of::<TileMap2D>(),
        Needed::of::<Bones2D>(),
        Needed::of::<Ladder>(),
        Needed::of::<WalkerExtra2D>(),
        Needed::of::<JointLink2D>(),
        Needed::of::<Conveyor2D>(),
        Needed::of::<Goal>(),
        Needed::of::<Eyes>(),
        Needed::of::<Ears>(),
        Needed::of::<SenseTag>(),
        Needed::of::<Noise>(),
        Needed::of::<NavDoor>(),
        Needed::of::<NavJump>(),
        Needed::of::<Mind>(),
        Needed::of::<SoundMeta>(),
        Needed::of::<Room>(),
        Needed::of::<Loudness>(),
        Needed::of::<Keys>(),
        Needed::of::<Group>(),
        Needed::of::<Filled>(),
        Needed::of::<Member>(),
        Needed::of::<Screen>(),
        Needed::of::<Tempo>(),
        Needed::of::<Panel>(),
        Needed::of::<Save>(),
        Needed::of::<Lasting>(),
        Needed::of::<Tween>(),
        Needed::of::<Music>(),
    ]
}

/// For the host to define first.
pub fn engine_schemas() -> Vec<aero_world::Schema> {
    engine_components().iter().map(|n| (n.schema)()).collect()
}
