# Components

Everything in a game is a thing with a name and some of these. `add crate place position=0,2,0 model shape=box body`
makes one of three. `crate.place.position` is the address of a field. Units are metres, seconds, kilograms and radians;
a rotation is written in degrees as yaw,pitch,roll: turned to the left, then up, then tilted. Y is up, and -Z is forward.

Written by `aero pages`, from the same words that `help NAME` gives.

[agile](#agile) · [animator](#animator) · [blast](#blast) · [blend](#blend) · [body](#body) · [bones_2d](#bones_2d) · [breakable](#breakable) · [camera](#camera) · [car](#car) · [cloth](#cloth) · [controls](#controls) · [conveyor_2d](#conveyor_2d) · [door](#door) · [ears](#ears) · [earth](#earth) · [effect](#effect) · [eyes](#eyes) · [filled](#filled) · [flat_world](#flat_world) · [force](#force) · [goal](#goal) · [graphics](#graphics) · [group](#group) · [guests](#guests) · [hit_sweep](#hit_sweep) · [joint_2d](#joint_2d) · [joint_link](#joint_link) · [keys](#keys) · [label](#label) · [ladder](#ladder) · [lasting](#lasting) · [lift](#lift) · [light](#light) · [locomotion](#locomotion) · [look](#look) · [loudness](#loudness) · [mark](#mark) · [material](#material) · [member](#member) · [mind](#mind) · [model](#model) · [momentum](#momentum) · [mover](#mover) · [moving](#moving) · [music](#music) · [nav_door](#nav_door) · [nav_jump](#nav_jump) · [noise](#noise) · [one_way](#one_way) · [panel](#panel) · [place](#place) · [ragdoll](#ragdoll) · [reach](#reach) · [room](#room) · [rope](#rope) · [save](#save) · [screen](#screen) · [seat](#seat) · [sense_tag](#sense_tag) · [sits](#sits) · [sky](#sky) · [smoke](#smoke) · [sound](#sound) · [sound_meta](#sound_meta) · [spring_bone](#spring_bone) · [sprite](#sprite) · [states](#states) · [tempo](#tempo) · [terrain](#terrain) · [tile_map2d](#tile_map2d) · [timeline](#timeline) · [trail](#trail) · [tween](#tween) · [walker](#walker) · [walker_2d](#walker_2d) · [water](#water) · [wheel](#wheel)

## agile

Lets a `walker` get over things by itself, without marks in the level: it vaults low walls that it runs against, climbs on higher ones, leaps over gaps, ducks below beams and rolls off a fall. `walker.wish` says where it wants to go.

| Field | Kind, usual value and range | |
|---|---|---|
| `over` | f32 = 1.2 (0 to 3) | How high a thin wall may be for a vault, in metres. |
| `climb` | f32 = 2.2 (0 to 4) | The highest edge it climbs on. 0 never climbs. |
| `leap` | f32 = 3.5 (0 to 10) | The widest gap it leaps over, if there is ground beyond. 0 never leaps. |
| `duck` | u32 = 1 (0 to 1) | 1 ducks below what is at the height of its head. |
| `roll` | f32 = 6.5 (0 to 100) | How fast a fall has to be for a roll, in metres per second. 0 never rolls. |
| `doing` | text = "" | The engine says what it does (`vault`, `climb`, `leap`, `duck`, `roll`, `ladder`), or nothing. Meanwhile `walker.flying` is 2. |
| `time` | f32 = 0 | Seconds since it began, and how long all of it takes. |
| `long` | f32 = 0 |  |
| `from` | vec3 = 0,0,0 | Where its feet were, the top of what is in the way, and where its feet will be. |
| `edge` | vec3 = 0,0,0 |  |
| `to` | vec3 = 0,0,0 |  |
| `fall` | f32 = 0 | How fast it falls. |
| `on` | entity = none | The ladder that it is on. `edge` is then the side of it, how high the feet are on it, and how fast it climbs. |

## animator

Plays animations of its model. People have recorded moves. Those that go on until another clip is asked for: `wave`, `cheer`, `talk`, `laugh`, `cry`, `sit` (the seat is 0.45 high and 0.4 behind the place), `guard`, `block`, `aim`, `dance`, `dance2`. They sit down and get up by themselves, `active` tells it. Those that end, and leave the body to `locomotion` again: `punch`, `punch2`, `punch3`, `kick`, `kick2`, `slash1`, `slash2`, `slash3`, `throw`, `pickup`, `drink`, `yawn`. Once more: `time` 0. Made by code: `point`, `shoot`, `push`, `crouch`, `climb`, `swim`, `hit_front`, `hit_back`, `hit_left`, `hit_right`, `die1`, `die2`, `idle1` to `idle3`. While somebody walks: `layer_clip=wave layer_mask=upper_arm_r`, or `layer_mask=torso`. `motions/moves_salute.bvh` in the game is one more, `salute`, and with `_loop` at the end of the name it goes on.

| Field | Kind, usual value and range | |
|---|---|---|
| `clip` | text = "" | Request a clip. Returning to the outgoing clip reverses the fade. A third one begins at once, and fades from the mix that is shown then; only the moves of people wait for the end of the fade. Set blend to zero for a cut. |
| `speed` | f32 = 1 (-10 to 10) |  |
| `blend` | f32 = 0.2 (0 to 5) | Seconds to blend. |
| `looping` | u32 = 1 (0 to 1) |  |
| `active` | text = "" | Simulation-owned playback state, saved with the world for mid-fade replays. |
| `active_shape` | text = "" |  |
| `previous` | text = "" |  |
| `previous_time` | f32 = 0 |  |
| `blend_elapsed` | f32 = 0 |  |
| `older` | text = "" | What `previous` was still fading from, and how far that was. |
| `older_time` | f32 = 0 |  |
| `older_share` | f32 = 0 |  |
| `time` | f32 = 0 | Seconds into the clip. |
| `ended` | u32 = 0 (0 to 1) | The engine says 1 when a clip that doesn't loop has ended. |
| `layer_clip` | text = "" | Optional second clip blended over `layer_mask` (e.g. wave or aim while legs walk). |
| `layer_mask` | text = "" | Joint name whose subtree receives `layer_clip`. Empty affects all joints. |
| `layer_weight` | f32 = 1 (0 to 1) |  |
| `layer_time` | f32 = 0 |  |
| `layer_speed` | f32 = 1 (-10 to 10) |  |
| `layer_looping` | u32 = 1 (0 to 1) |  |
| `layer_blend` | f32 = 0 (0 to 5) | Seconds to fade from one `layer_clip` to another, or in from none and out to none. Leave weight and mask as they are. |
| `layer_active` | text = "" | Kept by the engine for that fade. |
| `layer_active_time` | f32 = 0 |  |
| `layer_previous` | text = "" |  |
| `layer_previous_time` | f32 = 0 |  |
| `layer_elapsed` | f32 = 0 |  |
| `additive_clip` | text = "" | Optional additive clip (e.g. hit reaction) applied on top of base and layer poses. |
| `additive_weight` | f32 = 1 (0 to 1) |  |
| `additive_time` | f32 = 0 |  |
| `additive_speed` | f32 = 1 (-10 to 10) |  |
| `additive_looping` | u32 = 0 (0 to 1) |  |
| `additive_from` | f32 = 0 | The second of that clip which adds nothing. What is added is how it differs from there. |
| `added_2_clip` | text = "" | Another one on top, so that a recoil can come over an aim. |
| `added_2_weight` | f32 = 1 (0 to 1) |  |
| `added_2_time` | f32 = 0 |  |
| `added_2_speed` | f32 = 1 (-10 to 10) |  |
| `added_2_looping` | u32 = 0 (0 to 1) |  |
| `added_2_from` | f32 = 0 |  |

## blast

An explosion. It throws bodies and walkers, breaks what is `breakable`, and pushes smoke and water away.

| Field | Kind, usual value and range | |
|---|---|---|
| `power` | f32 = 5 (0.001 to 100000) | Kilograms of explosive: a grenade has 0.2, a car bomb 100. |
| `push` | f32 = 1 (0 to 100) | How much further than usual it throws things. |
| `go` | u32 = 0 | Goes up for one explosion. One that begins with 1 goes off at once. |
| `soot` | f32 = 1 (0 to 1) | How black it leaves what is around. 0 leaves no soot. |

## blend

Several clips at once, more of one or the other by how fast it goes. It is seen while `animator.clip` is empty, and in place of `locomotion`. `clips="idle=0 walk=1.6 run=4.5"` says at which speed each clip is right, and `clips="idle=0,0 walk=0,1.6 back=0,-1.2 left=-1.4,0 right=1.4,0"` how fast to the right and ahead. The clips are those of the model, or the moves that `animator` knows. All are at the same part of their cycle, so the feet of a walk and a run agree.

| Field | Kind, usual value and range | |
|---|---|---|
| `clips` | text = "" |  |
| `at` | vec2 = 0,0 | Where it should be between the clips, if `follows` is 0: X alone, or X and Y. |
| `follows` | u32 = 1 (0 to 1) | 1 goes by the speed of its `walker` or `body`. 0 leaves `at` to scripts and tweens, such as for aiming up and down. |
| `smooth` | f32 = 0.12 (0 to 10) | Seconds until it is about where it should be. |
| `speed` | f32 = 1 (-10 to 10) |  |
| `fade` | f32 = 0.2 (0 to 5) | Seconds to a clip of `animator` and back. |
| `now` | vec2 = 0,0 | The engine says where it is, how far in the cycle (0 to 1), and how much of it is seen. |
| `phase` | f32 = 0 |  |
| `share` | f32 = 1 (0 to 1) |  |

## body

A solid thing that falls, collides and is pushed.

| Field | Kind, usual value and range | |
|---|---|---|
| `kind` | u32 = 2 (0 to 2) | 0 never moves, 1 is moved by scripts and pushes others, 2 obeys physics. |
| `shape` | u32 = 0 (0 to 6) | 0 fits the model (its true faces where it stands still, else a box, ball, cylinder or hull), 1 box, 2 sphere, 3 capsule, 4 cylinder, 5 the hull, 6 every triangle. |
| `half` | vec3 = 0,0,0 (0 to 1000) | Half sizes in metres. For round shapes X is the radius and Y half the height. 0 takes the model's. |
| `velocity` | vec3 = 0,0,0 |  |
| `spin` | vec3 = 0,0,0 | Radians per second about each axis. |
| `density` | f32 = 400 (0.1 to 30000) | Kilograms per cubic metre. Water has 1000. |
| `friction` | f32 = 0.6 (0 to 5) |  |
| `bounce` | f32 = 0 (0 to 1) |  |
| `gravity` | f32 = 1 (-10 to 10) | Multiplies gravity. |
| `sensor` | u32 = 0 (0 to 1) | Notices others (including moving `walker`s) with `enter` and `leave` events, without stopping them. |
| `upright` | u32 = 0 (0 to 1) | 1 keeps it upright. |
| `made` | text = "" | How it sounds and what flies off when it is hit: stone, wood, metal, glass, flesh, dirt, brick or water. Empty guesses it from `material` and `density`. |

## bones_2d

Bends the `sprite` of the same entity like a body. Each bone is something with a `place` that hangs at the picture or at another bone: `add hero sprite image=hero.png size=1,2 bones_2d bones="chest=0,0.2,0,0.7 arm=0.2,0.6,0.45,0.1"`, then `add chest place parent=hero position=0,0.2,0` and `add arm place parent=chest position=0.2,0.4,0`. Turning arm.place.rotation, by a tween, a script or a scene, swings that part of the picture.

| Field | Kind, usual value and range | |
|---|---|---|
| `bones` | text = "" | NAME=X,Y,X2,Y2 for each: where it begins and ends on the picture while it is at rest, in metres from the middle. At rest a bone lies at its beginning and isn't turned. NAME=X,Y is a round one, such as a head. |
| `cells` | vec2 = 8,8 (1 to 32) | Columns and rows of the grid that bends. More are smoother. |

## breakable

A `body` that breaks into pieces where something hits it, and falls where nothing carries it any more.

| Field | Kind, usual value and range | |
|---|---|---|
| `kind` | text = "" | stone, brick, wood or glass. |
| `piece` | f32 = 0.4 (0.02 to 100) | About how long a piece is, in metres. |
| `strength` | f32 = 1 (0.001 to 1000) | How much more than usual it holds. |
| `seed` | u32 = 1 | Another number breaks it in another way. |
| `shatter` | u32 = 0 (0 to 1) | Set it to 1, and everything falls apart. |
| `loose` | u32 = 0 | Pieces that came off, written by the engine. |

## camera

An eye. The one with the highest rank is what the screen shows.

| Field | Kind, usual value and range | |
|---|---|---|
| `angle` | f32 = 1.05 (0.05 to 3) | The whole vertical angle, in radians. |
| `near` | f32 = 0.05 (0.001 to 10) |  |
| `flat` | f32 = 0 (0 to 10000) | Above 0 there is no perspective, and this many metres fit in the height. For 2D and 2.5D. |
| `exposure` | f32 = 0 (-10 to 10) | Stops of exposure, on top of the automatic one. |
| `metered` | f32 = 1 (0 to 1) | How much the exposure follows the light in the picture. 1 does as eyes do. 0 leaves it to `exposure` alone, where 0 is right for a sunny day and 6 for a lit room: nothing that comes into view makes the rest darker. |
| `adapt` | f32 = 1 (0 to 100) | How many times as fast as eyes it follows. 0 keeps what it was in the first picture. |
| `focus` | f32 = 0 (0 to 10000) | Metres to what is sharp. 0 keeps everything sharp. |
| `lens` | f32 = 0.03 (0 to 1) | How wide the lens is open, in metres: how much things blur before and behind the focus. An eye has 0.004. |
| `rank` | i32 = 0 |  |
| `soft` | f32 = 1 (0 to 10) | How soft things get that are out of focus. 1 is a usual portrait lens. |
| `player` | u32 = 0 (0 to 15) | Whose eye it is when several play together. The host is 0. With a higher rank, 0's is seen by all. |

## car

Something to drive, on an entity with a moving `Body` that looks along -Z. With `controls mover=` on it whoever plays drives it. The command `wheels NAME` gives it wheels that one sees.

| Field | Kind, usual value and range | |
|---|---|---|
| `kind` | u32 = 0 (0 to 4) | 0 car, 1 motorbike, 2 boat, 3 hovercraft, 4 plane. |
| `throttle` | f32 = 0 (-1 to 1) | Below 0 it goes backwards, or brakes while it still rolls forwards. |
| `brake` | f32 = 0 (0 to 1) |  |
| `steer` | f32 = 0 (-1 to 1) | 1 to the right. |
| `pitch` | f32 = 0 (-1 to 1) | Of a plane: 1 raises its nose, -1 lowers it. |
| `handbrake` | u32 = 0 (0 to 1) |  |
| `wheel_radius` | f32 = 0.4 (0.05 to 5) |  |
| `wheel_base` | f32 = 2.6 (0.2 to 20) |  |
| `track_width` | f32 = 1.6 (0.2 to 10) |  |
| `rest_length` | f32 = 0.35 (0.05 to 5) |  |
| `suspension` | f32 = 35000 (100 to 500000) |  |
| `damping` | f32 = 4500 (10 to 50000) |  |
| `engine_torque` | f32 = 450 (0 to 50000) |  |
| `gear` | i32 = 1 | Current gear, written by engine. |
| `rpm` | f32 = 900 | Current engine RPM, written by engine. |
| `grounded_wheels` | u32 = 0 (0 to 4) | Count of wheels touching ground, written by engine. |

## cloth

XPBD cloth grid reacting to gravity, wind, and world collisions.

| Field | Kind, usual value and range | |
|---|---|---|
| `cols` | u32 = 6 (2 to 64) |  |
| `rows` | u32 = 6 (2 to 64) |  |
| `spacing` | f32 = 0.25 (0.02 to 5) |  |
| `node_mass` | f32 = 0.1 (0.001 to 100) |  |
| `tear_ratio` | f32 = 0 (0 to 20) | Stretch ratio that tears a link (0 is untearable). |
| `pin_top` | u32 = 1 (0 to 2) | 1 pins the top row to `Place` or `pin_body`, 2 the left edge, as a flag at its pole. |
| `pin_body` | entity = none |  |
| `wind_drag` | f32 = 1.5 (0 to 20) |  |
| `torn` | u32 = 0 | Torn constraint count, written by engine. |

## controls

What the player holds down. One for each player, on the entity that they control.

| Field | Kind, usual value and range | |
|---|---|---|
| `walk` | vec2 = 0,0 (-1 to 1) | Right and forward, up to a length of 1. |
| `look` | vec2 = 0,0 (-3.2 to 3.2) | Turning since the last tick, in radians: right and up. |
| `held` | u32 = 0 | One bit for each action. See `Controls::JUMP` and the others. |
| `pressed` | u32 = 0 | Those that went down in this tick. |
| `released` | u32 = 0 | Those that went up in this tick. |
| `player` | u32 = 0 (0 to 15) | Who controls it when several play together. The host, or who plays alone, is 0. |
| `down` | u32 = 0 | Like `held`, but also while a scene keeps the player from doing anything. |

## conveyor_2d

Sets tangent conveyor speed on an entity's 2D `Body`.

| Field | Kind, usual value and range | |
|---|---|---|
| `speed` | f32 = 2 (-100 to 100) |  |

## door

Hinged door driven toward closed (0) or `open_angle` (open = 1).

| Field | Kind, usual value and range | |
|---|---|---|
| `frame` | entity = none | Frame entity the door hangs from (must have a `Body`). Empty takes what stands still at the hinge. |
| `hinge_offset` | vec3 = 0,0,0 | Hinge anchor offset in this door's local space. |
| `axis` | vec3 = 0,1,0 | Hinge rotation axis in local space. |
| `open_angle` | f32 = 1.57 (-3.14 to 3.14) | Angle in radians when open. |
| `speed` | f32 = 3 (0.1 to 20) | Swing speed in rad/s. |
| `torque` | f32 = 120 (0 to 100000) | Motor torque holding or swinging the door. |
| `open` | u32 = 0 (0 to 1) | Set to 1 to open, 0 to close. |
| `near` | f32 = 0 (0 to 50) | Metres from which it opens for whoever walks up to it, away from them, and it closes behind them. 0 for not by itself. |
| `angle` | f32 = 0 | Current angle relative to closed, written by engine. |

## ears

Hearing receiver detecting `Noise` emissions with distance falloff and memory.

| Field | Kind, usual value and range | |
|---|---|---|
| `threshold` | f32 = 0.05 (0 to 10) |  |
| `range_mult` | f32 = 1 (0 to 10) |  |
| `memory_time` | f32 = 3 (0 to 120) |  |
| `last_source` | entity = none | Most recent or strongest remembered sound source (engine-owned). |
| `last_pos` | vec3 = 0,0,0 | Position of that sound (engine-owned). |
| `heard_loudness` | f32 = 0 | Perceived loudness of that sound (engine-owned). |

## earth

One change to the ground or its plants. Its middle is the entity's `place`, so it moves, copies, animates and undoes like anything else. Changes apply sorted by `order`, then by entity.

| Field | Kind, usual value and range | |
|---|---|---|
| `how` | text = "" | raise, flatten, slope, smooth, paint, road, river, clear or plant. |
| `radius` | f32 = 10 (0.1 to 500) | Metres from the middle, for round changes. |
| `amount` | f32 = 0 (-1000 to 2000) | Metres to raise, height to flatten to, or depth for a river. |
| `look` | text = "" | Ground look (grass..river) or plant kind (oak, pine, birch, bush, stone, boulder, flower, grass). |
| `width` | f32 = 4 (0.5 to 64) | Width in metres, for a road or a river. |
| `points` | text = "" | Offsets from `place.position` for roads and rivers, separated by `\|`: `x,y,z\|x,y,z`. |
| `order` | u32 = 0 | Lower numbers apply first. Ties break by entity number. |

## effect

Sends out particles.

| Field | Kind, usual value and range | |
|---|---|---|
| `kind` | text = "" | fire (gives light by itself; size 0.25 is a torch, 1 a campfire, 5 a burning shed), smoke, sparks, explosion, dust, rain, snow, magic, splash, spray (a jet of water along its Y), portal or leaves. |
| `amount` | f32 = 1 (0 to 10) |  |
| `size` | f32 = 1 (0.01 to 100) |  |
| `color` | vec3 = 1,1,1 (0 to 10) |  |
| `on` | u32 = 1 (0 to 1) |  |
| `burst` | u32 = 0 | Goes up for one burst. |
| `life` | f32 = 1 (0.02 to 50) | The next ones make a kind of your own out of it, as times what is usual. How long a particle lives. |
| `speed` | f32 = 1 (0 to 50) |  |
| `weight` | f32 = 1 (-20 to 20) | How heavy they are: 0 floats, -1 falls up. |
| `swirl` | f32 = 0 (0 to 100) | How much they swirl. Kinds that don't by themselves begin at 0. |
| `around` | f32 = 0 (0 to 500) | Metres around the place in which they begin. 0 is as usual. |
| `pull` | f32 = 0 (-500 to 500) | Pulls them to the place, or below 0 away from it. |

## eyes

Sight cone with line-of-sight ray occlusion and fading memory.

| Field | Kind, usual value and range | |
|---|---|---|
| `range` | f32 = 20 (0.1 to 500) |  |
| `half_fov` | f32 = 0.9 (0.05 to 3.14) | Horizontal half-FOV angle (rad). |
| `half_pitch` | f32 = 0.6 (0.05 to 1.57) | Vertical half-FOV angle (rad). |
| `eye_height` | f32 = 1.5 (-5 to 20) | Vertical offset above `Place.position` for the eye ray origin. |
| `memory_time` | f32 = 4 (0 to 120) | Seconds remembered after losing direct sight. |
| `mask` | u32 = 1 | Bitmask tested against `SenseTag.bits` when tags exist. |
| `best_target` | entity = none | Highest-confidence seen or remembered entity (engine-owned). |
| `best_pos` | vec3 = 0,0,0 | Last known position of `best_target` (engine-owned). |
| `seeing` | u32 = 0 (0 to 1) | 1 while actively seeing `best_target` this tick (engine-owned). |

## filled

Kept by the engine: what a group brought in, and where its things were put.

| Field | Kind, usual value and range | |
|---|---|---|
| `me` | entity = none |  |
| `file` | text = "" |  |
| `position` | vec3 = 0,0,0 |  |
| `rotation` | quat = 0,0,0 |  |
| `scale` | vec3 = 1,1,1 |  |

## flat_world

Marks a world as flat (2D XY). Put on entity `"sky"` (or any entity) to activate `aero-mech2d`.

| Field | Kind, usual value and range | |
|---|---|---|
| `enabled` | u32 = 1 (0 to 1) | 1 enables flat 2D simulation. |
| `gravity` | f32 = 9.81 (-100 to 100) | Gravity magnitude along -Y (m/s^2). |

## force

Power over all that is loose around its place: `body` things, pieces of broken walls, and walkers. Hang it before a camera with `place parent=eye position=0,0,-5`, and switch `on` with a key. `throw` lets go of all at once.

| Field | Kind, usual value and range | |
|---|---|---|
| `does` | text = "" | pull, push, hold (a ball of things in the air), orbit, lift, freeze, weight (`way` is the gravity in there), wind (`way` is its speed), break (all that is `breakable`, and its pieces fly along `way`), or mend (broken things fly together again, others go back to where they began). |
| `on` | u32 = 1 (0 to 1) |  |
| `reach` | f32 = 8 (0.1 to 1000) | Metres around the place. |
| `strength` | f32 = 10 (0 to 1000) | Metres per second each second for pull and push, the speed for hold, orbit and lift. For mend 10 takes 2 seconds, 20 one. |
| `way` | vec3 = 0,0,0 (-500 to 500) | For weight and wind, as its place is turned. |
| `throw` | vec3 = 0,0,0 (-500 to 500) | Set it to a speed, such as 0,2,-25 for ahead: all that it rules flies off, and `on` becomes 0. Sends `thrown`. |
| `most` | u32 = 400 (0 to 20000) | How many things at most, the nearest first. |
| `heaviest` | f32 = 4000 (0 to 1000000) | Kilograms that are too heavy for it. |
| `takes` | u32 = 0 (0 to 2) | 0 takes all, 1 only pieces of broken things, 2 only whole things. |
| `walkers` | u32 = 1 (0 to 1) | 0 leaves walkers alone. |
| `spares` | entity = none | Never moves this one: whoever uses it. |
| `held` | u32 = 0 | The engine says how many it moves. |

## goal

Navigation goal steering an entity's `Walker` along a path around others.

| Field | Kind, usual value and range | |
|---|---|---|
| `active` | u32 = 1 (0 to 1) | 1 enables navigation toward `target` or `position`. |
| `target` | entity = none | Entity to follow; when `Entity::NONE`, uses `position`. |
| `position` | vec3 = 0,0,0 | World-space destination when `target` is none. |
| `speed` | f32 = 3.5 (0 to 50) | Desired walk speed (m/s). |
| `turns` | f32 = 9 (0 to 100) | Radians per second at which it turns to where it goes. 0 leaves how it stands to others. |
| `radius` | f32 = 0.4 (0.1 to 5) | Avoidance radius (m). |
| `stop_dist` | f32 = 0.6 (0.05 to 20) | Distance considered arrived (m). |
| `state` | u32 = 0 (0 to 4) | 0 idle, 1 moving, 2 traversing link, 3 arrived, 4 stuck (engine-owned). |
| `repath` | u32 = 0 (0 to 1) | Set to 1 to force a fresh path query (engine resets to 0). |
| `jump_speed` | f32 = 5 (0 to 50) | Upward speed written to `Walker.jump` when crossing a jump link. |

## graphics

What the player chose in the game's settings, to get more pictures per second or a better one. Put it on an entity called `graphics` that is `lasting`, and let a menu bind `graphics.graphics.level` and the others. Without it all is drawn.

| Field | Kind, usual value and range | |
|---|---|---|
| `level` | u32 = 0 (0 to 5) | 0 chooses by the graphics card, 1 is light for weak ones, 2 is between, 3 is all, and 4 goes by the fields below. 5 is plain, for computers without a graphics card: 0 takes it there. |
| `rays` | u32 = 2 (0 to 2) | 0 draws shadows as maps and light from around as sky, which any card can. 1 traces few rays, 2 all of them. |
| `shadows` | u32 = 2 (0 to 2) | Without rays: 0 has no shadows, 1 simple ones, 2 soft ones. |
| `corners` | u32 = 1 (0 to 1) | Without rays: 1 darkens corners. |
| `blur` | u32 = 1 (0 to 1) | 1 lets fast things smear, as much as `look.motion_blur` says. |
| `surfaces` | u32 = 1 (0 to 1) | 0 leaves out the game's surfaces, the sheets in `surfaces/` that faces take by number, with any level. |
| `grass` | f32 = 1 (0 to 1) | How much of the grass there is, with any level. |
| `scale` | f32 = 1 (0.4 to 1) | How much of the picture's width and height is drawn at most, with any level. The rest is worked out. |
| `rate` | f32 = 0 (0 to 1000) | Pictures per second to aim for by drawing fewer pixels, with any level. 0 takes `look.rate`. |

## group

Brings in everything that a file of commands makes, around this entity's place. The file is written like start.aero. `door` in it is called NAME-door here, and moving or turning this moves all of it. One file serves many groups: saving it changes them all while the game runs, except for what became different in one of them.

| Field | Kind, usual value and range | |
|---|---|---|
| `file` | text = "" | Such as gate.aero. `pack gate.aero post-* lamp` writes one out of things that are there. Another name exchanges what is inside. |
| `near` | f32 = 0 (0 to 100000) | Only there while a player or camera is within so many metres. 0 is always. This is how a large world streams. |
| `on` | u32 = 1 (0 to 1) | 0 takes everything away, such as a level that is over. |
| `keep` | u32 = 1 (0 to 1) | Remembers what was changed, broken or taken when it goes away and comes back. 0 starts as new each time. |

## guests

On the entity that player 0 controls: whoever joins the game gets a copy of it, with all that hangs on it and its camera. The copies of `hero` are called `hero-p1`, `hero-p2`.. and go when their player leaves. An entity with settings, such as `keys` and `loudness`, is copied too, and each player keeps their own values.

| Field | Kind, usual value and range | |
|---|---|---|
| `most` | u32 = 8 (1 to 16) | With the host. |
| `apart` | vec3 = 1.5,0,0 | Metres from one player to the next when they come. |
| `copy_of` | entity = none | What this is a copy of. |
| `player` | u32 = 0 (0 to 15) | Whose copy it is. |

## hit_sweep

Swept fight hitbox reporting each hit entity once per `trigger` with place and direction.

| Field | Kind, usual value and range | |
|---|---|---|
| `active` | u32 = 0 (0 to 1) |  |
| `trigger` | u32 = 0 | Increment to start a fresh swing and clear already-hit entities. |
| `shape` | u32 = 0 (0 to 2) | 0 sphere, 1 box, 2 capsule. |
| `half` | vec3 = 0.4,0.4,0.4 (0.01 to 50) |  |
| `move_vec` | vec3 = 0,0,-2 | Sweep displacement relative to entity orientation. |
| `ignore` | entity = none | Attacker entity ignored by this sweep. |
| `hits` | u32 = 0 | Unique entities hit during the current trigger, written by engine. |

## joint_2d

Connects this entity's 2D `Body` to `target`'s 2D `Body`.

| Field | Kind, usual value and range | |
|---|---|---|
| `target` | entity = none |  |
| `kind` | u32 = 0 (0 to 5) | 0 fixed, 1 hinge, 2 slider, 3 distance, 4 rope, 5 spring. |
| `anchor_a` | vec2 = 0,0 |  |
| `anchor_b` | vec2 = 0,0 |  |
| `axis` | vec2 = 1,0 |  |
| `limit_on` | u32 = 0 (0 to 1) |  |
| `min_val` | f32 = -1.57 |  |
| `max_val` | f32 = 1.57 |  |
| `rest_len` | f32 = 1 (0 to 1000) |  |
| `spring_hz` | f32 = 0 (0 to 60) |  |
| `spring_damp` | f32 = 0.5 (0 to 10) |  |
| `motor_on` | u32 = 0 (0 to 1) |  |
| `motor_speed` | f32 = 0 (-100 to 100) |  |
| `motor_force` | f32 = 50 (0 to 100000) |  |
| `break_force` | f32 = 0 (0 to 1000000) |  |
| `ignore_pair` | u32 = 1 (0 to 1) |  |
| `broken` | u32 = 0 (0 to 1) |  |

## joint_link

Connects this entity's `Body` to `target`'s `Body` with a physics joint.

| Field | Kind, usual value and range | |
|---|---|---|
| `target` | entity = none | Other entity (must have a `Body`). |
| `kind` | u32 = 0 (0 to 5) | 0 fixed, 1 hinge, 2 slider, 3 ball, 4 rope, 5 spring (distance). |
| `anchor_a` | vec3 = 0,0,0 | Local anchor offset on this entity. |
| `anchor_b` | vec3 = 0,0,0 | Local anchor offset on `target`. |
| `axis` | vec3 = 0,1,0 | Local axis on this entity (hinge axis, slider axis, or ball cone axis). |
| `limit_on` | u32 = 0 (0 to 1) | 1 enables limits (angle, slide distance, or ball cone/twist). |
| `min_val` | f32 = -1.57 | Min angle (rad), min slide (m), or ball twist limit (rad). |
| `max_val` | f32 = 1.57 | Max angle (rad), max slide (m), max rope length (m), or ball cone limit (rad). |
| `rest_len` | f32 = 1 (0 to 1000) | Rest length for spring/distance joints (m). |
| `spring_hz` | f32 = 0 (0 to 60) | Spring stiffness in Hz (0 disables spring softness). |
| `spring_damp` | f32 = 0.5 (0 to 10) | Spring damping ratio. |
| `motor_on` | u32 = 0 (0 to 1) | 1 enables the hinge or slider motor. |
| `motor_speed` | f32 = 0 (-100 to 100) | Target motor speed (rad/s for hinge, m/s for slider). |
| `motor_force` | f32 = 50 (0 to 100000) | Maximum motor torque (N*m) or force (N). |
| `break_force` | f32 = 0 (0 to 1000000) | Force threshold at which the joint breaks (0 is unbreakable). |
| `break_torque` | f32 = 0 (0 to 1000000) | Torque threshold at which the joint breaks (0 is unbreakable). |
| `ignore_pair` | u32 = 1 (0 to 1) | 1 suppresses collisions between the two joined bodies. |
| `broken` | u32 = 0 (0 to 1) | Written to 1 by the engine once the joint has broken. |

## keys

Which keys the player chose. An empty field takes the usual one, which is what the comment says. Several with spaces: `jump="space pad_south"`. Others are q, digit1, leftshift, up, mouse_left, mouse_middle, mouse_right, wheel_up, wheel_down, pad_east, pad_leftshoulder, pad_righttrigger.. In a menu, `button "Jump" bind=prefs.keys.jump prefix="Jump: " does="listen prefs.keys.jump"` takes the next key that is pressed.

| Field | Kind, usual value and range | |
|---|---|---|
| `rumble` | f32 = 1 (0 to 1) | How strongly a pad shakes with `look.shake` and `look.rumble`. |
| `forward` | text = "" | w up |
| `back` | text = "" | s down |
| `left` | text = "" | a left |
| `right` | text = "" | d right |
| `jump` | text = "" | space pad_south |
| `attack` | text = "" | mouse_left pad_righttrigger |
| `heavy` | text = "" | f pad_north |
| `block` | text = "" | mouse_right pad_lefttrigger pad_leftshoulder |
| `dash` | text = "" | q pad_east |
| `use` | text = "" | e pad_west |
| `crouch` | text = "" | c leftcontrol pad_rightstick |
| `sprint` | text = "" | leftshift pad_leftstick |
| `reload` | text = "" | r pad_rightshoulder |
| `aim` | text = "" | mouse_right pad_lefttrigger |
| `next` | text = "" | x pad_right |
| `last` | text = "" | z pad_left |
| `menu` | text = "" | tab pad_start |
| `a` | text = "" | digit1 pad_up |
| `b` | text = "" | digit2 pad_down |
| `c` | text = "" | digit3 |
| `d` | text = "" | digit4 |
| `e` | text = "" | digit5 |
| `f` | text = "" | digit6 |
| `g` | text = "" | digit7 |
| `h` | text = "" | digit8 |
| `i` | text = "" | digit9 |
| `mouse` | f32 = 1 (0.05 to 20) | How fast the mouse turns the view. |
| `stick` | f32 = 1 (0.05 to 5) | How fast the stick does. |
| `inverted` | u32 = 0 (0 to 1) | Up is down when looking. |

## label

Words, in the world or on the screen. In the world they turn to the camera.

| Field | Kind, usual value and range | |
|---|---|---|
| `text` | text = "" |  |
| `size` | f32 = 0.05 (0.001 to 100) | Metres in the world, or parts of the screen's height. |
| `color` | vec4 = 1,1,1,1 (0 to 10) |  |
| `screen` | u32 = 0 (0 to 1) | 0 is in the world, 1 on the screen, where the place goes from 0,0 at the top left to 1,1. |
| `align` | f32 = 0.5 (0 to 1) | 0 starts at the place, 0.5 is centred on it, 1 ends there. |
| `font` | text = "" | A .ttf or .otf file of the game. Empty is the engine's own. Letters that it lacks, such as Arabic ones, come from the game's other fonts, or else from the computer's. |

## ladder

Something to climb on, for every `walker` that goes at it. `add l place position=0,2,0 ladder half=0.25,2 model shape="ladder 0.5 4"` stands along Y with its front to +Z, and may lean, move or hang at something that moves. Going at it is up, going away from it down, a jump lets go. At its top people get off where there is ground, and from there they get on by walking out over it. In flat worlds it is a rectangle in which `walker.wish` goes up and down.

| Field | Kind, usual value and range | |
|---|---|---|
| `half` | vec2 = 0.5,2 (0.05 to 100) | Half of its width and height, in metres. |
| `climb_speed` | f32 = 4 (0.1 to 50) | Metres per second. In 3D nobody is faster than 1.6. |
| `rung` | f32 = 0.3 (0.1 to 1) | From one rung to the next, in metres. The first is so high above its lower end. |

## lasting

Everything else in this entity stays over restarts and loaded games: settings, best times, what is unlocked. It needs a name. Deleting .aero/lasting.save forgets it all.

| Field | Kind, usual value and range | |
|---|---|---|
| `on` | u32 = 1 (0 to 1) | 0 leaves out what it holds until it is 1 again. |

## lift

Motorized lift sliding along `axis` between `min_height` and `max_height`.

| Field | Kind, usual value and range | |
|---|---|---|
| `rail` | entity = none | Anchor/rail entity (must have a `Body`, usually static). |
| `axis` | vec3 = 0,1,0 | Slide axis in rail local space. |
| `min_height` | f32 = 0 | Minimum displacement along `axis` (m). |
| `max_height` | f32 = 4 | Maximum displacement along `axis` (m). |
| `speed` | f32 = 2 (0.05 to 50) | Travel speed in m/s. |
| `force` | f32 = 2000 (0 to 1000000) | Maximum actuator force (N). |
| `target` | f32 = 0 | Target displacement along `axis` (m). |
| `position` | f32 = 0 | Current displacement along `axis`, written by engine. |

## light

A lamp. The sun is the light of kind 2.

| Field | Kind, usual value and range | |
|---|---|---|
| `kind` | u32 = 0 (0 to 2) | 0 shines all around, 1 is a spot along -Z, 2 is a sun along -Z. |
| `color` | vec3 = 1,1,1 (0 to 1) |  |
| `power` | f32 = 100 (0 to 200000) | Candela. For a sun 100 is daylight, and 1 a bright moon. |
| `reach` | f32 = 10 (0.01 to 1000) | Metres to where it ends. |
| `angle` | f32 = 0.6 (0.01 to 1.55) | Half the angle of a spot, in radians. |
| `size` | f32 = 0.05 (0 to 10) | The size of the lamp in metres. Larger gives softer shadows. |
| `shadows` | u32 = 1 (0 to 1) |  |

## locomotion

Drives a character's clips or procedural humanoid gait from its real speed, direction and ground. Leave clip fields empty to match clips by name (idle, walk, run, strafe, turn, jump, fall, land).

| Field | Kind, usual value and range | |
|---|---|---|
| `idle` | text = "" | Optional override clip names. Empty auto-discovers from the model's clips. |
| `walk` | text = "" |  |
| `run` | text = "" |  |
| `strafe_left` | text = "" |  |
| `strafe_right` | text = "" |  |
| `back` | text = "" |  |
| `turn_left` | text = "" |  |
| `turn_right` | text = "" |  |
| `jump` | text = "" |  |
| `fall` | text = "" |  |
| `land` | text = "" |  |
| `crouch` | text = "" |  |
| `style` | text = "" | Which recordings a person moves like. Empty for the engine's own ones, `code` for movement without recordings, else a name: `old` reads `old.amov`, or all of `old_*.bvh`, in the game's `motions` folder. |
| `walk_speed` | f32 = 1.6 (0.05 to 20) | Reference metres/second for the walk clip, so feet don't slide. |
| `run_speed` | f32 = 4.5 (0.1 to 40) | Reference metres/second for the run clip. |
| `turn_rate` | f32 = 10 (0.1 to 40) | Turning stiffness in radians/second-ish when aligning gait lean. |
| `foot_ik` | u32 = 1 (0 to 1) | 1 plants feet on slopes and stairs using rays and lowers the hips to match. |
| `look_at` | entity = none | Optional entity for the head (and torso) to track. |
| `look_near` | u32 = 0 (0 to 1) | 1 gently turns head and eyes toward nearby moving things or people (off by default). |
| `crouching` | u32 = 0 (0 to 1) | 1 holds a crouching gait. |
| `jolt` | vec3 = 0,0,0 | Set it to a blow, in metres per second: the body gives way in that direction and comes back. The engine puts it back to 0. Blasts, things that hit it, walls and landings do that by themselves. |
| `phase` | f32 = 0 | Simulation-owned normalized gait cycle (0..1), saved with the world. |
| `air_time` | f32 = 0 | Simulation-owned seconds airborne and landing recovery timer. |
| `land_time` | f32 = 0 |  |
| `lod_far` | f32 = 35 (1 to 500) | Distance in metres past which poses update less often for speed. |

## look

The last look of the picture.

| Field | Kind, usual value and range | |
|---|---|---|
| `bloom` | f32 = 0.15 (0 to 2) |  |
| `contrast` | f32 = 1 (0 to 3) |  |
| `saturation` | f32 = 1 (0 to 3) |  |
| `warmth` | f32 = 0 (-1 to 1) | Warm above 0, cold below. |
| `vignette` | f32 = 0.15 (0 to 1) |  |
| `grain` | f32 = 0 (0 to 1) |  |
| `motion_blur` | f32 = 0.3 (0 to 1) | How long the shutter is open: 0 never smears, 0.5 is what films do, 1 smears all of the way. |
| `fade` | f32 = 1 (0 to 1) | 0 is black, 1 is the whole picture. |
| `shake` | f32 = 0 (0 to 1) | Shakes the camera: 0.3 is a step of a giant, 1 a bomb nearby. It dies away by itself. |
| `rumble` | f32 = 0 (0 to 1) | Shakes only the pad in the player's hands, such as for a shot or a landing. It dies away by itself too. |
| `bands` | f32 = 0 (0 to 16) | Light in so many steps, as in drawings: 3 is a cartoon, 0 is real light. |
| `line` | f32 = 0 (0 to 10) | Width of lines around things and along their edges, for a picture 1000 lines high. |
| `line_color` | vec3 = 0,0,0 (0 to 1) |  |
| `pixels` | f32 = 0 (0 to 4096) | Shows only so many rows of large pixels, as old games did. 0 shows all. |
| `colors` | f32 = 0 (0 to 256) | Steps of each colour, with a fine pattern between them, as old screens had: 32 is a game of 1998. 0 is all. |
| `sparkle` | f32 = 0 (0 to 4) | Stars on everything that glints. |
| `flare` | f32 = 0 (0 to 4) | Glow and coloured spots in the lens when the sun is in the picture. |
| `even` | f32 = 0 (0 to 1) | Shows a dark room and the bright garden through its door at once, as eyes do: 0 is a plain camera, 0.6 much of it. |
| `dust` | f32 = 1 (0 to 1) | How much dust and smoke breaking things and blasts raise. 0.2 keeps the view free when much breaks. |
| `rate` | f32 = 60 (0 to 1000) | Pictures per second to aim for. Slow GPUs draw fewer pixels to reach it. 0 always draws all of them. |
| `pace` | f32 = 1 (0.02 to 4) | Game time against real time, for slow motion and hits that stop. Scripts slow down with it, so they couldn't end a pace of 0: a menu that pauses the game stops its things instead. |

## loudness

How loud each kind of sound is, such as for a settings menu: `slider bind=prefs.loudness.music min=0 max=1`.

| Field | Kind, usual value and range | |
|---|---|---|
| `all` | f32 = 1 (0 to 2) |  |
| `music` | f32 = 1 (0 to 2) |  |
| `effects` | f32 = 1 (0 to 2) |  |
| `nature` | f32 = 1 (0 to 2) | Wind, rain, birds, water and fire. |
| `voices` | f32 = 1 (0 to 2) |  |
| `interface` | f32 = 1 (0 to 2) | Buttons. |

## mark

Something on the surfaces around it: soot, a crack, paint, a puddle or a picture. It lies on floors, walls and ground by itself, whichever way they face, but not on what moves. With a parent it is only on that one.

| Field | Kind, usual value and range | |
|---|---|---|
| `kind` | text = "" | soot, crack, splat, puddle, hole, scratch or dirt. |
| `image` | text = "" | A picture instead, with holes where it is transparent. |
| `size` | f32 = 1 (0.01 to 1000) | Metres across. |
| `color` | vec3 = 1,1,1 (0 to 1) | Of splats, dirt and pictures. |
| `strength` | f32 = 1 (0 to 1) |  |
| `glow` | f32 = 0 (0 to 1000) | Light that comes from it. Soot has embers then. |
| `deep` | f32 = 0 (0 to 1000) | How far it reaches into things, in metres. 0 is a quarter of its size. Keep it below the thickness of a wall. |
| `seconds` | f32 = 0 (0 to 100000) | After so many it is gone. 0 stays. |
| `age` | f32 = 0 | How old it is. The engine counts. |

## material

A look for this entity's model and for models that name it.

| Field | Kind, usual value and range | |
|---|---|---|
| `color` | vec3 = 0.8,0.8,0.8 (0 to 1) |  |
| `roughness` | f32 = 0.6 (0 to 1) | 0 is a mirror, 1 is chalk. |
| `metal` | f32 = 0 (0 to 1) |  |
| `clear` | f32 = 0 (0 to 1) | How much light it lets through, as glass does. Its colour tints what is seen through it, and roughness frosts it. |
| `image` | text = "" | An image asset, or a recipe for one: `oak planks=6 wear=0.3`, `old brick \| moss 0.4`, `mix granite moss by height \| wet 0.3`. It comes with bumps and roughness. Empty for none. |
| `look` | text = "" | Procedural `aero-paint` look name or recipe (e.g. `oak planks=4 wear=0.3`). Empty for none. |
| `repeat` | vec2 = 1,1 (0.001 to 1000) | How often a look repeats per metre, and an image on each side of a box or plane. |
| `coat` | f32 = 0 (0 to 1) | A clear smooth layer on top: varnish, car paint, wet things. It mirrors, whatever is below. |
| `fuzz` | f32 = 0 (0 to 1) | Soft fibres that shine at the edges: velvet, cloth, moss. |
| `waxy` | f32 = 0 (0 to 1) | Light goes into it and comes out elsewhere: leaves, skin, wax, marble, snow. Thin parts glow against the light. |

## member

Kept by the engine: which group brought this in, and what it is called in the file.

| Field | Kind, usual value and range | |
|---|---|---|
| `group` | entity = none |  |
| `me` | entity = none |  |
| `name` | text = "" |  |

## mind

Short-text behaviour tree compiled and hot-reloaded while the game runs.

| Field | Kind, usual value and range | |
|---|---|---|
| `tree` | text = "" | Text DSL stored in `World::texts`. |
| `active` | u32 = 1 (0 to 1) |  |
| `status` | u32 = 0 (0 to 2) | 0 success, 1 failure, 2 running (engine-owned). |
| `action` | text = "" | Name of the active leaf action (engine-owned). |
| `version` | u32 = 0 | Bump to force recompile even if the `Text` id stayed identical. |

## model

Something to see.

| Field | Kind, usual value and range | |
|---|---|---|
| `shape` | text = "" | An asset such as robot.glb, a built-in shape (box, sphere, capsule, cylinder, cone, plane, wedge), something ready-made such as chair, or words: "box 1 2 1 mat oak \| minus sphere 0.6". `help shape`. |
| `material` | text = "" | A look such as brick, concrete or "oak planks=4" (`looks` lists them), or the name of an entity with a material. Empty uses this entity's own, or else the model's. |
| `tint` | vec4 = 1,1,1,1 (0 to 4) | Multiplies the material's colour. The last number is opacity. |
| `glow` | f32 = 0 (0 to 1000) | Light that it gives off, times its colour. |
| `profile` | u32 = 0 (0 to 10) | Surface detail independent of tint and emission. 0 ordinary, 1 grass blades (UV.x root 0 to tip 1), 2 meadow, 3 stone, 4 wood, 5 ceramic, 6 water-filled acrylic, 7 thin glass (set material.clear), 8 flowers and leaves that bend in the wind like grass, 9 falling water (UV.x metres to the side, UV.y metres below the edge; tint opacity is how much), 10 a sheet of the moving light that water throws at walls (UV in metres; give it glow and some tint opacity). For 1 and 8, UV.x is 0 where a blade is held and 1 at its free end, and UV.y its length in whole centimetres. |
| `visible` | u32 = 1 (0 to 1) |  |

## momentum

Gives a `walker` weight: it speeds up downhill, tires uphill, flies off ramps, keeps its speed in jumps, and wind, currents, blasts and slippery ground (`body friction=0.05`) move it. Every number can be turned down to 0 or up.

| Field | Kind, usual value and range | |
|---|---|---|
| `grip` | f32 = 1 (0 to 10) | How well shoes hold: less starts and stops later. |
| `air` | f32 = 0.35 (0 to 2) | How much it steers in the air. |
| `slope` | f32 = 1 (0 to 5) | How much hills speed it up and slow it down. |
| `wind` | f32 = 1 (0 to 10) | How much `sky.wind` pushes it, less behind walls. A storm of 30 moves whoever stands. |
| `water` | f32 = 1 (0 to 5) | How much a current takes it along. |
| `most` | f32 = 30 (0.5 to 200) | The fastest it gets, in metres per second. |
| `slide` | u32 = 0 (0 to 1) | 1 slides on its shoes: hardly any friction, and it only leans into curves. A `mover` sets it while crouch is held. |

## mover

Lets `controls` drive this `car`, or walk this `walker`, without a script: a whole player is `place walker controls mover`, and a camera with `place parent=NAME position=0,0.7,0`.

| Field | Kind, usual value and range | |
|---|---|---|
| `view` | u32 = 0 (0 to 3) | 0 through its eyes, 1 from behind, 2 from the side, 3 from above. For 0 and 1 a camera whose parent this is looks where it looks. |
| `speed` | f32 = 4 (0 to 200) | Metres per second. |
| `sprint` | f32 = 1.7 (0 to 20) | Times the speed while sprint is held. |
| `jump` | f32 = 5 (0 to 100) | The speed at which it leaves the ground. 0 never jumps. |
| `back` | f32 = 4 (0.3 to 100) | How far behind it the camera is, in metres. Walls bring it nearer. Behind a car it starts at the rear wheels. |
| `turn` | f32 = 0 | Where it looks, in radians. |
| `tilt` | f32 = 0 (-1.5 to 1.5) |  |
| `feel` | f32 = 1 (0 to 3) | How much its camera gives way: it follows a bit later, glides over stairs, dips after a fall and leans in curves. 0 is fixed to the body. |
| `kept` | vec3 = 0,0,0 | Kept by the engine. |
| `seen` | vec3 = 0,0,0 |  |
| `dip` | vec3 = 0,0,0 |  |
| `dipping` | f32 = 0 |  |

## moving

Moves by itself, without a script: it turns, swings, bobs, and goes along a path. A fan is `moving spin=0,200,0`, a swing at its branch `moving rock=0,0,9 every=2.6`, a float `moving rock=3,0,4 bob=0.1,0.03,0`, a bird `moving path=way speed=6 bank=1`. With `body kind=1` it pushes and carries others.

| Field | Kind, usual value and range | |
|---|---|---|
| `spin` | vec3 = 0,0,0 | Degrees a second about its own X, Y and Z. |
| `rock` | vec3 = 0,0,0 (-180 to 180) | Degrees to each side about its own X, Y and Z, softly there and back. |
| `bob` | vec3 = 0,0,0 | Metres to each side along X, Y and Z. |
| `every` | f32 = 3 (0.02 to 10000) | Seconds for once there and back. |
| `path` | text = "" | Where it goes, in a smooth curve: `way` for the places of way-1, way-2 and so on, or the places themselves: "0,1,0 4,2,0 8,1,-3". |
| `speed` | f32 = 1 (0 to 1000) | Metres a second along the path. |
| `rounds` | u32 = 1 (0 to 2) | 0 ends where the path does, 1 goes around, 2 there and back. |
| `face` | u32 = 1 (0 to 1) | 1 looks (-Z) where it goes. |
| `bank` | f32 = 0 (0 to 5) | How much it leans into curves, as birds and planes do. |
| `wait` | f32 = 0 (0 to 10000) | Seconds before it sets off along the path. |
| `soft` | f32 = 0 (0 to 100) | Seconds until it has its speed, and before the end of a path in which it loses it. |
| `on` | u32 = 1 (0 to 1) |  |
| `time` | f32 = 0 | Seconds since it began. Another number at the start puts it out of step with its neighbours. |
| `gone` | f32 = 0 | Metres it has gone along the path. |

## music

The music of the game. Another song fades in while the last one fades out. With `bpm` it waits for the next bar, so that a fight never begins off the beat, and each beat sends the event `beat` from this entity.

| Field | Kind, usual value and range | |
|---|---|---|
| `song` | text = "" | A sound asset, such as calm.ogg. Empty is silence. |
| `layer` | text = "" | A second one that is as long and runs along, such as only drums. |
| `tension` | f32 = 0 (0 to 1) | How loud the second one is: 0 while all is quiet, 1 in a fight. |
| `volume` | f32 = 0.6 (0 to 4) |  |
| `fade` | f32 = 2 (0 to 60) | Seconds from one song to the next. |
| `bpm` | f32 = 0 (0 to 400) | Beats in a minute. 0 changes songs at once. |
| `beats` | u32 = 4 (1 to 32) | Beats in a bar. |
| `beat` | u32 = 0 | The engine says which beat of the song it is, from 1 on, and 0 in silence. |
| `muffle` | f32 = 0 (0 to 1) | As if through a wall: 0 is open, 1 leaves only the bass. The engine glides there within 0.2 seconds. |

## nav_door

Off-mesh door link joining two walkable areas; toggle `open` while the game runs.

| Field | Kind, usual value and range | |
|---|---|---|
| `end_offset` | vec3 = 0,0,2 |  |
| `open` | u32 = 1 (0 to 1) |  |
| `cost` | f32 = 1 (0.01 to 100) |  |
| `bidirectional` | u32 = 1 (0 to 1) |  |

## nav_jump

Off-mesh jump link connecting ledges or gaps.

| Field | Kind, usual value and range | |
|---|---|---|
| `end_offset` | vec3 = 0,0,3 |  |
| `enabled` | u32 = 1 (0 to 1) |  |
| `cost` | f32 = 1.5 (0.01 to 100) |  |
| `bidirectional` | u32 = 0 (0 to 1) |  |

## noise

Sound emission heard by nearby `Ears`.

| Field | Kind, usual value and range | |
|---|---|---|
| `radius` | f32 = 20 (0 to 500) |  |
| `loudness` | f32 = 1 (0 to 100) |  |
| `tag` | u32 = 0 |  |
| `trigger` | u32 = 0 | Bump to emit a single sound pulse. |

## one_way

Static one-way platform segment solid only when landed on from above.

| Field | Kind, usual value and range | |
|---|---|---|
| `half_width` | f32 = 2 (0.05 to 1000) | Half width along local X (m). |

## panel

A screen of the game's .ui file on something in the world, such as a computer, a sign or the buttons of a lift: `add board place position=0,1.5,-3 panel screen=lift`. It faces +Z like a sprite, may lean and move, and shows values as every screen does. Who looks at a button and presses `use` presses it. There `does=go NAME` shows another screen on the panel itself.

| Field | Kind, usual value and range | |
|---|---|---|
| `screen` | text = "" |  |
| `size` | vec2 = 1.6,1 (0.01 to 100) | Metres. |
| `pixels` | vec2 = 640,400 (16 to 2048) | How large the screen is for the .ui file: with fewer, all on it is larger. Keep the shape of `size`. |
| `reach` | f32 = 2.5 (0 to 1000) | How far away a player may stand to press something, in metres. 0 is only to look at. |
| `layer` | i32 = 0 | Higher is in front of other panels and sprites, whatever the depth. |
| `lit` | u32 = 0 (0 to 1) | 1 is as bright as the lamps and the sky make it, like paper. 0 shines by itself, like a monitor. |

## place

Where it is, in its parent's space if it has a parent.

| Field | Kind, usual value and range | |
|---|---|---|
| `position` | vec3 = 0,0,0 | Metres. |
| `rotation` | quat = 0,0,0 |  |
| `scale` | vec3 = 1,1,1 (-10000 to 10000) |  |
| `parent` | entity = none |  |
| `joint` | text = "" | Optional joint or socket name on the parent (e.g. hand_r, hand_l, head). Empty uses the parent origin. |

## ragdoll

Articulated humanoid ragdoll spawned from an animated pose and velocity.

| Field | Kind, usual value and range | |
|---|---|---|
| `active` | u32 = 0 (0 to 1) | Set to 1 to activate physics ragdoll from current pose and speed. |
| `scale` | f32 = 1 (0.1 to 10) |  |
| `velocity` | vec3 = 0,0,0 |  |
| `spin` | vec3 = 0,0,0 |  |
| `spawned` | u32 = 0 (0 to 1) | Written to 1 once physics bones are active. |
| `asleep` | u32 = 0 (0 to 1) | Written to 1 when every bone is asleep. |
| `rises` | f32 = 0 (0 to 1000) | Gets up by itself after it has lain still for so many seconds. 0 waits until `active` is set to 0. |
| `lying` | f32 = 0 |  |

## reach

The hands of a person with `locomotion` hold things or lie on them: a door handle, a wheel, the front of a gun that hangs at the other hand. They let go of what is out of reach. Whoever pushes against a wall puts the hands on it without this.

| Field | Kind, usual value and range | |
|---|---|---|
| `left` | entity = none | What each hand is on. Nobody lets go. |
| `right` | entity = none |  |
| `left_at` | vec3 = 0,0,0 | Where on it, seen from it and in its own size. |
| `right_at` | vec3 = 0,0,0 |  |
| `palm` | vec3 = 0,0,0 | Where the palms look, seen from it. 0,0,0 leaves the hands turned as they were. |
| `closed` | f32 = 0.6 (0 to 1) | How far the fingers are closed. |

## room

Acoustic room box driving blended FDN reverb on `BUS_SFX` as the listener enters/exits.

| Field | Kind, usual value and range | |
|---|---|---|
| `half` | vec3 = 5,5,5 (0.2 to 500) |  |
| `reverb_size` | f32 = 1 (0.25 to 4) |  |
| `wetness` | f32 = 0.25 (0 to 0.9) |  |
| `decay` | f32 = 1.2 (0.1 to 10) |  |

## rope

XPBD rope chain reacting to gravity, wind, and world collisions.

| Field | Kind, usual value and range | |
|---|---|---|
| `end_offset` | vec3 = 0,-3,0 | End offset relative to `Place.position` on creation. |
| `segments` | u32 = 8 (1 to 128) |  |
| `node_mass` | f32 = 0.1 (0.001 to 100) |  |
| `tear_ratio` | f32 = 0 (0 to 20) | Stretch ratio that tears a link (0 is untearable). |
| `pin_start` | u32 = 1 (0 to 1) |  |
| `pin_end` | u32 = 0 (0 to 1) |  |
| `start_body` | entity = none |  |
| `end_body` | entity = none |  |
| `torn` | u32 = 0 | Torn constraint count, written by engine. |

## save

A saved game that scripts and menus can write and read: `add slot-1 save`. A menu binds slot-1.save.title, .when and .played, and a button with does=slot-1.save.write or does=slot-1.save.read does the work without a script.

| Field | Kind, usual value and range | |
|---|---|---|
| `slot` | text = "" | The file's name. Empty is this entity's own name. |
| `title` | text = "" | What a menu calls it, such as Chapter 2. It is saved too, and comes back from the file. |
| `write` | u32 = 0 | Add 1 to save the whole game here. |
| `read` | u32 = 0 | Add 1 to go on from what was saved here. |
| `every` | f32 = 0 (0 to 86400) | Saves by itself after so many seconds, again and again. 0 is never. |
| `is_there` | u32 = 0 (0 to 1) | Kept by the engine: 1 when there is something to read. |
| `played` | f32 = 0 | Kept by the engine: seconds that the saved game had been played. |
| `when` | text = "" | Kept by the engine: the day and time of saving. |

## screen

Which screen of the game's .ui file is shown. The engine writes the new one here when a button leads to another.

| Field | Kind, usual value and range | |
|---|---|---|
| `show` | text = "" | Such as menu or game-over. none hides the interface. |
| `chosen` | text = "" | The engine writes the button here that keys and pads are on: its `id`, or else its `does`. |

## seat

Something to sit on: a chair, a `car`, a horse, or an entity whose parent is one of these, so that a car can have several. Who plays gets on with `use` when it is near and off with `use` again, and steers what has a `car` or a `walker`. Anybody else sits with `add anna sits on=car`.

| Field | Kind, usual value and range | |
|---|---|---|
| `at` | vec3 = 0,0,0 | Where one sits, seen from it: metres to the right, up and back. 0,0,0 lets the engine find it, and it writes it here. |
| `pose` | text = "" | What the body does there, such as `sit` or `ride`. Empty chooses by what it is. |
| `drives` | u32 = 1 (0 to 1) | 0 is for passengers. |
| `near` | f32 = 2.2 (0 to 20) | From how far away `use` works, in metres. |
| `speed` | f32 = 6 (0 to 100) | How fast an animal goes for its rider, in metres per second. With sprint it goes faster, as `mover.sprint` says. |
| `wheel` | vec3 = 0,0,0 | The middle of a steering wheel, seen from the seat's entity: both hands hold it and turn with it. |

## sense_tag

Opt-in visibility tag matched against `Eyes.mask`.

| Field | Kind, usual value and range | |
|---|---|---|
| `bits` | u32 = 1 |  |

## sits

Sits on a `seat`. `set anna.sits.on=none` or `remove anna sits` lets her get up.

| Field | Kind, usual value and range | |
|---|---|---|
| `on` | entity = none |  |
| `state` | u32 = 0 (0 to 3) | 0 comes, 1 gets on, 2 sits, 3 gets off. Written by the engine, like all that follows. |
| `time` | f32 = 0 | Seconds since it began to get on or off, and how many that takes. |
| `long` | f32 = 0 |  |
| `from` | vec3 = 0,0,0 |  |
| `turned` | quat = 0,0,0 |  |
| `to` | vec3 = 0,0,0 |  |

## sky

Air, light from the sky, and gravity. Put one on an entity called `sky`.

| Field | Kind, usual value and range | |
|---|---|---|
| `hour` | f32 = 15 (0 to 24) | Hours, from 0 to 24. It turns the sun, and at night the moon and the stars shine, unless a light of kind 2 exists. |
| `clouds` | f32 = 0.3 (0 to 1) | 0 is clear, 1 is covered. |
| `shade` | f32 = 0.3 (0 to 1) | How dark the shadows of clouds are that move over the land. 0 is none. |
| `towers` | f32 = 0 (0 to 1) | 0 is a layer of flat ones, 1 is single ones that grow to towers with much blue between them. |
| `high` | f32 = 0 (0 to 1) | Thin white clouds of ice, far above the others. 0 is none, 0.5 a fine summer day, 1 nearly all of the sky. |
| `high_torn` | f32 = 0.3 (0 to 1) | 0 draws them out to long threads, 1 leaves small torn patches. |
| `high_way` | f32 = 0 (-360 to 360) | Degrees that the threads are turned. 0 lets them run from north to south. |
| `seed` | u32 = 0 | Every number puts the clouds elsewhere. |
| `tint` | vec3 = 1,1,1 (0 to 4) | Colours the air, not the clouds and hardly the light in the shade: 0.3,0.6,1.5 is the deep blue of postcards. |
| `fog` | f32 = 0 (0 to 100000) | Metres until fog hides half of the light. 0 is none. |
| `fog_color` | vec3 = 0.6,0.7,0.8 (0 to 1) |  |
| `fog_height` | f32 = 80 (0 to 100000) | Metres above 0 at which it is half as thick. 0 is the same at every height. |
| `light` | f32 = 1 (0 to 10) | Multiplies the light of the sky. |
| `wind` | vec3 = 2,0,0.5 (-100 to 100) |  |
| `rain` | f32 = 0 (0 to 1) | How much of it falls. It brings its own clouds, the ground gets wet or white and later dry again, and what is under a roof stays as it is. No `effect` is needed. |
| `snow` | f32 = 0 (0 to 1) |  |
| `wet` | f32 = 0 (0 to 1) | How wet the ground always is, with puddles above 0.5, and how much snow always lies. |
| `white` | f32 = 0 (0 to 1) |  |
| `gravity` | f32 = 9.81 (-100 to 100) |  |
| `turn` | f32 = 0 (-6.2832 to 6.2832) | Turns the way of the sun and the moon, in radians: where shadows fall at a given hour. 0 has noon at +Z. |

## smoke

A box of air in which smoke, dust and mist flow for real: walkers and bodies part it and drag it along, walls hold it, blasts and wind drive it. An `effect` of kind smoke, dust or fire in the box feeds it. Blasts bring their own if there is none. Smaller boxes show finer swirls.

| Field | Kind, usual value and range | |
|---|---|---|
| `half` | vec3 = 4,2,4 (0.1 to 500) | Half sizes in metres. The place is in the middle. |
| `color` | vec3 = 0.75,0.75,0.75 (0 to 1) | Of the smoke and mist. |
| `mist` | f32 = 0 (0 to 50) | Mist that lies here from the start: 0.1 is haze, 3 hides a hand. |
| `height` | f32 = 0 (0 to 1000) | Metres above the bottom of the box up to which the mist reaches. 0 fills the box. |
| `back` | f32 = 8 (0.1 to 1000) | Seconds in which mist comes back to where something has pushed it away. |
| `flow` | f32 = 0 (0 to 100) | Smoke that comes out of `from`, as thick as this. |
| `from` | vec3 = 0,0,0 | Where it comes out, from the middle of the box. |
| `width` | f32 = 0.3 (0.01 to 50) | The radius of what it comes out of. |
| `speed` | vec3 = 0,0.5,0 | How fast it comes out. |
| `heat` | f32 = 0.1 (0 to 2) | How hot it is, so that it rises. Above 0.4 it burns. |
| `lasts` | f32 = 12 (0.1 to 1000) | Seconds until smoke is thin. |
| `dusty` | f32 = 0 (0 to 10) | Dust that fast air and feet pick up from floors. |
| `detail` | f32 = 1 (0.1 to 4) | 0.1 to 4 times as many cells as usual. |

## sound

Makes a sound from its place.

| Field | Kind, usual value and range | |
|---|---|---|
| `source` | text = "" | A sound asset or a built-in one such as step, impact, wind, rain, fire, engine, magic. |
| `volume` | f32 = 1 (0 to 4) |  |
| `pitch` | f32 = 1 (0.1 to 8) |  |
| `looping` | u32 = 0 (0 to 1) |  |
| `reach` | f32 = 30 (0 to 10000) | Metres to where it can't be heard. 0 is everywhere, as for music. |
| `play` | u32 = 1 | Goes up to play it again. |

## sound_meta

Optional per-entity routing metadata layered onto `aero_script::components::Sound`.

| Field | Kind, usual value and range | |
|---|---|---|
| `bus` | u32 = 2 (0 to 5) |  |
| `hrtf` | u32 = 0 (0 to 1) |  |
| `priority` | u32 = 128 (0 to 255) |  |

## spring_bone

Chains of joints that hang loosely: hair, tails, shirts, cables, antennas. Gravity and wind of the world move them, and so does it when the figure speeds up, brakes or turns.

| Field | Kind, usual value and range | |
|---|---|---|
| `joint` | text = "" | Where a chain begins; it goes on with the first child of each joint. Several: `jacket_1*3 cable_1*4 hair_1`, each with how many joints it has if that isn't `count`. |
| `count` | u32 = 3 (1 to 16) | Joints in the chain, starting at `joint`. |
| `stiffness` | f32 = 18 (0.1 to 200) |  |
| `damping` | f32 = 0.18 (0 to 1) |  |
| `gravity` | f32 = 9.81 (-50 to 50) |  |
| `wind` | f32 = 1 (0 to 10) | How much moves them: `sky.wind`, and the air that the figure goes through. |
| `feels` | f32 = 1 (0 to 4) | How much they feel the figure's own movement. 0 leaves only gravity and `sky.wind`. |
| `radius` | f32 = 0 (0 to 2) | Approximate body keep-out radius in metres (0 disables). |

## sprite

A flat picture, for 2D games and signs.

| Field | Kind, usual value and range | |
|---|---|---|
| `image` | text = "" | An image asset. Empty is plain, coloured by the tint, for bars and panels. |
| `size` | vec2 = 1,1 (0 to 10000) | Metres. |
| `tint` | vec4 = 1,1,1,1 (0 to 10) |  |
| `sheet` | vec2 = 1,1 (1 to 256) | Columns and rows of a sheet. |
| `frame` | u32 = 0 |  |
| `layer` | i32 = 0 | Higher is in front, whatever the depth. |
| `facing` | u32 = 0 (0 to 1) | 1 always turns to the camera. |
| `lit` | u32 = 0 (0 to 1) | 1 is as bright as the lamps, the sun and the sky make it. 0 shows its own colours. |
| `screen` | u32 = 0 (0 to 1) | 1 is on the screen, where the place goes from 0,0 at the top left to 1,1, and sizes are parts of its height. |

## states

Which clip somebody plays and what leads to another one, without a script. `rules` has one line for each state and each way between them, or `;` in between: "idle; run clip=run speed=1.2; jump clip=jump once; idle>run walker.velocity>1 fade=0.3; run>idle walker.velocity<1; *>jump walker.grounded=0; jump>idle done walker.grounded=1; *>hurt !hit; hurt clip=hit_front once; hurt>idle done". A state has `clip=` for `animator` (none leaves the body to `blend` or `locomotion`), `once`, `speed=`, `COMPONENT.FIELD=VALUE` to set and `!EVENT` to send when it begins. The first one is the beginning. A way is taken when all behind it is true: COMPONENT.FIELD with > < >= <= = or != (of a vector its length, or .x .y .z), `done` when the clip has ended, `after=SECONDS`, or an `!EVENT` to it or from it. `*` is any other state, and `fade=` the seconds from clip to clip. Ways that come first go first.

| Field | Kind, usual value and range | |
|---|---|---|
| `rules` | text = "" |  |
| `state` | text = "" | The engine says which one it is in, and since when. Scripts may write another one. |
| `time` | f32 = 0 |  |

## tempo

How fast time goes in this game, for slow motion. The smallest one counts if there are several.

| Field | Kind, usual value and range | |
|---|---|---|
| `speed` | f32 = 1 (0.02 to 4) | 1 is normal, 0.2 very slow. A screen with pause=1 stops time. |

## terrain

Ground without end: hills, mountains and so on. One in a world. `ground` commands add `earth` entities, and an entity called `ground grass`, or dirt, rock, sand, snow, mud, road or river, with a material gives that look.

| Field | Kind, usual value and range | |
|---|---|---|
| `size` | u32 = 113 (15 to 449) | Heights along one side of a square: 15, 29, 57, 113, 225 or 449. Others are rounded up. |
| `height` | f32 = 32 (1 to 500) | Metres between the lowest and the highest places, about. |
| `seed` | u32 = 1 |  |
| `kind` | u32 = 0 (0 to 5) | 0 hills, 1 mountains, 2 islands, 3 canyon, 4 dunes, 5 flat. |
| `cell_size` | f32 = 1 (0.25 to 16) | Metres between two heights. |
| `view_dist` | f32 = 1500 (32 to 8192) | Metres that can be seen. |
| `style` | text = "" | Foliage style: empty or `detailed` for leafy trees, `simple` for classic low-poly trees. |

## tile_map2d

A level made of squares. The place is its lower left corner. Solid tiles hold bodies and walkers of a flat world, without edges between them that something could trip over.

| Field | Kind, usual value and range | |
|---|---|---|
| `rows` | text = "" | The rows from the top to the bottom, with \| between them: "......\|..==..\|######". A dot is empty. At most 256 rows of 256. |
| `letters` | text = "" | Which letter is which picture of the sheet: with "#=", # is the first and = the second. |
| `open` | text = "" | Letters that are only seen, such as grass and clouds. All others are solid. |
| `image` | text = "" | An image asset with all tiles. Empty draws plain squares. |
| `sheet` | vec2 = 1,1 (1 to 256) | Columns and rows of the image. |
| `tint` | vec4 = 1,1,1,1 (0 to 10) |  |
| `layer` | i32 = 0 | Higher is in front, as with sprites. |
| `tile_size` | f32 = 1 (0.05 to 100) | Metres on each side of a tile. |
| `version` | u32 = 0 | Another number builds the tiles again. Only for engine code that calls `set_tile_map` instead of giving rows. |

## timeline

Plays a `.scene` text file: keyframes, easing, camera cuts/rails, clips, sounds, captions and skip. Live commands: `scene play|stop|at 3.5|skip NAME` and `scene film NAME FILE`.

| Field | Kind, usual value and range | |
|---|---|---|
| `file` | text = "" | Scene name or path (e.g. `intro` reads `intro.scene`). Reloads automatically when saved. |
| `playing` | u32 = 1 (0 to 1) |  |
| `time` | f32 = 0 | Seconds into the scene. |
| `speed` | f32 = 1 (-10 to 10) |  |
| `looping` | u32 = 0 (0 to 1) |  |
| `lock_controls` | u32 = 1 (0 to 1) | 1 takes controls away while playing and restores them when finished or stopped. |
| `skip` | u32 = 0 (0 to 1) | Set to 1 to jump to the end, apply final states, and give controls back. |
| `ended` | u32 = 0 (0 to 1) | The engine sets 1 when a non-looping scene finishes. |

## trail

A band that stays for a moment where this went: behind blades, shots, tyres and magic.

| Field | Kind, usual value and range | |
|---|---|---|
| `seconds` | f32 = 0.4 (0.02 to 60) | Until its end is gone. |
| `width` | f32 = 0.15 (0.001 to 100) |  |
| `tail` | f32 = 0 (0 to 1) | Of its end, as a part of its width. |
| `color` | vec4 = 1,1,1,0.8 (0 to 100) | Colours above 1 shine. |
| `across` | vec3 = 0,0,0 | Its width as a way on the thing itself, such as 0,1.2,0 for a blade that is 1.2 m long. With 0,0,0 it faces the camera. |

## tween

Changes values at certain times, all in one line: moving platforms, fades, a day that passes. It sends `done` at its end, and starts again when `time` is set to 0. For whole scenes with cameras and words there is `timeline`.

| Field | Kind, usual value and range | |
|---|---|---|
| `keys` | text = "" | Keys with ; between them, each with its second and what is true then: "0 door.place.position=0,0,0; 1.5 door.place.position=0,2,0 out; 2 !opened". Without the name of an entity, as in place.position=0,1,0, it is this one. Call a value the same in all of its keys. !WORD sends an event. One more word says how the values get there: smooth (if none is said), linear, in, out, back, bounce or jump. |
| `time` | f32 = 0 (0 to 100000) | Where it is, in seconds. |
| `speed` | f32 = 1 (-100 to 100) | 0 pauses it, and below 0 it goes backwards. |
| `repeat` | u32 = 0 (0 to 2) | 0 stops at the end, 1 begins again, 2 goes back and forth. |

## walker

Walks: slides along walls, climbs steps, stays on slopes, and sets off `sensor` bodies. Needs a place, and no body.

| Field | Kind, usual value and range | |
|---|---|---|
| `radius` | f32 = 0.35 (0.05 to 10) |  |
| `height` | f32 = 1.8 (0.1 to 50) |  |
| `step` | f32 = 0.35 (0 to 5) | The highest step it climbs, in metres. |
| `slope` | f32 = 0.87 (0 to 1.5) | The steepest slope it stands on, in radians. |
| `wish` | vec3 = 0,0,0 | Where a script wants it to go, in metres per second. Y counts only if `flying`, or where it swims: then it dives. |
| `velocity` | vec3 = 0,0,0 | What it really does. |
| `jump` | f32 = 0 (0 to 100) | Set it to leave the ground at this speed. The engine puts it back to 0. |
| `flying` | u32 = 0 (0 to 2) | 1 flies. 2 is for whoever moves it by its place: it neither walks nor falls then. |
| `grounded` | u32 = 0 (0 to 1) | The engine says 1 while it stands on something. |
| `depth` | f32 = 0 | The engine says how many metres of water are above its soles. It swims from 1.2 on if it can't stand. |

## walker_2d

Optional 2D platformer tuning and state companion for a `Walker` entity.

| Field | Kind, usual value and range | |
|---|---|---|
| `coyote_time` | f32 = 0.12 (0 to 1) | Grace seconds after leaving a ledge where jump still works. |
| `jump_buffer` | f32 = 0.12 (0 to 1) | Grace seconds before landing where a queued jump fires on touchdown. |
| `drop_through` | u32 = 0 (0 to 1) | Set to 1 to drop through one-way platforms briefly (reset to 0 by engine). |
| `on_ladder` | u32 = 0 (0 to 1) | Written to 1 while overlapping a `Ladder`. |
| `coyote_ready` | u32 = 0 (0 to 1) | Written to 1 while grounded or inside coyote time. |
| `buffered_jump` | u32 = 0 (0 to 1) | Written to 1 while a jump press is buffered. |

## water

Water in a box: it has a surface with waves, flows over what stands in it and through holes, and carries what is lighter. Bodies, walkers and blasts move it. It is under the surface that it is in `Walker`s' way.

| Field | Kind, usual value and range | |
|---|---|---|
| `half` | vec3 = 10,2,10 (0.01 to 10000) | Half sizes in metres. The place is in the middle. The sides hold it, and so do walls. |
| `full` | f32 = 0 (0 to 10000) | Metres of water above the bottom of the box. 0 fills it to the top. |
| `from` | vec3 = 0,0,0 | Where it starts to fill, from the middle of the box: only what is connected to there gets wet. |
| `pours` | f32 = 0 (-1000 to 1000) | Cubic metres that come out at `from` in a second, or go away there. |
| `open` | u32 = 0 (0 to 1) | 1 lets waves go on over the sides, as in the sea. |
| `density` | f32 = 1000 (1 to 20000) | kg/m^3. |
| `linear_drag` | f32 = 2.5 (0 to 50) |  |
| `angular_drag` | f32 = 1.5 (0 to 50) |  |
| `flow` | vec3 = 0,0,0 | How fast all of it goes by, as in a river. |
| `wave_amp` | f32 = 0 (0 to 10) | Metres from the middle to the crest of waves that come from far away. |
| `wave_freq` | f32 = 1 (0.05 to 10) | Radians per second of the longest of them. Slower ones are longer. |
| `surf` | vec3 = 0,0,0 | Waves that roll that way one after the other, get steep, break and run up a beach. Its length is their height, about 0.3. They come in over the sides, so it needs `open=1`, a slope on the far side and 10 s to get there. |
| `surf_gap` | f32 = 5 (0.5 to 60) | Seconds from one of these to the next. |
| `color` | vec3 = 0.02,0.1,0.12 (0 to 1) |  |
| `clear` | f32 = 4 (0.01 to 1000) | Metres that one can see through it. |
| `net` | f32 = 1 (0 to 10) | How bright the net of sunlight is on the ground below. 1 is as in nature, 2 to 4 the wide, sharp net of postcards. |
| `glints` | f32 = 0 (0 to 10) | Glints of the sun that flash up all over it, more towards the sun. 1 is a sea at noon. |
| `mirror` | f32 = 1 (0 to 1) | How much it mirrors. Below 1 one sees more of the ground than in nature, as on postcards. |
| `detail` | f32 = 1 (0.1 to 8) | 0.1 to 8 times as many cells as usual, for finer waves. |

## wheel

One wheel of the `car` that is its parent: it turns, steers and springs as that does. Its model has its axis along X.

| Field | Kind, usual value and range | |
|---|---|---|
| `number` | u32 = 0 (0 to 3) | 0 front left, 1 front right, 2 rear left, 3 rear right. Of a motorbike 0 is the front one and 1 the rear one. |
