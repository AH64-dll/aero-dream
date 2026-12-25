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
