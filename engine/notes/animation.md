# Skeletal animation recovery

25 December 2026, AMD Ryzen 5 8645HS, Linux, rustc release build. Run
`cargo run --offline --release -p aero-anim --example bench` from engine/.
The benchmark warms up five batches and averages 100 batches with the same job list.
Each batch samples three clips for 1,000 characters with 60 joints each.

| Work | Measurement |
|---|---:|
| Cached sampling and blending, one thread | 0.634 ms |
| Cached sampling and blending, six threads | 0.115 ms |
| Skin matrices for 1,000 characters, one thread, one pass | 1.602 ms |
| Motion search, 10,000 frames, 12 dimensions, same query repeated | 28.972 µs/query |

These are local CPU timings. They exclude rendering and simulation. The dense cache
uses 61 × 64 × 10 × 4 = 156,160 bytes per benchmark clip for joint channels alone.

| Clip | Raw track bytes | Packed track bytes | Ratio | Sampled peak error |
|---|---:|---:|---:|---:|
| Idle | 65,880 | 15,212 | 4.33× | 1.138 mm |
| Walk | 65,880 | 15,281 | 4.31× | 0.974 mm |
| Run | 65,880 | 15,286 | 4.31× | 0.878 mm |
| Half moving | 131,760 | 12,434 | 10.60× | 0.660 mm |

Ratios exclude lookup tables, the constant pose and runtime cache. Error compares raw and
packed joint positions and three 10 cm probes at each joint. Sampling at 60 Hz can miss
peaks between samples. This metric does not cover additional uniform cache interpolation.

## Regression evidence

The debug and release crate runs each passed 35 unit tests and one doctest. The initial
recovered suite had four failures. We corrected the order of projected blend weights and
added 20-bit quaternion components for deep chains. Two fixture expectations changed in
tests_hard.rs. The unreachable FABRIK chain has three 10 cm segments, so we check every joint
against its straightened position. Reversing from 0.1 to −0.3 crosses the previous cycle's
0.8 event only. A second case starting at 0.3 checks both events in traversal order.
The original source remains in the internal incomplete/aero-anim rescue directory.

Four added regressions cover scratch capacity, cache reuse, malformed inputs and long root
motion jumps. Rattle and integrated character movement, IK and ragdoll remain unverified.

## Live transitions, 25 December 2026

Set animator.clip to switch clips. The simulation advances the incoming and outgoing
cursors with the same speed and looping policy. The blend uses simulation seconds even
when speed is zero. Initial playback respects an authored time. Subsequent clips start
at zero, or at the end when reversing. Blend zero switches immediately on the next tick.
Requesting the outgoing clip swaps both cursors and complements the blend weight.
A third clip waits for the fade to finish. The latest request wins and the next fade
starts on the following tick. This bounds sampling at two clips and can delay a request
by the remaining fade time. Set blend to zero for an immediate cut. Changing the model
discards the outgoing cursor.

The GLB renderer samples each original channel with its authored interpolation, crossfades
local transforms through aero-anim and fills missing morph channels from mesh defaults.
The reusable scratch poses belong to the rig. Each entity owns its cursors in the world.
Compressed playback and batched evaluation remain separate from this rendering path.

Both scripts/check-animation.sh fast and integrated passed with empty validation logs.
The script adds a STEP clip in a temporary copy of the lamp. At 640 × 360 the moving
instance's top row progressed from 84 to 96, 102 and 109 at 0%, 50%, 75% and 100% of
a 12-tick transition. The other instance stayed at 109. Midpoint load and three-tick
replay each matched the corresponding PNG exactly. A separate reverse switch advanced
both cursors and cleared the outgoing state at one second. The workspace passed 277 tests.

Both devices also passed the interrupted transition checks. The silhouette moved from
row 90 to 88 on the first reversed tick and reached 96 halfway into the queued fade.
Captures immediately before and after each request matched byte for byte. An eight-tick
replay from a save with a pending third clip reproduced the world and the final PNG.

## Audit and hardening, 25 December 2026

`crates/aero-anim` had already been recovered from `../../incomplete/aero-anim` in commit
`8a73ada`. A full line-by-line audit against `briefs/motion.md`, `rattle-rust`,
`engine-crate` and `aero-animation` fixed the following issues:

- `clip.rs`: reject duplicate morph tracks and key times past `duration + 1e-5`; prevent
  non-looping endpoint events from re-firing when `prev_time` is already past `duration`
  (or at/below 0 in reverse); normalize single-key returns in `sample_quat`.
- `compress.rs`: reject clips with more morphs than the skeleton; lower the angular
  tolerance floor to `1e-6` rad with up to 7 retries for deep chains; switch
  `measure_skin_error_mm` to full `Mat4` products so shear under nonuniform ancestor scale
  is included in the measured skin error.
- `blend.rs`: clamp negative/non-finite weights to 0 in `blend_three`; preserve mirrored
  (negative) reference scales and guard near-zero/NaN scales in `blend_additive`.
- `blend_space.rs`: ignore degenerate triangles in `in_circumcircle` and strip zero-area
  triangles from Bowyer-Watson output; recover cleanly if `SyncGroup::phase` is non-finite.
- `graph.rs` + `graph/compile.rs`: reject `Float` NaN defaults/conditions and invalid
  comparison ops on `Bool`/`Trigger`; honor `CompareOp::Ne` for `Trigger` and clear
  triggers only when matched as true; prevent `ANY_STATE` crossfades from restarting on
  themselves every tick; snapshot `layer_pose` before transitions, promote `next_state`
  when `NextState` interrupts, clear stale inertial offsets on hard cuts, and damp
  interrupted crossfade residuals without popping (using `0.2 * duration` half-life).
- `ik.rs` + `ik/spring.rs`: normalize active-ragdoll delta quaternions before `atan2`;
  guard `SpringBoneChain::step_all` if public `positions`/`previous` vectors are shortened.
- `motion_match.rs`: return `None` for non-finite queries, skip NaN frame costs, relax
  bound pruning to `lb > best_cost`, guard non-finite `TrajectoryPredictor::predict`
  inputs, and wrap `MotionMatcher::current_time` with circular delta checks on loops.
- `timeline.rs`: reject non-finite `speed`/`duration` and key times; raise cubic Bézier
  solver loop from 10 to 16 iterations; fix `collect_markers` for `LoopMode::None`
  endpoints, `Repeat` wraps/full loops, `PingPong` bounces (no boundary double-fire) and
  nested sub-timeline markers.
- Rattle hygiene and crate limits: replaced `div_ceil`, `rem_euclid`, `partition_point`
  and `is_some_and` with simple core constructs (`skeleton.rs`, `anim2d.rs`, `author.rs`,
  `retarget.rs`); split graph validation into `graph/compile.rs`; moved two tests from
  `tests_hard.rs` to `tests_edge.rs`; added `tests_audit.rs` (10 new tests). Every file in
  `crates/aero-anim` is at most 500 lines and 110 characters wide.

Verification (internal drive, `CARGO_TARGET_DIR=$PWD/target/anim`, offline rustc):
- `cargo test --offline -p aero-anim`: 45 passed, 1 doctest passed, 0 warnings.
- `cargo test --release --offline -p aero-anim`: 45 passed, 1 doctest passed, 0 warnings.
- `cargo run --release --offline -p aero-anim --example bench`: timings recorded above
  (compressed byte sizes and ratios unchanged; `target/anim` removed afterward per disk cap).
- `cargo check --offline -p aero-render`: passed (only 2 pre-existing warnings in `aero-gpu`).

### Remaining gaps

- Rattle compiler is not present under `.aero/sdk/`, so `cargo aero check aero-anim` has
  not been run; compatibility relies on static adherence to the `rattle-rust` rules.
- `scripts/check-animation.sh` (live Vulkan playback) was not re-run in this crate-only
  pass (no renderer/world/app crates were modified).
- `UniformSoa` caches TRS only (up to 2,048 frames, reducing sample rate on very long
  clips), and `measure_skin_error_mm` samples the packed representation at ~60 Hz rather
  than the uniform cache between frames.
- `CompressedClip` packed sampling is scalar per animated joint (8-joint `F32x8` runs on
  `UniformSoa`), lacks `strip_root`, reports ideal packed byte sizes for `Linear` tracks
  (`24` / `12` B) rather than heap struct sizes, and leaves morph tracks un-decimated by
  RDP (constant reduction + 16-bit quantization only).
- `InertialBlender` is C0 exponential offset decay without velocity matching.
- `GraphInstance` clamps looping `ExitTime` to 1.0 after the first cycle and ticks a shared
  `SubGraph` once per referencing layer/slot; `Timeline::collect_markers` caps `PingPong`
  traversal at 64 half-cycle segments.
- `aero-anim` still has no end-to-end character controller combining graphs, IK, root
  motion, spring bones and active ragdoll inside the live game.

## Fifth round: live engine integration, 26 December 2026

Wired `aero-anim` into the running game across `aero-anim`, `aero-script`, `aero-render`,
and `aero-app` without modifying physics or ragdoll ownership:

- **Components (`crates/aero-script/src/components/motion.rs`, `mod.rs`)**:
  - Added `Locomotion` (optional clip overrides, `walk_speed`, `run_speed`, `turn_rate`,
    `foot_ik`, `look_at`, `crouching`, saved `phase`/`air_time`/`land_time`, `lod_far`).
  - Added `SpringBone` (`joint`, `count`, `stiffness`, `damping`, `gravity`, `wind`, `radius`).
  - Added `Timeline` (`file`, `playing`, `time`, `speed`, `looping`, `lock_controls`, `skip`,
    `ended`).
  - Extended `Place` with `joint: Text` and `Animator` with `layer_*` (masked second clip)
    and `additive_*` (hit reaction).
- **Renderer (`library.rs`, `pose.rs`, `things.rs`, `kept.rs`, `draw.rs`, `lib.rs`)**:
  - Added `Library::set_poses` / `with_pose` and `Library::set_attached` / `child_place`,
    retaining previous-tick transforms for smooth interpolation and motion vectors.
  - Marked entities with `Locomotion`, `SpringBone`, or `place.joint` as `Item::is_posed` so
    `Kept::lively` updates them each frame.
  - Pose priority in `add_lively`: `broken` > `ragdoll` > `posed` > legacy `playing` > `rest`.
- **Character controller (`aero-anim/src/character.rs`, `aero-app/src/anim_rig.rs`,
  `anim_eval.rs`, `animation.rs`)**:
  - Built 15-joint humanoid skeleton matching `Ragdoll::humanoid_template(1.0)` (shifted
    `-0.9` Y) plus virtual `hand_l`, `hand_r`, `foot_l`, `foot_r` leaf tips for IK and sockets.
  - Procedural idle/walk/run/strafe/crouch/jump/land with stride-matched phase (`4 * 0.9 *
    sin(swing)`), counter-swinging arms, torso counter-twist, and backward-bending knees
    (`+X` swings leg toward `-Z`, `-X` bends knee toward `+Z`).
  - Auto-discovers glTF locomotion clips by name and bakes them into `CompressedClip` +
    fast 8-joint SoA cache (with raw `Clip` fallback).
  - Foot IK rays via `Around::ray`, hip drop, head/torso look-at clamping, masked layers,
    additive reactions (plus procedural `wave`, `aim`, `strike`, `cheer`, `hit` on `humanoid`),
    Verlet `SpringBoneChain` with `sky.wind`, distance LOD throttling (every 2nd/4th tick),
    and `Pool::slices` parallelism with exact `save`/`load` (including `previous_positions`).
  - Joint attachments (`place parent=hero joint=hand_r`) resolved in `Playback` and sent to
    renderer via `Library::set_attached`. Patches for `aero-live/src/find.rs` (`near`) and
    `aero-app/src/physics.rs` (kinematic body sync) are in `engine/notes/patch-motion.diff`.
- **Told scenes (`aero-app/src/scenes_parse.rs`, `scenes.rs`, `run.rs`)**:
  - `.scene` DSL supporting keyframes with easing (`linear`, `in`, `out`, `smooth`, `bounce`,
    `spring`, `step`), `cam cut|to|rail`, `play`, `sound`, `say` captions, `call` events,
    `skip`, `end`, hot-reload, control locking/restoration, and line-numbered fix-it errors.
  - Live commands: `scene play|stop|at SEC|skip NAME` and `scene film NAME FILE` (60 fps PNGs).

### Measurements (AMD Ryzen 5 8645HS, Linux, 26 December 2026)

| Test / Benchmark | Result |
|---|---:|
| `cargo aero check aero-anim` | rustc 50 passed, Rattle 49 passed (0.3 s) |
| `cargo aero check aero-script` | rustc 1 passed, Rattle compiles |
| `cargo aero check aero-render` | rustc + Rattle 18 passed (5.4 s) |
| `cargo aero check aero-app` | rustc 12 passed, Rattle 12 passed (1.4 s) |
| `aero-anim` release bench: 200 walking humanoids + foot IK (1 / 2 / 6 threads) | 0.491 / 0.264 / 0.103 ms/tick |
| `aero-anim` release bench: 1,000 chars × 60 bones × 3 clips (1 / 6 threads) | 0.654 / 0.152 ms |
| `aero-app` 200 walking humanoids, full ECS + Pool (6 threads): debug / Rattle | 0.744 / 0.409 ms/tick |
| `aero-app` determinism: 1 vs 2 vs 6 threads & mid-walk save/load | bit-identical |

### Real-game verification (`scripts/try.sh` on `fast`, Vulkan validation, exit 0)

- Walk front 6-frame strip: `.aero/motion-shots/walk_front.png` — arms lowered, swinging,
  gold sword attached to `hand_r`, smooth alternating stride.
- Walk + `layer_clip=wave layer_mask=upper_arm_r` side 6-frame strip:
  `.aero/motion-shots/walk_side.png` — right arm waves holding sword while left arm swings
  and legs walk with knees bending strictly backward.
- Told scene `scene at 0.8 intro`: `.aero/motion-shots/scene_at.png` — smooth camera rail
  aimed at `hero`, centered caption `"Action: walking and waving!"`.
- `scene film intro`: wrote 90 numbered 60 fps PNGs (`f-00001.png` .. `f-00090.png`);
  midpoint checked in `.aero/motion-shots/film_00045.png`.

### Remaining gaps

- `place parent=... joint=...` is resolved for rendering; `near` (`aero-live/src/find.rs`)
  and kinematic body sync (`aero-app/src/physics.rs`) require applying
  `engine/notes/patch-motion.diff`.
- When a parent entity is an active ragdoll, `Playback` does not yet pull the ragdoll's
  world bone transform back into `sockets` for hand-held props.
- `Playback::eval_and_commit` still clones per-entity pose/socket vectors on commit;
  reusing pre-allocated buffers in `Library` will cut allocations further.
- `scene` `sound` fires both a `sound` entity trigger and a world event; no real glTF
  multi-clip character asset is committed in `fixtures/` to visually inspect glTF skinning.
- `humanoid` has a small (3 cm) rest-pose gap between pelvis and torso boxes inherited from
  `Ragdoll::humanoid_template`.

## Sixth round: SDF bodies, clothes, quadrupeds, life, gait & DQS, 26 December 2026

Replaced the box humanoid with smooth, watertight, skinned procedural people and quadrupeds built
by code with zero asset files:

- **SDF body builder (`crates/aero-shape/src/people/`)**:
  - `sdf.rs`: `aero_math` SDF primitives (`sd_sphere`, `sd_ellipsoid`, `sd_capsule`,
    `sd_round_cone`, `sd_vertical_loft`), polynomial `smin`/`smax`, non-uniform rectilinear
    `SdfGrid`, coarse 4x4x4 block-skipped **Marching Tetrahedra** (Kuhn 6-tet decomposition,
    O(1) shared edge table, exact-zero perturbation), Newton surface projection, Taubin
    shrink-free smoothing, and area-weighted vertex normals. Core humanoid SDF is verified
    watertight closed 2-manifold (`is_closed_manifold() == true`, `euler_characteristic() == 2`,
    `degen=0, dup=0, unpaired=0`).
  - `spec.rs`: word parser for `humanoid` (`height`, `build`, `male`/`female`/`sex`, `age`,
    `skin`, `hair short|long|bald [#hex]`, `shirt`, `trousers`, `skirt`, `coat`, `hat`,
    `helmet`, `armour`/`armor`, `shoes`, `eyes`, `seed`) and `quadruped` (`dog`, `horse`,
    `height`, `build`, `coat`, `mane`, `eyes`, `seed`). Reuses `aero_shape::look`.
  - `human.rs` + `human_details.rs`: 7.5-head adult proportions (soles flush at `y = -0.90`,
    crown ~`+0.85`), smooth overlapping torso ellipsoids/cones (no flat shoulder shelves or hard
    `if` SDF cutoffs), neck, face planes (brow, nose, jaw, cheeks, ears, eye sockets, lips),
    articulated eyeballs (sclera/iris/pupil) + upper eyelids, jaw weighting, sleek calves, shoes,
    continuous offset clothes (`shirt`, `trousers`, `coat`) + sculpted `skirt` (pleated),
    `armour` (cuirass, pauldrons, greaves), `hair`, `hat`, `helmet`, subtle fold normals, gentle
    SDF AO (floor `0.72`–`0.76`), 1-pass anti-aliased garment color borders, and articulated
    hands (5 fingers at LOD 0, mitten + thumb + index at LOD >= 1).
  - `quadruped.rs`: dog and horse from the same SDF + MT + Laplacian weight builder (15 bones,
    feet flush at `y = 0`).
  - `skin.rs`: inverse-distance 4-bone weights with Laplacian surface smoothing (locking shoes,
    eyes, eyelids, jaw).
  - `mod.rs`: `HUMAN_CACHE` / `QUAD_CACHE` keyed by geometry key so color variants reuse the
    SDF mesh, normals, UVs, and skin weights in ~1.1 ms (`recolor_humanoid` / `recolor_quadruped`).
- **Animation, DQS, life, grip & quadrupeds (`crates/aero-anim/src/`, `crates/aero-render/src/pose.rs`)**:
  - `skin.rs`: `DualQuat` shortest-arc blending and closed-tube joint volume measurement.
  - `character.rs`: extended `HUMANOID_BONES` to 24 (preserving ragdoll bones `0..11`, adding
    wrists, ankles, jaw, eyes, eyelids, fingers, thumbs + 2 virtual sole tips). Added
    inverted-pendulum stance-locked two-bone leg IK (from actual stance foot Z), heel-strike
    dorsiflexion / flat mid-stance / toe-off plantarflexion, pelvis-torso counter-rotation,
    delayed elbow swing, real run flight phase (both soles airborne), turn banking lean,
    per-entity seeded blinking, breathing, idle weight shifts, eye gaze, speech jaw, and
    held-item finger grip.
  - `quadruped.rs`: 15-bone skeleton + speed-matched 4-beat walk, 2-beat diagonal trot, and
    3-beat bound gallop with spine flex, flight phase, neck pump, and wagging/streaming tail.
  - `pose.rs`: propagates 11-bone ragdoll transforms onto child bones `12..=24` so hands,
    fingers, feet, jaw, eyes, and eyelids never detach during ragdoll physics.
- **Engine wiring (`crates/aero-app/src/{animation,anim_rig,anim_eval}.rs`)**:
  - `Playback::new` replaces the box humanoid installed by `Physics::new` unconditionally.
  - On-demand registration of `humanoid ...` and `quadruped ...` word specs with `has_morphs:
    false` for full cluster LODs; `rig_by_text` cache (no per-tick String allocs), joint-index
    socket lists, `mem::take` pose transfer, 15 m foot-IK ray cutoff, 25 m life cutoff, look
    targets from `locomotion.look_at` -> `eyes` -> `goal`, speech detection from `sound`, and
    automatic hand grip when `place parent=... joint=hand_l|hand_r` is present.
- **Skinning architecture choice (`aero-render/src/bend.rs` + `shaders/render/bend.comp.glsl`)**:
  - The renderer already runs skinning **once per tick in a compute pass (`bend.comp.glsl`)**
    only when `pose != bent.pose || weights != bent.weights`, sharing bent vertices across
    main, shadow, reflection, and ray passes. Kept that design over mesh-shader skinning (which
    would re-skin every vertex per view and per cluster). Added a `git apply`-verified GPU DQS
    patch inside `notes/patch-people.diff` needing zero changes to `bend.rs`, `draw.rs`, or
    `data.rs` (falls back to LBS for non-uniform scale).

### Measurements (AMD Ryzen 5 8645HS, Linux, RTX 4050 `fast`, 26 December 2026)

| Metric | Before | After |
|---|---:|---:|
| Humanoid LOD 0 SDF build (cold) | 372.34 ms (75,052 tris, 4,295 KB) | 194.06 ms (35,584 tris, 2,041 KB) |
| Humanoid LOD 1 / LOD 2 SDF build | 53.32 ms / 28.62 ms | 38.37 ms (10,856 tris) / 20.59 ms (6,048 tris) |
| Cached color variant (same `geom_key`) | 1.55 ms | 1.12 ms |
| Extra GPU `Bent` buffer per instance (LOD 0) | 1,763.0 KB | 837.9 KB |
| Dog / Horse LOD 0 SDF build | 131.90 ms (25k) / 142.87 ms (26k) | 80.35 ms (13.5k) / 88.35 ms (14.2k) |
| Joint volume loss: `elbow_90` (LBS vs DQS) | 5.70% | 0.72% |
| Joint volume loss: `elbow_120` (LBS vs DQS) | 8.61% | 1.32% |
| Joint volume loss: `twist_120` (LBS vs DQS) | 16.41% | 1.72% |
| Joint volume loss: `bend_twist` (LBS vs DQS) | 11.23% | 1.64% |
| Foot sliding (stance ankle, walk / run) | 920.7 / 1,569.8 mm (pre-IK) | 0.00 / 0.00 mm/step |
| `aero-anim` release bench, 200 humanoids + IK (6 threads) | 0.103 ms (11-bone) | 0.242 ms (24-bone + stance IK) |
| `aero-app` `bench_200_walking_humanoids` (debug, 6 threads) | 0.771 ms/tick | 0.472 ms/tick |
| `aero-run` 200-person 8-archetype crowd `animation` system | 1,833 us (`tick 2,170 us`) | 903–1,209 us (`tick 1,243–1,554 us`) |

Final `cargo aero check aero-shape aero-anim aero-render aero-app`:
- rustc: 143 passed, 0 failed
- Rattle: `aero-shape` 52, `aero-anim` 53, `aero-render` 20, `aero-app` 15 (all 0 failed)

Real-game validated screenshots (`scripts/try.sh` on `fast`, exit 0):
- `.aero/people-shots/lineup.png`, `woman_2m.png`, `knight_2m.png`, `horse_lady.png`,
  `far_30m.png`, `walk_10.png` (10-frame side-view stride), `run_6.png` (flight phase),
  `crowd_200.png`.

### Patches in `notes/patch-people.diff` (`git apply --check` clean)

1. `crates/aero-app/src/physics.rs`: match `humanoid ` prefix in `show_ragdolls`.
2. `crates/aero-live/src/find.rs`: resolve `place.joint` via `socket_pose` in `where_is`.
3. `crates/aero-render/src/library.rs`: expose `Library::ragdoll_bone` so `Playback` keeps
   props attached to active ragdoll hands.
4. `shaders/render/bend.comp.glsl`: GPU Dual Quaternion Skinning (rigid-bone fast path, LBS
   fallback).

### Remaining gaps

- `aero-run` 200-person crowd `animation` system is 0.90–1.21 ms (full ECS `world.set` + rays)
  vs the 0.5 ms target; batching `phase_updates` and persistent per-worker scratch would push
  it lower. Headless `player` disconnects immediately after `look`, so `show.costs()` GPU &
  CPU picture timings were not captured directly via live `perf`.
- Eyes sit slightly recessed in brow shadows at 2 m; horse ear tips show mild voxel thinning
  at `0.038 * h`; all garment regions share one `CookedMaterial` roughness/metalness until
  per-part materials are enabled in `cook_shape`.
- Applying `notes/patch-people.diff` is required for live GPU DQS, `where_is` joint lookup,
  and ragdoll hand-prop following.
