# Physics (`aero-physics` and `aero-physics2d`)

Date: 2026-12-25.
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), 22 GiB RAM, x86-64-v3, Linux.
Built and tested with `rustc` (target-cpu=x86-64-v3) and the workspace Rattle compiler (`.aero/sdk/rattle`).

## Design choices

- **Data layout:** Structure-of-arrays (`BodyStore` / `BodyStore2D`) with generation-checked handles (`BodyId`, `ShapeId`, `JointId` and 2D equivalents). Hot simulation vectors are reused with `clear()` so settled steps do not allocate.
- **Solver:** Sub-stepped TGS soft contact solver (`sub_steps = 4`, `contact_hertz = 60.0`, `contact_damping = 2.0`, `slop = 0.002 m`) with symmetric alternating colour sweeps (2 passes per substep) plus a zero-bias relax pass and velocity-threshold restitution pass.
- **Wide SIMD & determinism:** Constraints are grouped per manifold (`WideManifold8`, up to 4 points per lane in 3D) and deterministically graph-coloured (`PARALLEL_COLORS = 24` in 3D, `12` in 2D, plus scalar overflow). Parallel batches write disjoint dynamic bodies, all trig/exp/pow calls come from `aero_math`, no `HashMap` or `mul_add` is used, and events/pairs are canonically sorted. Both compilers produce bit-identical hashes:
  - `FIXED_HASH_3D = 0xec53_c850_e76c_e8d3` (1,000 steps; 1, 2, and 6 threads; rustc and Rattle).
  - `FIXED_HASH_2D = 0x2669_1a5f_f6e2_a99b` (1,000 steps; 1, 2, and 6 threads; rustc and Rattle).
- **Narrowphase & shapes (3D):** Analytic sphere/box/capsule pairs, SAT box-box with stack-allocated Sutherland-Hodgman clipping (`PolyBuf`), GJK/EPA + hull face clipping for general convex shapes, 3D Quickhull with half-space clipping, `TriMesh` BVH with internal-edge normal clamping, `HeightField` grid traversal with seam smoothing, `Compound` shapes with parallel-axis mass properties, and conservative-advancement CCD (`gjk_cast` + `shape_cast_against`).
- **Narrowphase & shapes (2D):** Native compact 2D engine with `Circle`, `Capsule`, `Polygon` (Andrew monotone chain), `Segment`, `Chain` with ghost-vertex Voronoi normal clamping, `OneWayPlatform` approach-side filtering, and `Compound`.
- **High-level systems (3D):** `CharacterController` (stairs, slopes, ground snap, moving platforms, dynamic push, crouch headroom check, swim hook), `Vehicle` (raycast suspension, anti-roll bars, simplified Pacejka lateral/longitudinal grip, engine torque curve, auto/manual gearbox), `Ragdoll` builder (11-bone humanoid template, self-ignore group), `PbdSystem` (XPBD ropes & cloth with wind, pinning, tearing, world collision), `apply_buoyancy`, `apply_explosion` (linear/inverse-square + occlusion raycast), `fracture_voronoi` (momentum-conserving convex shard clipping), and `SoftBody` (XPBD tetrahedral mesh).
- **Snapshots:** Magic header, version, strict count/size bounds, finite float checks, shape/body/joint index validation, and FNV-64 checksum. Failed restores leave the world untouched and never panic.

## Rattle notes (`symptom -> fix`)

- `this is mutably borrowed while it is already borrowed` (`snapshot.rs`, passing two closures capturing `&mut w`/`&mut r` into `write_params`/`read_params`) -> collect joint params into reusable `Vec<f32>`/`Vec<bool>` buffers before writing/reading.
- `can't move from behind a reference` (`match (sa.shape, sb.shape)` on `Option<Shape>`) -> match `(sa.shape.as_ref(), sb.shape.as_ref())`.
- `the field ground_body of WheelState doesn't implement Default` -> implement `Default` returning `BodyId::INVALID` (and same for `BodyId2D`).

## Benchmarks (opt-level=3, target-cpu=x86-64-v3, 60 Hz)

Note: Three other agents share this machine, so timings carry some background variance.

| Benchmark | 1 thread | 2 threads | 6 threads | Notes |
|---|---:|---:|---:|---|
| 3D 5,000 boxes, falling | 17.41 ms/tick | 12.19 ms/tick | 8.76 ms/tick | best earlier run: 7.56 ms on 6t |
| 3D 5,000 boxes, piled (3 s) | 22.72 ms/tick | 16.13 ms/tick | 13.88 ms/tick | 0/5,000 asleep (best earlier: 10.22 ms) |
| 3D 10,000 batched raycasts | — | — | 6.31 ms | 10,000 hits (best earlier: 4.88 ms) |
| 3D 1,000 ragdolls (11,000 bodies) | — | — | 20.93 ms awake / 0.0278 ms asleep | asleep measured after `sleep_body` |
| 2D 5,000 boxes, falling | 5.44 ms/tick | — | 3.26 ms/tick | 6t earlier run |
| 2D 5,000 boxes, piled (3 s) | 10.08 ms/tick | — | 7.32 ms/tick | 0/5,000 asleep |
| 2D 10,000 batched raycasts | — | — | 8.12 ms | 6t earlier run |

## Verification

- `aero-physics` (`rustc` opt-level=2: **19/19 passed**, 2.22 s; `Rattle`: **19/19 passed**, 7.2 s): friction angle hold/slide, energy bound, momentum conservation, 200 m/s bullet vs 1 cm wall, TriMesh & HeightField smooth seams, 15-box stack (60 s), 20-row pyramid (60 s), card house, 1,000 random scenes, joints & breaking force, sensors/events/conveyor, queries & parallel batches, character stairs/crouch ceiling block, vehicle drive, ragdoll settle, cloth wind/pin/tear, buoyancy float, explosion, Voronoi fracture mass conservation, soft body landing, hostile inputs & 500-case snapshot fuzz, zero-alloc settled step capacity check, 1,000-step 1/2/6-thread determinism & fixed cross-compiler hash.
- `aero-physics2d` (`rustc` opt-level=2: **8/8 passed**, 0.03 s; `Rattle`: **8/8 passed**, 1.6 s): smooth chain without ghost bumps, one-way platform pass-up/land, platformer coyote time & jump buffer, slope friction, 2D bullet vs 1 cm wall, 10-box stack, 200 random scenes + 300-case snapshot fuzz, 1,000-step 1/2/6-thread determinism & fixed cross-compiler hash.

## Known gaps and honest limits

- **5,000 piled boxes target (< 6 ms/tick on 6t):** Currently **10.22–13.88 ms/tick** on 6 threads because (a) the entire 25×25×8 pile merges into one union-find island so 1–2 jittering top boxes keep all 5,000 boxes awake (`0/5,000` asleep at tick 180–420; by contrast a 32-box 2-layer pile sleeps 32/32 in 60 ticks), and (b) broadphase sorting, cache merging, constraint prep, graph colouring, and tree updates are still single-threaded. Next step: island splitting by velocity threshold and parallel constraint prep / broadphase sort.
- **Ragdoll auto-sleep:** Resting ragdolls still retain ~0.3 rad/s joint spin after 6 s from ball-limit corrections (`sleep_body` was used to time the asleep fast path of `0.0278 ms/tick`). Needs stronger angular joint friction / Baumgarte softening or position-level limit projection.
- **Style limits:** Several core files exceed the ~500-line guideline (`world.rs` 1,212 lines, `collide.rs` 841, `joint.rs` 679, `queries.rs` 646, `aero-physics2d/src/world.rs` 635) and a handful of lines exceed 110 chars. Splitting `world.rs` and wrapping long lines is straightforward follow-up cleanup.
- **Feature depth:** `SoftBody` uses vertex-level `closest_point` (no continuous triangle self-collision). `aero-physics2d` uses coarse+bisect `shape_cast` rather than analytic 2D GJK raycast and solves individual contact points rather than 2-point wide manifolds.
- **Workspace check:** `cargo aero check` hit a missing `Cargo.toml` in sibling `tools/vkgen` (owned by another agent), so `rustc` was run directly alongside `./target/release/aero rattle aero-physics aero-physics2d`.
