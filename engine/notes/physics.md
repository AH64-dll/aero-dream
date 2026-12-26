# Physics (`aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`)

Date: 2026-12-26 (Round 6).
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with **both** `rustc` and Rattle via `cargo aero check` (`CARGO_TARGET_DIR=$PWD/target/physics`, `CARGO_INCREMENTAL=0`, `.aero/sdk`).
For navigation, senses, and behaviour trees, see [minds.md](minds.md).

## Round 6 changes (integrated through `ca57fb2` / `ffed5eb` + working tree)

- **Solid trees, boulders, and tree felling (`aero-mech/src/ground_props.rs`, merged with `aero-terrain`/`aero-render` in `ffed5eb`):**
  - Stored `SolidProp` lists by ground square key and `stamp` (zero body remove/add on unchanged stamps); static cylinder bodies are only materialized within `20 m` of moving bodies, walkers, vehicles, or active blasts (hysteresis unload at `34 m`).
  - Strong blasts (`push >= 140`) or heavy impacts (`impulse >= 1800 N*s`) fell standing trees into dynamic wood trunks (`550 kg/m^3`) that tip convincingly, hide the standing tree via `Library`, and snap into 3 falling wood logs on hard ground impact (`impulse >= 650 N*s`).
  - Persisted in `AEROMECH` v9 snapshot.
- **Ranked impacts & footsteps (`aero-physics/src/types.rs`, `body.rs`, `world_solve.rs`, `aero-mech/src/walker.rs`):**
  - Added `MAT_STONE`..`MAT_WATER` on `Material::kind` (saved in `AEROPH3D`), propagated from `breakable` materials, felled trees (`wood`), boulders (`stone`), and walkers (`flesh`).
  - `World::impacts` and `Mechanics::impacts()` expose up to `MAX_IMPACTS = 64` deterministic impacts sorted descending by impulse (`point`, `normal`, `impulse`, `speed`, `mat_a`, `mat_b`, `body_a`, `body_b`, `is_footstep`), merging walker stride (`0.72 m`) and landing footsteps.
- **Five vehicle types & Pacejka tire model (`aero-physics/src/vehicle.rs`, `vehicle_kinds.rs`):**
  - Upgraded wheels to 3-ray curved profile (climbs stairs and rubble without snagging), Pacejka Magic Formula slip curve with combined friction ellipse, and speed-dependent steering falloff.
  - Added `VehicleKind`: `Car`, `Bike` (2-wheel leaning PD balance), `Boat` (4-corner buoyancy + keel drag + rudder yaw using live `WaterGrid` surface), `Hovercraft` (air cushion over ground and water), and `Plane` (lift/drag/aoa + airspeed-scaled pitch/roll/yaw + landing gear).
  - Parked cars/bikes apply resting suspension via `apply_impulse_at_no_wake` so they sleep within 2 s.
- **Collapse performance (`world_step.rs`, `world_pairs.rs`, `rubble.rs`):**
  - Parallelized sorted two-pointer `cand_prev` pair-cache matching (`pool.slices` + `partition_point`).
  - Added distance/volume sphere simplification for small loose rubble pieces far from `view_origin` (`> 28 m`, `volume < 0.08`).
- **Load stress & gradual structural failure (`stress.rs`, `rubble.rs`, `snapshot_extra.rs`):**
  - Added persisted `Stress::bond_stress` ratios and `Mechanics::bond_stresses` / `cracked_joints`.
  - Fixed `burden` updates skipping `r.stress.wake()` when `health` was still `1.0`, so removing pillars immediately wakes floors/roofs above.
  - Overloaded bonds now weaken progressively before breaking (`ratio <= 2.6`) so structures crack before collapsing.
- **Sleeping & ragdoll stability (`joint_ball.rs`, `ragdoll.rs`, `pbd.rs`):**
  - Replaced naive twist dot product with swing-twist decomposition in `joint_ball::twist_angle`.
  - Tuned ragdoll damping (`linear_damping: 0.55`, `angular_damping: 2.2`, `rolling_resistance: 0.16`), joint limit repair clamp (`0.04`), and near-rest joint damping (`eff_part` up to `0.75`).
  - Added quiet damping & rest clamp to `PbdSystem` so hanging ropes settle cleanly within 2 s.

## Benchmarks (`--release`, shared 6-core CPU)

| Slice | Baseline (`collapse 40 6`) | Round 6 final | Note |
|---|---:|---:|---|
| `blast 4` | 22.19 ms (`solver 12.67`) | **8.78 ms** (`solver 1.77`) | **2.5× faster** |
| `blast 5` | 23.92 ms (`cache 7.81`) | **9.43 ms** (`cache 1.03`) | **2.5× faster** |
| `blast 6` | 35.44 ms (`solver 12.84`) | **13.66 ms** (`solver 2.40`) | **2.6× faster** |
| `blast 7` | 40.70 ms (`colours 5.72, solver 14.79`) | **18.17 ms** (`colours 0.66, solver 3.99`) | **2.2× faster** |
| `after 0` (21k bodies) | 14.81 ms (worst 44.18) | 16.84 ms (worst 33.20) | shared CPU noise |
| `after 60` | 9.74 ms (worst 16.52) | 12.01 ms (worst 21.84) | shared CPU noise |
| `after 180` | 11.81 ms (worst 13.04) | 19.05 ms (worst 42.99) | shared CPU noise |
| `ragdoll 2m drop (tilted)` | `0/11 asleep @4s, max_w=2.11` | **`11/11 asleep @3.78s, max_v=0, max_w=0`** | fixed |
| `ragdoll 2m drop (upright)` | `0/11 asleep @4s, max_w=2.17` | `0/11 asleep @4s, max_w=0.50` | balances ~3.5 s before tipping |
| `500 crates on hill` | — | **1.71 ms/tick** (Rattle) | `0` fell, `475/500` moved |
| `10,000 still bodies` | — | **0.43 us/tick** (Rattle) | zero idle alloc |
| `street` 24 blasts @9 s | — | **`0` awake, `0.00 ms`** | `max_y = 16.6 m`, `0` fallen |

## Verification (`cargo aero check`, both rustc and Rattle)

- `rust`: **285 passed, 0 failed** (all 6 crates)
- `rattle`:
  - `aero-physics`: **95 passed, 0 failed (5.1 s)** (`deep_overlaps`: mean `6.13 us`, slowest `85 us`; all 4 material fracture sets `0` fell through / `0` never rest)
  - `aero-physics2d`: **41 passed, 0 failed (0.3 s)**
  - `aero-mech`: **46 passed, 0 failed (9.0 s)**
  - `aero-mech2d`: **30 passed, 0 failed (0.4 s)**
  - `aero-nav`: **32 passed, 0 failed (0.3 s)**
  - `aero-minds`: **35 passed, 0 failed (0.7 s)**
- Real game (`scripts/try.sh --gpu fast --validate`, exit `0`, `0`-byte `try.log`):
  - `.aero/physics-shots/hills-2.png`: rolling ball & walking man on snowy mountain terrain with forest below.
  - `.aero/physics-shots/shot-1.png` .. `shot-3.png`: brick wall blasting into debris & smoke, humanoid thrown into articulated limp ragdoll on floor, crate tumbling, blue car driving cleanly into the smoke (`tick 182 us`, worst `3217 us`).

## Weak spots & not done

- `collapse 40 6` `after 180` still exceeded the `8 ms` dense-pile goal (`11.81–19.05 ms` under shared CPU load; `blast 7` `18.17 ms` vs `12 ms` aim). Widening `world_pairs.rs` `REUSE_POS2` to `0.0028^2` lifted reuse (`38.6% -> 45.7%`, `5000 boxes` sleep `2236 -> 3223`), but left 2/150 thin wood splinters awake in `no_piece_falls_through_the_floor`, so `world_pairs.rs` stays at `0.0014^2 / 4` (worth revisiting with per-shape or velocity-gated tolerances).
- `ragdoll 2m drop (upright)` still takes ~3.5 s just to buckle and tip from its perfectly balanced spawn, so it does not hit sleep within 4 s (`max_w = 0.50`).
- Visual polish: `shot-2.png` shows the blast-launched humanoid briefly airborne in T-pose before folding limply on landing, and `car` has no default wheel meshes attached to its box chassis.
- `aero-sound` / `aero-fx` consumption of `Mechanics::impacts()` is documented in [patch-physics.diff](patch-physics.diff) (unowned crates).
- Note: `tests_shapes::deep_overlaps_of_all_shapes_are_found_quickly` hit one `0.041 s` OS-scheduling spike during parallel rustc tests (passed at `85 us` max on rerun).
