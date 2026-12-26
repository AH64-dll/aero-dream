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

## Seventh round: painted faces, crisp clothes, hair cards, moves & async build, 26 December 2026

Replaced the vertex-colored SDF head and blurry clothes with a multi-material PBR textured
pipeline (zero warnings across `aero-shape`, `aero-anim`, `aero-render`, `aero-app`; keeping
the lead's `turns.rs` and 2 ms/frame model-upload changes in `aero-app`/`aero-render`):

- **Spec & words (`crates/aero-shape/src/people/spec.rs`, `aero-app/src/models.rs`)**:
  - Added `key=value` parsing alongside `key value` (e.g.
    `humanoid female age=60 hair=grey coat=brown face=3 beard=full belt=brown`).
  - Added `HairStyle::{Short, Long, Tail, Curly, Bald}`, `BeardStyle::{None, Stubble, Short,
    Full, Mustache}`, 8 distinct `face_preset` archetypes (`oval`, `round`, `square`, `heart`,
    `long`, `strong`, `soft`, `aged`), `belt`, and `texture_key()` FNV-1a cache hashing.
  - Documented every humanoid and quadruped word in `help shape`.
- **Parametric head & painted PBR textures (`head_mesh.rs`, `tex_common.rs`, `tex_head.rs`,
  `tex_parts.rs`)**:
  - Replaced the coarse Marching Tetrahedra head with a smooth 64x40 parametric head mesh
    aligned pixel-for-pixel with a dedicated 512x512 painted head atlas (warped front UVs,
    skin color zones, pores, freckles, age wrinkles, bolder brows, lash lines, softer
    nostrils, Cupid's bow glossy lips, shaded ears, hairline roots, beard/stubble/mustache).
  - Added glossy 256x256 eye textures (sclera veins, dark limbal ring, `0.54` radial iris,
    pupil, corneal catchlights, `clearcoat=1.0`), relaxed upper eyelids covering the top ~28%,
    fine-woven cloth textures (`freq=96..128`), pebbled leather, forged brushed steel with
    brass trim & rivets (`metallic=0.94, roughness=0.18..0.30`), and 256x256 alpha-cutout hair
    strand textures (`ATEX_FLAG_CUTOUT_ALPHA`, `generate_cutout_mip_chain`).
  - Improved bare anatomy (narrower shoulders, collarbones, teardrop deltoids, narrow elbow +
    olecranon, forearm flare, oval wrists, patella, asymmetrical calves, 5-finger hands with
    knuckle bumps, thenar pad, and nail plates at LOD 0).
- **Crisp 3D clothes & hair cards (`clothes.rs`, `hair_cards.rs`)**:
  - Dense SDF-projected garment shells (`16x32` torso + 4 Newton push steps + `max_rx` clamp
    stopping armpit wings) with closed shoulder yokes, raised collars, cuffs, hems, flush
    buttons, waist-outside leather belts + metal buckles, midline-clamped trousers legs,
    welded-seam pleated skirts (`ss=48`, seam at back `+Z`), shiny steel knight armour
    (cuirass, pauldrons, vambraces, greaves, sallet helmet), and hidden-skin triangle culling.
  - Suppresses shirt shell under coats and tailors coat length cleanly over skirts.
  - Tight scalp hair cap eliminating crown gaps plus tangential alpha-cutout strand cards for
    `short`, `long`, `tail`, `curly`, and jaw-weighted beard locks; added `H_HAIR = 24` bone
    (`HUMANOID_BONES = 25`) for swaying long hair and ponytails.
- **25+ blendable game moves (`crates/aero-anim/src/moves.rs`, `character.rs`)**:
  - `idle`/`idle1`, `idle2`, `idle3`, `talk`, `wave`, `point`, `sit`, `crouch`, `climb`,
    `pickup`, `push`, `swim`, `slash1`, `slash2`, `block`, `shoot`, `hit_front`, `hit_back`,
    `hit_left`, `hit_right`, `die1`, `die2`, `dance`, `cheer` — wired directly to
    `animator clip=NAME` with crossfade blending and one-shot `ended=1`.
- **Multi-material ATEX & zero-hitch worker (`aero-render/src/library.rs`, `pose.rs`,
  `aero-app/src/people_cook.rs`, `animation.rs`, `anim_rig.rs`, `anim_eval.rs`, `run.rs`)**:
  - Added `Library::put_cooked` returning pre-baked `[albedo, normal, orm, none]` ATEX sets in
    `Library::material`, cached under `.aero/cache/people/`.
  - Added `Playback::with_waits(library, setup.hidden)`: live frames reuse the pre-built
    stand-in immediately (**0.40 ms**) and build high-res textured people on a background
    worker thread; hidden runs (`scripts/try.sh`) wait synchronously.

### Measurements (AMD Ryzen 5 8645HS, Linux, 26 December 2026)

| Metric | Round 6 | Round 7 |
|---|---:|---:|
| First spawn frame (interactive, `waits=false`) | 194.06 ms (blocking) | **0.40 ms** (stand-in + worker) |
| Head texture / materials per person | 0 (vertex colors) | 512x512 head + 256x256 eye/hair/cloth/steel |
| Built-in humanoid game moves | 5 layer-only actions | **25 blendable moves** (`animator clip=NAME`) |
| `aero-shape` rustc + Rattle tests | 52 passed | **53 passed, 0 failed** (2.1 s) |
| `aero-anim` rustc + Rattle tests | 53 passed | **54 passed, 0 failed** (0.4 s) |
| `aero-render` rustc + Rattle tests | 20 passed | **22 passed, 0 failed** (10.5 s) |
| `aero-app` rustc + Rattle tests | 15 passed | **18 passed, 0 failed** (18.8 s) |
| Total `cargo aero check` rustc suite | 143 passed | **150 passed, 0 failed** |
| Foot slide (walk / run) | 0.00 / 0.00 mm/step | **0.00 / 0.00 mm/step** |
| DQS volume loss (`elbow_90`..`twist_120`) | 0.72%–1.72% | **0.72%–1.72%** |
| `aero-anim` release bench, 200 humanoids (6t) | 0.242 ms (quiet) | 1.239 ms (shared-host contention) |

Real-game validated screenshots (`scripts/try.sh`, Vulkan validation, exit 0 on `fast` and
`integrated`, saved in `.aero/people7-shots/`):
- `heads12.png`, `heads_close_a.png`, `heads_close_b.png` (12 distinct textured heads)
- `showcase_integrated.png` (integrated GPU verification), `moves.png` (moves row + 2 deaths)

### Remaining weaknesses

- Armpit/shoulder transition of SDF-projected shirts/coats still shows slight pinching when
  arms drop down from T-pose to idle; dedicated shoulder-sleeve gusset geometry would smooth
  it further.
- Short/curly hair card edges near the cap rim remain slightly blocky at < 1 m close-up.
- Eyes look slightly downward on a few head angles relative to the brow; raising the iris UV
  center by ~0.04 and widening cheek fullness slightly will soften portraits further.
- `aero-anim` release benchmark ran under concurrent multi-agent CPU load; re-measure on a
  quiet machine before comparing against round six's 0.242 ms.

## Recorded people (26 December 2026)

35,851 moments (20 minutes at 30 a second) in 5.2 MB, ready 23 ms after reading. A person costs 4 µs a tick for search, pose,
smoothing and feet. Standing feet slide 4 to 60 mm/s up to 3 m/s. With the runs of CMU the recordings go up to 6.5 m/s at
their own speed. Weakest: slanted walking (0.22 m/s) and turning on the spot (0.4 m/s).

## `agile`: over, under and up things without marks (26 December 2026)

`aero-app/src/agile.rs`. While `walker.wish` goes somewhere, some rays ahead look for the wall, its edge, the room above it,
the ground behind it. The plan (`Look::plan`) is kept in the component, so saves and network games have all of it, and the
walker is carried (`flying=2`) until it is done. The way is that of the recording, bent: over things the highest moment is
put above their middle, on a climb the hands stay at the edge and the body goes with them. Climbs above 1.35 m begin with a
pull-up and go over into getting up from a low ledge; both are recordings of real people, that of the ledge is somebody who
climbs down, turned around in time.

## Blows, falls and getting up (26 December 2026)

- `aero-anim/src/sway.rs`: two springs in every figure. Changes of speed that nobody asked for (a wall, a push, a blast, a
  landing) and `locomotion.jolt` lean the trunk, throw the head late, bend the knees and put the arms out. It costs nothing
  while nothing happens.
- Physics takes a falling body over from the pose and the speeds of its limbs (`Figures` between `Playback` and `Physics`), and
  hands it back where it lies (`Mechanics::fallen`). `agile` then plays `up_front` or `up_back`, recordings of people who get
  up, and `Figure::take_over` fades from the limp pose, half in 0.2 s. `ragdoll.rises` is after how many calm seconds.
- `Figure::save` has everything now, because the pose decides how somebody falls and so belongs to the game.

## Loose cloth and hair (26 December 2026)

- `aero-anim/src/worn.rs`: skirts, the lower part of coats, capes, long hair and tails are nets of at most 16 columns of
  knots. In each tick five small steps (three from 12 m, two from 20 m, none from 30 m): threads along, across, slanting and
  over two rows, a pull towards the sewn shape, air against the broad side, and the limbs of the body as lines with a
  thickness. A row is worked on at once, so the compiler makes AVX of it. 35 us for somebody in a long gown with a tail of hair
  (115 knots), 0.7 ms a tick for 100 such people on six threads.
- Collisions are one-sided: each knot has a way out of the body (`outward`), and is brought back there however fast a leg
  went through. The middle between two knots and between four are pushed as well, or a knee comes out between them.
- A net is made in `aero-shape/src/people/worn.rs` (`sew`), with the fine surface whose corners go with the four knots around
  them. For the renderer knots are bones after the 31 of the body. Ragdolls: `Library::hang_on_ragdoll`.
- Knots are part of the saved state (`Hang`), so a loaded game goes on the same.
- Found on the way: people further than `lod_far` had no pose in the ticks that they are left out of, and stood in their A
  every other tick; a tail of hair had always been cut off.

## Recorded gestures (26 December 2026)

- 30 more takes of CMU in `moves.amov` (283 KB for all): `animator clip=sit` and so on, listed in `help animator`. Those of
  the same name that code made are only for when there are no recordings.
- For gestures the path stands still (`Motions::stays`), so all swaying and stepping is in the pose and feet stay where they are.
- `Motions::close` lets a take go round: over its last 0.3 s it becomes what came before its beginning. A mark on its moments
  tells the player that it does; other takes end by themselves whatever `looping` says, and then `locomotion` has the body again.
- `sit` has `sit_in` and `sit_out`. `Playback::find_way` plays them before and after, so games only say `sit`, and later
  something else or nothing.
- Layers and additive clips take recordings too. One that ends comes and goes by itself (0.25 s).

## Hands on things (26 December 2026)

- `aero-anim/src/hands.rs`: `Hand` is where a hand is on its way (saved with the figure), `Touch` what it is on. `lay_hand`
  turns the palm flat, bends the arm with the elbow down, closes the fingers. A hand goes over to another thing without a
  jump, and lets go of what is a quarter of a metre too far. `lean_over` bends the trunk to low things.
- The component `reach` says it for a game. What hangs at a bone of the same body (a gun) is done after the hand that carries it.
- Who walks against something and hardly gets on puts the hands there by itself (`Playback::touches`): two to six rays, only then.
- It comes last, after the feet (`stand`) and before the look.

## Swimming (26 December 2026)

- Physics says how deep somebody is in water: `walker.depth` is metres of water above the soles. `Walker::swims()` is what
  everything asks: too deep to stand (0.66 of the height), or on the ground more than 1.1 heights down.
- `animation.rs` (`stroke`) chooses: `tread` below 0.3 m/s (made by code), `swim_back` backwards, `swim_breast` up to 1.35 m/s
  or below the surface, `swim` (crawl) faster. `locomotion.phase` goes round once per recorded loop, faster with the speed.
- Cook strokes with `--afloat`: no foot stands, no hand holds, and the hips are on the mean where the middle of the body is.
  `Afloat` puts them just under the surface and turns the body the way it goes; `Figure.climb` eases that turn, because the
  ground stops a dive from one tick to the next. Changes of stroke take twice the time (`Figure::soften`).
- While a move has the whole body the search for steps doesn't run (`eval_base_pose`). It once did, and spun a treading man.
- `wish.y` dives and rises in water; near the surface nobody is pushed out of it. `mover` dives where the player looks and
  comes up with the key to jump.
- A swimmer pushes 0.2 of its capsule's volume away and lies along its way; before, the upright capsule left a carpet of foam.
- Seen from above, `water.comp.glsl` follows the bent way in 8 growing steps and 5 halvings (`bent_gap`). One sample alone drew
  bright rims below bodies and a second outline above them. Where the way goes by behind something, the last clear step
  is shown, not the edge: the edge smears.

## Ladders (27 December 2026)

- `ladder half=0.25,2 rung=0.3` on anything with a place, `model shape="ladder 0.5 4"` for its looks. Every `walker` that goes at it
  climbs; whoever has no `agile` borrows one for as long (`agile::borrow`, `leave`). `ladders.rs` holds all of it.
- `Agile.edge` is the side, the height and the speed on it, seen from the ladder, so it may lean, move or hang at a ship.
- No recording: `limb` says for a height which rung a hand or foot is on. Right foot and left hand go together. All is a function of
  the height alone, so going down is going up backwards, and nothing has to be saved. Who stops drifts to a height with all four on rungs.
- `aero_anim::hold_on` puts wrists and ankles there before `Figure::follow` smooths, so getting on and off needs no code of its own.
- The top: ground beyond the edge starts the `climb` of `agile`. From above: walking out over a ladder with nothing below gets on it.
- A swimmer at an edge up to 0.85 m above the water climbs out with `agile` as from a hang.

## Ninth round: hair as locks, necks, hands, cloth, strangers by number (27 December 2026)

- `humanoid seed=N` alone is a complete stranger (`variety.rs`): sex, age, build, skin, face, hair, matching clothes and cloth.
- Hair (`hair_cards.rs`): a matt layer on the scalp and 300 to 760 bent strips. What made it look like hair and not like shingles:
  starts spread over the whole height (not in rows), roots hardly darker than tips, locks that lie on the head until the hairline.
- The recordings of CMU hang the collarbones low on the spine, so they point 15 to 35 degrees up; copied onto ours, everybody shrugged
  while running or waving. `Motions::add` takes our own collarbone for these. After a change there: `motions/cook.sh`.
- `neck_shares` gives the skin of the neck and the collar the same bones by height alone, so that no neck comes through a collar.
- `sling` in `eval_torso_sdf` is the muscle from ribs to arm; without it the collarbones were a ledge.
- A wall thinner than a step of the sculpting grid comes out torn: a collar is a full ring, the neck inside hides it.
- Hidden runs make all new people at the same time (24 of them: 26 s -> 5 s), windows with up to four workers behind stand-ins.
- Tried and left out: a second highlight along the hair costs a lookup for every pixel of the picture.

## Falling bodies and what they wear (27 December 2026)

- The ragdoll's skeleton starts from the A-pose the people are modelled in. It was a T-pose, so every arm that hung was "60 degrees off".
- `JointKind::Ball.side_limit`: with a cone and a narrow side limit a ball joint is a hinge. Knees and elbows bend one way only.
- `body_from_ragdoll` takes turns from the physics but places from the person's own bones, so no build tears at the shoulder.
- `worn.rs`: a sheet around legs follows the nearest limbs (`near_legs`), more towards the hem; it was tied to the hips and flew up.
- A test body must start above the floor: one that starts inside falls through forever, which looks like "never sleeps".
