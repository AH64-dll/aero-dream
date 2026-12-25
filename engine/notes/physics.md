# Physics (`aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`)

Date: 2026-12-25.
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with `rustc` (`CARGO_TARGET_DIR=$PWD/target/physics`, `target-cpu=x86-64-v3`; deleted after verification).
Note: `.aero/sdk/rattle` is absent in this workspace, so Rattle compilation and cross-compiler hash checks were **not** run.
For navigation, senses, and behaviour trees, see [minds.md](minds.md).

## Round 3 design changes

- **3D ragdoll rest & sleep (root-cause fixes, default sleep thresholds kept):**
  1. `joint_solve.rs`: removed unconditional `0.85` per-substep relative angular damping (which froze limbs in midair at 240x/s); `JointKind::Ball` now uses a zero-bias velocity solve plus `h`-scaled viscous damping `damp_k = (12.0 * h).min(0.2)`.
  2. `joint_ball.rs` + `world_step.rs`: replaced Ball Baumgarte bias (which pumped energy against floor contacts) with pure positional `project_ball_positions` (`slop = 0.003`, fraction `0.2`, soft cone/twist `0.15` clamped `0.08`) before `relax`, plus 4 interleaved `relax_ball_joints` passes with `solve_all_contacts` (`relax_damp = (8.0 * h).min(0.06)`, ending on contacts, `reg = inv_m_sum * 0.008 + 1e-6`).
  3. `ragdoll.rs`: clamped bone principal inertia anisotropy to `4:1` (`cap_inv = min_inv * 4.0`) to suppress thin-capsule spin amplification.
  4. `world_solve.rs`: fixed rolling resistance from `sqrt(ra * rb)` (`0.0` against default floor `0.0`) to `fmax(ra, rb)` scaled by `sub_steps as f32`.
- **3D batched rays (`ray_bvh.rs`):** `raycast_batch` builds an on-demand cache-friendly 32-byte DFS-ordered 8-bin SAH BVH when `is_default_filter && rays.len() >= 1024 && bodies.len() >= 64`, with inlined `Box` (`inv_r`) and `Sphere` leaves.
- **3D inertia sync determinism (`world_step.rs`):** `update_world_inertia(i)` now runs post-integration (after `unpin_asleep()`) for awake dynamic bodies so between-step impulses (`Car`, buoyancy) match `save`/`restore` bit-for-bit.
- **2D sleeping, pinning & broadphase (`aero-physics2d`):** ported partial-island sleeping and sleeping-body pinning, deduplicated active-active pair emission (`!other_act || bi < other`), exposed `pub PlatformerController2D::{last_plat_pos, last_plat_angle}` for snapshots, and added a 10-layer 5,000-box pile (`500 x 10`) alongside the `100 x 50` collapsing cliff in `examples/bench.rs`.
- **`aero-mech` Part B components & fast rest path:** exported via `mech_schemas()` — `JointLink` (fixed, hinge w/ motor & limits, slider, ball, rope, spring), `Door`, `Lift`, `Car`, `Water` (buoyancy), `RagdollRig` (from animated pose + velocity), `Cloth`, `Rope` (readable points), `HitSweep` (shape sweep emitting each target once with place + direction via `SweepReport`/events), and `Breakable`. Added `place_cache.rs` to keep 100 edited `Place`s/tick under 0.2 ms and snapshot v3 (`snapshot_extra.rs`).
- **`aero-mech2d` (new flat-world XY bridge):** mirrors `Body` and `Walker` on `aero-physics2d`. Activates automatically when a world has `FlatWorld { enabled: 1 }` (typically on entity `"sky"`) OR an entity named `"sky"` carrying `Camera { flat > 0.0 }`, or via `Mechanics2D::always_flat()`. Exports `mech2d_schemas()`: `FlatWorld`, `OneWayPlatform`, `TileMap2D` (smooth chains), `Ladder`, `Conveyor2D`, `JointLink2D`, `WalkerExtra2D` (jump buffering + coyote time). Snapshot persists `last_plat_pos` and `last_plat_angle`.
- **Determinism hashes (1, 2, and 6 threads bit-identical under `rustc`):**
  - `FIXED_HASH_3D = 0x13b1_3d79_5e77_2b5b` (updated from round-2 `0x32fe_3032_5927_44e1`).
  - `FIXED_HASH_2D = 0x7ccc_8dff_01ce_e510` (updated from round-2 `0x2669_1a5f_f6e2_a99b`).
- **File & line hygiene:** 0 files > 500 lines across all 6 crates. 0 lines > 110 chars in `aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`, `aero-minds`. (22 pre-existing lines > 110 chars remain in untouched `aero-nav` files.)

## Benchmarks (`--release`, `target-cpu=x86-64-v3`, 60 Hz)

Final measurements ran under heavy sibling-agent CPU contention (`load average: 9.42–11.07`; earlier runs `23–27`). Calm round-2 baselines are shown in the Notes column for context.

| Benchmark | 1 thread | 2 threads | 6 threads | Target / Notes |
|---|---:|---:|---:|---|
| 3D 5,000 boxes, falling | 8.98 ms | 9.37 ms | 26.66 ms | calm round-2: 3.28 ms |
| 3D 5,000 boxes, awake pile | 14.98 ms | 13.30 ms | 10.30 ms | 4,992/5,000 asleep @4s; calm round-2: 4.20 ms |
| 3D dense interlocked pile (5,000 boxes, 180t settle) | — | — | 17.07 ms | < 6 ms; earlier @load 23.3: 13.52 ms (32,371 pairs, 47.5% reused) |
| 3D 10,000 batched raycasts (`RayBvh`) | — | — | 3.46 ms | < 1.5 ms; 10,000 hits; earlier @load 23.3: 3.04 ms (down from 11.41 ms @26.7; calm pre-BVH: 2.01 ms) |
| 3D 1,000 ragdolls (11,000 bodies) | — | — | 61.24 ms awake / **0.0321 ms** asleep | calm round-2: 12.09 / 0.0252 ms |
| 3D ragdoll 2 m drop (`face_down` / `side`) | — | — | **11/11 @2.18 s / @3.00 s** | <= 4.0 s target met, default thresholds |
| 3D ragdoll 2 m drop (`tilted` / `upright`) | — | — | 0/11 @4.0 s (5.98 s / 5.78 s) | `tilted` @4 s: `mv=0.0508, mw=0.0452`; all 4 reach `0.0000/0.0000` |
| 2D 5,000 boxes, `100x50` cliff (fall / piled) | 5.83 / 12.20 ms | — | 2.78 / 7.21 ms | 4/5,000 asleep (5.17 ms piled on earlier run) |
| 2D 5,000 boxes, `500x10` pile (sleeping) | **0.13 ms** | — | **0.12 ms** | < 3 ms; **4,998/5,000 asleep** |
| 2D 5,000 boxes, `500x10` pile (awake) | — | — | 3.77 ms | `enable_sleeping: false` under load 11.1 |
| 2D 10,000 batched raycasts | — | — | **0.78 ms** | < 1.5 ms; 0.70 ms earlier (calm round-2: 0.40 ms) |
| `aero-mech` 10,000 rest (no edits) | — | — | **0.0572 ms/tick** | < 0.2 ms (calm round-2: 0.0365 ms) |
| `aero-mech` 10,000 rest (1 unrelated `Place`) | — | — | **0.1544 ms/tick** | < 0.2 ms (calm round-2: 0.2058 ms) |
| `aero-mech` 10,000 rest (100 `Place` edits/tick) | — | — | **0.1494 ms/tick** | < 0.2 ms |
| `aero-minds` 1,000 walkers | 0.402 ms/tick | — | **0.201 ms/tick** | < 2 ms |

### 3D phase timing breakdown (6 threads, load 9.4–11.1)

| Phase | total | bp | cache | np | color | solve | tree | pairs (% reused) |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `awake_pile` (6t) | 10.30 ms | 0.92 | 1.42 | 1.04 | 0.65 | 5.94 | 0.16 | 7,086 (83.6% reused) |
| `dense_pile` (6t) | 17.07 ms | 1.67 | 5.04 | 2.88 | 1.34 | 5.82 | 0.16 | 32,371 (47.5% reused) |

## Verification (`rustc`, `--test-threads=2`)

All 6 target crates pass (**209/209 unit tests + 6/6 doc-tests**), including save/load + 500 ticks exact `World::hash()` and thread-count bit identity:

- `aero-physics`: **63/63 + 1 doc**
- `aero-physics2d`: **39/39 + 1 doc**
- `aero-mech`: **20/20 + 1 doc**
- `aero-mech2d`: **28/28 + 1 doc**
- `aero-nav`: **31/31 + 1 doc**
- `aero-minds`: **28/28 + 1 doc**

`cargo test --offline --workspace --no-fail-fast` ran our 6 crates cleanly, then failed to compile sibling crate `aero-paint` (`crates/aero-paint/src/gen.rs:130`, `E0277`: `*mut f32` and `*mut u8` not `Sync` inside `pool.run` closure; not touched). Warnings were also seen in `aero-assets` (`unused_parens`) and `aero-sound` (`unused_imports`).

## Weak spots and honest limits

- **Contended benchmarks need calm re-timing:** Final runs executed at load 9.4–11.1 (earlier 23–27), inflating 6-thread timings over calm baselines.
  - 3D `raycast_batch` (`RayBvh`): 3.04–3.46 ms contended (down ~3.7x from 11.41 ms @load 26.7), needs a calm run to confirm < 1.5 ms.
  - 3D `dense_pile` (32,371 pairs, 47.5% reused): 13.52–17.07 ms contended; `cache` (5.04 ms) and `solve` (5.82 ms) dominate and still need calm re-measurement plus parallel constraint prep / tighter warm-start reuse.
  - 2D `500x10` awake pile: 3.77 ms contended (vs 0.12 ms sleeping with 4,998/5,000 asleep); `100x50` 47.5 m collapsing cliff stays mostly awake (7.21 ms, 4/5,000 asleep).
- **Ragdoll `upright` and `tilted` drops exceed 4.0 s:** `face_down` (2.18 s) and `side` (3.00 s) meet <= 4 s with default thresholds, whereas `upright` balances on its legs until ~3.6 s (sleeps 5.78 s) and `tilted` reaches `mv=0.0508, mw=0.0452` at 4.0 s (sleeps 5.98 s). All 4 settle completely to `0.0000 / 0.0000`.
- **Rattle missing:** `.aero/sdk/rattle` is absent, so no Rattle build or cross-compiler hash verification ran.
- **Unchecked edge cases:** `aero-minds` voxelizes static `Body` AABBs (not `TriMesh`/`HeightField` triangles yet); `aero-nav` retains 22 pre-existing lines > 110 chars.

## Exact patches wanted in other crates

1. **`crates/aero-app/src/physics.rs` and `crates/aero-app/src/run.rs:48`:**
   - Register `aero_mech2d::mech2d_schemas()` and `aero_minds::minds_schemas()` alongside `engine_schemas()` when initializing worlds.
   - Guard `Physics::step` in `crates/aero-app/src/physics.rs:15` to skip 3D stepping when `aero_mech2d::is_flat_world(world)` is true.
   - In `crates/aero-app/src/run.rs:48`, add `System` wrappers for `aero_mech2d::Mechanics2D::new()` and `aero_minds::Minds::new()` (wiring `Minds::set_ray_occluder` to `Mechanics::ray` / `Mechanics2D::ray` for mesh/dynamic LOS occlusion).
2. **`crates/aero-world/src/table.rs:17` (optional perf):** add a per-table dirty-row `Vec<u32>` cleared each tick to eliminate the linear 10k scan in `aero-mech/src/place_cache.rs`.
3. **`crates/aero-world/src/snapshot.rs:43-48` (optional):** persist `table.version` on `World::save()`/`load()` so loaded worlds avoid one redundant resync tick.
4. **`crates/aero-paint/src/gen.rs:130` (sibling crate, reported only):** fix `E0277` (`*mut f32`/`*mut u8` not `Sync` in `pool.run`) so `cargo test --offline --workspace` compiles cleanly (note: `SendPtr`/`SendPtrU8` wrappers exist at lines 221–237; the failure was observed during the workspace test run and may already be in flux by another thread).
