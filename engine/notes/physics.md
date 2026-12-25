# Physics (`aero-physics`, `aero-physics2d`, `aero-mech`)

Date: 2026-12-25.
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with `rustc` (`CARGO_TARGET_DIR=$PWD/target/physics`, `target-cpu=x86-64-v3`).
Note: The Rattle compiler is missing in this workspace (`.aero/sdk` only contains `harness` and `library`), so Rattle checks and cross-compiler hash verification were **not** run on this round's changes.

## Design choices

- **Data layout:** Structure-of-arrays (`BodyStore` / `BodyStore2D`) with generation-checked handles (`BodyId`, `ShapeId`, `JointId` and 2D equivalents). Hot simulation vectors are reused with `clear()` so settled steps do not allocate.
- **3D solver:** Sub-stepped TGS soft contact solver (`sub_steps = 4`, `velocity_iterations = 2`, `contact_hertz = 60.0`, `contact_damping = 2.0`, `slop = 0.002 m`) with per-substep alternating zero-bias `relax` sweeps, velocity-threshold restitution, and sleeping-body pinning (`unpin_asleep` after solving) so quiet lower layers stay pinned when adjacent bodies tremble.
- **3D broadphase & narrowphase cache:** Parallel 4-pass radix sweep-and-prune (`sap.rs`) separating oversized proxies (`> 24 m`) from regular bodies, sorted `O(N+M)` two-pointer pair-cache matching, pose-delta contact reuse (`cand_reuse`, preserving the original baseline `CachedPairPose` so slow drift cannot stay frozen), and persistent graph colouring (`PARALLEL_COLORS = 24` plus scalar overflow) with parallel `WideManifold8` packing and warm-starting.
- **3D sleeping & ragdolls:** Partial-island sleeping (`island.rs`) keeps joint islands atomic while using a 2-hop contact awake barrier so distant quiet layers sleep. Ball joints use a regularized 3×3 block solver (`joint_ball.rs`) with post-contact angular damping (`damp_ball_joints(0.35)`). `capsule_box` (`collide_extra.rs`) scans the segment coarsely before refining and keeps the deepest feature point (fixing EPA/edge misses on tilted limbs).
- **2D raycasts & fixes:** Precomputed inverse ray direction + near-child-first BVH traversal with `enter_t > max_t` pruning (`tree.rs`, `types.rs`). Fixed conveyor `surface_speed` sign (`solver_wide.rs`), moved motor before limit clamping in `joint.rs` (hinge/slider limit bias `0.45`), and kept `FIXED_HASH_2D` unchanged.
- **`aero-mech` integration:** Raw `aero_world::Table` row/word diffing with cached schema offsets, word-equality fast path before float decoding, `ray(&self, ask: &RayAsk) -> Option<RayHit>` (no `World` parameter), dynamic `Place.parent` detach, scale applied to shapes, `MeshSource` trait object for `Body.shape` 0/5/6 with unit-box fallback, `Walker` character controller with moving-platform carry and `kin_moved_by_place`, `hit`/`enter`/`leave` events, `Sky.gravity` (default 9.81), and snapshot v2 preserving exact unit-quaternion bits when `(len2 - 1.0).abs() <= 1e-4` (matching `aero-physics/src/snapshot_shape.rs`).
- **Determinism hashes (1,000 steps; 1, 2, and 6 threads bit-identical under `rustc`):**
  - `FIXED_HASH_3D = 0x32fe_3032_5927_44e1` (updated from `0xec53_c850_e76c_e8d3` after broadphase/solver/pinning/collision changes; not re-checked under Rattle).
  - `FIXED_HASH_2D = 0x2669_1a5f_f6e2_a99b` (unchanged from baseline; not re-checked under Rattle).
- **File & line hygiene:** Every `.rs` file in `crates/aero-physics/{src,examples}`, `crates/aero-physics2d/{src,examples}`, and `crates/aero-mech/{src,examples}` is **<= 500 lines** and every line is **<= 110 chars**. Split 3D modules: `collide_mesh.rs` + `collide_extra.rs`, `tree.rs` + `tree_rebuild.rs`, `joint_solve.rs` + `joint_ball.rs`, `world.rs` + `world_step.rs` + `world_pairs.rs` + `world_solve.rs`, `queries.rs` + `queries_geom.rs`, `snapshot.rs` + `snapshot_shape.rs`, `solver_wide.rs` + `solver_scalar.rs`. Split 2D modules: `world.rs` + `world_step.rs` + `world_solve.rs`, `collide.rs` + `collide_seg.rs`. Split `aero-mech`: `lib.rs`, `schema_map.rs`, `shape_build.rs`, `sync.rs`, `walker.rs`, `writeback.rs`, `snapshot.rs`, `mesh.rs`, `tests.rs`.

## Benchmarks (`--release`, `target-cpu=x86-64-v3`, 60 Hz)

| Benchmark | 1 thread | 2 threads | 6 threads | Notes |
|---|---:|---:|---:|---|
| 3D 5,000 boxes, falling | 6.43 ms/tick | 4.77 ms/tick | **3.28 ms/tick** | target < 5 ms |
| 3D 5,000 boxes, awake pile (3 s) | 7.47 ms/tick | 5.81 ms/tick | **4.20 ms/tick** | target < 6 ms; **4,992/5,000 asleep @4s** |
| 3D 10,000 batched raycasts | — | — | 2.01 ms | 10,000 hits (best run: 1.64 ms; target < 1.5 ms) |
| 3D 1,000 ragdolls (11,000 bodies) | — | — | 12.09 ms awake / 0.0252 ms asleep | asleep after `sleep_body` |
| 2D 5,000 boxes, falling | 4.83 ms/tick | — | 2.99 ms/tick | |
| 2D 5,000 boxes, piled (3 s) | 8.57 ms/tick | — | 6.85 ms/tick | 0/5,000 asleep |
| 2D 10,000 batched raycasts | — | — | **0.40 ms** | down from 5.29 ms (target < 1.5 ms) |
| `aero-mech` 10,000 bodies at rest (no edits) | — | — | **0.0365 ms/tick** | target < 0.2 ms |
| `aero-mech` 10,000 bodies at rest (1 unrelated `Place` edit) | — | — | 0.2058 ms/tick | down from 0.3476 ms |

### 3D phase timing table (6 threads)

| Phase | total | bp | cache | np | color | solve | ccd | tree | sleep | pairs (% reused) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| falling (6t) | 3.28 ms | 0.84 | 0.57 | 0.19 | 0.08 | 0.91 | 0.01 | 0.42 | 0.09 | 7,167 (5.7% reused) |
| piled (6t) | 4.20 ms | 0.77 | 1.29 | 0.08 | 0.13 | 1.60 | 0.01 | 0.14 | 0.00 | 7,086 (83.6% reused) |

## Verification (`rustc`, `--test-threads=2`)

- `aero-physics`: **63/63 unit tests + 1/1 doc-test passed** (19 baseline + 25 in `tests_shapes.rs` covering every valid 3D shape pair vs GJK/EPA + symmetry/depths/normals and raycasts vs sampled SDF for all 8 shapes + 19 in `tests_more.rs` covering 1:100 mass ratios, restitution heights, conveyors, door motor, hinge/slider/ball limits & springs, fixed, distance, wheel, gear, mouse, breaking torque, layers/ignore groups, 10,000-tick random add/remove, mid-run snapshot/restore + 1,000 exact ticks, NaN/Inf refusal, query batches, compound mass, and partial-island sleep). Note: `pair_box_capsule_vs_gjk` caught a real `capsule_box` deepest-point bug, fixed in `collide_extra.rs`, and `door_hinge_motor_3d` confirmed self-collision ignores are needed on overlapping hinge pins.
- `aero-physics2d`: **39/39 unit tests + 1/1 doc-test passed** (8 baseline + 17 in `tests_shapes.rs` + 14 in `tests_more.rs`). Fixed 3 real bugs caught by the new tests (conveyor sign, hinge/slider motor-vs-limit ordering).
- `aero-mech`: **8/8 unit tests + 1/1 doc-test passed** (add/update/remove & writeback isolation, `ray(&RayAsk)` without `World`, parent detach & scale, `MeshSource` shapes 0/5/6 + unit-box fallback, `Walker` moving-platform carry, `hit`/`enter`/`leave` events & `Sky.gravity` & `gravity_scale`, save/load + 500 ticks exact `World::hash()`, hostile NaN/Inf raw word refusal & upright sleep).

## Remaining gaps and honest limits

- **3D 10,000 batched raycasts (< 1.5 ms target):** Currently **1.64–2.01 ms** on 6 threads. Next step: tighter BVH rebuilds or SIMD/SOA 4-wide node traversal.
- **3D ragdoll 2 m drop auto-sleep @4 s:** Improved dramatically from violent kicks (`max_v = 8.16`, peak `> 1,000 rad/s`) to `max_v = 0.0298..0.0496` (below 0.05 linear threshold), but angular velocity still sits at `max_w = 0.1761..0.3065 rad/s` (above 0.05), keeping `0/11 asleep @4s`.
- **3D bench pile density:** `examples/bench.rs` drops 25×25×8 spaced columns (`7,086` pairs when settled, `83.6%` reused); a denser laterally interlocking pile would have higher pair counts and may exceed 6 ms until `pair_cache` constraint prep is parallelized.
- **2D piled boxes:** `6.85 ms/tick` on 6 threads, `0/5,000` asleep (partial-island sleep and sleeping-body pinning have not been ported to 2D).
- **`aero-mech` single-edit fast path:** `0.0365 ms/tick` pure rest, `0.2058 ms/tick` when 1 unrelated `Place` changes per tick (just 0.0058 ms over 0.2 ms).
- **Rattle verification missing:** `.aero/sdk/rattle` is absent in this workspace; Rattle compatibility was followed by convention (`aero_math` trig/exp/pow, no `mul_add`, no `HashMap` order dependence, bounds checks, zero steady-state allocs) but not compiled or hash-checked with Rattle.
- **Concurrent workspace changes:** Sibling crates (`aero-anim`, `aero-fx`, `aero-draw`, `aero-game`, `aero-host`, `aero-math`, `aero-script`, `aero-shader`, `aero-world`, `apps/*`) were modified by other threads; only `aero-physics`, `aero-physics2d`, `aero-mech`, and `notes/physics.md` were touched here.
