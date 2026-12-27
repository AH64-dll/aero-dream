# Physics (`aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`)

Date: 2026-12-26 (Round 8).
Base commit: `0e9e526` (plus Round 8 edits in `aero-physics` and `aero-mech`).
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with **both** `rustc` and Rattle via `cargo aero check` (`CARGO_TARGET_DIR=$PWD/target/physics`, `env.sh`).
For navigation, senses, and behaviour trees, see [minds.md](minds.md).

## Round 8 changes

- **Towers & lintels collapse (`crates/aero-mech/src/rubble.rs`, `snapshot_extra.rs`):**
  - Fixed zombie support links: when a breakable entity is despawned/removed in `sync_rubble`, links pointing to it are pruned, upper stress wakes, burdens recompute, and `pending_breaks` runs `come_off`.
  - Tightened `find_ground` to require actual per-cell world-bound overlap (`grow(pad)`) instead of matching against the whole supporting entity's AABB.
  - Added `release_unstable` + `outside_convex_hull_xz`: ungrounded fixed slabs/walls whose loaded CoM lies `> 0.08 m` outside the convex hull of the actual bearing cells below them unlink and tip over with `tip_pivot` angular velocity, shattering further on ground impact.
  - Verified concrete cantilever statics: theoretical Euler-Bernoulli `L_crit = 2.72 m` (`h=0.6 m`, `rho=2200`, `holds=0.8 MPa`), measured `max_standing = 3.15 m`, `min_breaking = 3.65 m` (within `1.34×`).
- **Still-neighbour welding & sleep tuning (`crates/aero-physics/src/weld.rs`, `world.rs`, `world_step.rs`, `world_pairs.rs`, `sap_grid.rs`, `solver_wide.rs`, `snapshot.rs`, `types.rs`):**
  - Added deterministic still-neighbour welding (`WELD_STILL_TICKS = 20`, `WELD_MAX_MEMBERS = 32`, `WELD_BREAK_SPEED = 0.6 m/s`), `World::weld_stats() -> (clusters, bodies)`, and `StepTimings::weld_clusters / welded_bodies`.
  - Internal pairs within the same cluster are culled in `sap_grid::PairFilter` and `pair_allowed`; redundant inter-cluster manifolds are capped (`<= 2` dynamic-dynamic, `<= 4` static-dynamic) so dense piles never overflow the 24-colour solver.
  - Fixed cluster-to-individual effective-mass leak in `prev_cons` by clearing `pair_poses[pi].con_slot = u32::MAX` for welded pairs, guarding `prev_cons_ref[s][0].(a, b) == (a, b)`, and restoring `c.a = a; c.b = b` in `snapshot.rs` (kept lead's `aero_math::check` and `save_world(..., out)` API; bumped `AEROPH3D` to v5 with `still_ticks` and `weld_clusters`).
  - Tightened `vel_fast` / `skip_quiet` thresholds from `0.10 / 0.20` to `0.05 m/s / 0.10 rad/s` so resting stacks settle cleanly to sleep (`4972/5000 @4s`).
  - Updated `FIXED_HASH_3D` in `tests_truth.rs` to `0x5301_e61f_b97b_8456` (identical across 1, 2, and 6 threads).
- **Water with rubble & cars (`crates/aero-mech/src/water.rs`, `extras.rs`, `snapshot_extra.rs`):**
  - `find_bed` now includes settled sinking dynamic bodies (`mass / volume > water_density * 1.05`, asleep or `v^2 < 0.04`) so heavy stone/brick rubble piles dam water while floating debris does not.
  - Added `VehicleSlot::flood` (`0..1`, persisted in `snapshot_extra.rs`) so cars have trapped-air buoyancy (`1 + (1 - flood) * 2.4`) and float briefly before filling over `3.5 s` and sinking.
- **Cloth & ropes (`crates/aero-physics/src/pbd.rs`, `crates/aero-mech/src/deform.rs`):**
  - Added `PbdSystem::step_with_capsules` so walkers push and part curtains/ropes; added lateral wind flutter and `total_rope_length`.
  - Added two-way tether coupling in `deform.rs` so dynamic bodies (e.g., tyre on a rope) swing within the rope's length instead of falling through.
  - Added `pin_top == 2` flag-hoist pinning in `deform.rs`; exact schema range patch saved in [patch-physics.diff](patch-physics.diff).
- **Tests (`crates/aero-mech/src/tests_round8.rs`):**
  - Added cantilever statics, lintel tip+shatter, 3-story tower cascade, car float+sink & rubble dam, flag/curtain+walker/tyre-on-rope, `hundred_things` (30 blasts / 2,000 crates / 40 barrels / 20 ragdolls / 10 cars), and welded-pile 1t/2t/6t + mid-run save/load determinism.

## Measurements (before vs after Round 8)

| Case | Before (Round 7 baseline) | After (Round 8) | Note |
|---|---:|---:|---|
| `5000 boxes (6t)` falling | 3.50 ms | **2.60 ms** | -25.7% |
| `5000 boxes (6t)` awake_pile | 6.33 ms | **2.23 ms** | -64.8% (`weld 4871/254`, `pairs 3800`) |
| `5000 boxes (1t)` awake_pile | 9.91 ms | **4.18 ms** | -57.8% |
| `5000 boxes (2t)` awake_pile | 7.26 ms | **2.97 ms** | -59.1% |
| `5000 boxes` sleep @4s (1t/2t/6t) | 3607/5000 | **4972/5000** | Target >= 4960 |
| `dense_pile (6t)` (5,000 interlocked) | 9.59 ms | **7.45 ms** | -22.3% (`weld 4547/144`, `bp 0.67 cache 1.78 np 1.33 col 0.28 slv 2.85`) |
| `10000 raycasts (6t)` | 3.44 ms | **2.99 ms** | -13.1% |
| `1000 ragdolls (11000 bodies, 6t)` | 14.07 ms | **8.30 ms** | -41.0% (asleep `0.0104 ms`) |
| `hundred_things (6t)` (rustc) | — | **mean 3.14 ms, worst 5.61 ms** | Target < 8 mean / < 16 worst |
| `hundred_things (6t)` (Rattle) | — | **mean 7.72 ms, worst 13.15 ms** | Target < 8 mean / < 16 worst |
| `street` 24 blasts (`tests_round5`) | 0 awake @7s | **0 awake @7s** | `max_y=12.2 m, 0 fallen` |
| `collapse 40 6` `after 0` (busy CPU, load >10) | 19.38 ms | 16.73 ms | `13856 -> 11987` moving; quiet-CPU 5× repeat pending |

Note: `collapse 40 6` ran while the shared 6-core host had load average `10–15` from parallel helper builds (`after 60..180` jumped to `20–66 ms` due to contention, whereas `bench` ran during a quieter window).

## Pictures (new `target/physics/release/aero-run`, commit `0e9e526` + Round 8 edits)

- `.aero/physics-shots/round8-door-0.5s.png` — lintel physically tipping off right pier (baseline floated horizontally).
- `.aero/physics-shots/round8-door-3.5s.png` — lintel resting diagonally after slamming down and shattering bottom end.
- `.aero/physics-shots/round8-tower-ball-4s.png` — wrecking ball brings down all 3 stories, shearing slabs and bursting red bricks.
- `.aero/physics-shots/round8-tower-bomb-4s.png` — removing `f0_l` cascades through `f0_s`, `f1_l`, `f1_s`, `f2_l`, `f2_s`.

## Verification

- `cargo aero check aero-physics aero-mech`:
  - `rust`: **154 passed, 0 failed**
  - `rattle`: `aero-physics` **95 passed, 0 failed (5.4 s)**, `aero-mech` **57 passed, 0 failed (12.8 s)**
- Fuzz (`scripts/fuzz_live.py`, seeds `1001..1010` × `street`, `shapes`, `tank`, `figures`, `fast`):
  - New rustc `target/physics/release/aero-run` (200 rounds): **40/40 alive**, 0 panics/VUIDs/overflows.
  - Pre-built Rattle `.aero/bin/aero-run` (100 rounds): **40/40 alive**, 0 panics/VUIDs/overflows.
- Real game (`scripts/try.sh` on `fast` with `target/physics/release/aero-run`): `exit 0` on `door`, `tower`, `tower_bomb`, and `street_test`.
- Determinism: exact match across `1`, `2`, and `6` threads and after mid-run save/load (`tests_round7`, `tests_round8::weld_cluster_save_load_and_thread_determinism`, `tests::save_load_and_500_ticks_exact_world_hash`, `tests_water`).

## Weak spots & unowned patches

- **`aero-app`/`aero-render` do not render `Cloth` or `Rope` components yet** (no callers of `cloth_points` / `rope_points` outside `aero-mech`), so cloth/rope were verified via simulation tests rather than screenshots.
- `Cloth::pin_top` range in unowned `crates/aero-script/src/components/mech.rs` is capped at `0.0..=1.0`; patch for `0.0..=2.0` (flag hoist pinning) is in [patch-physics.diff](patch-physics.diff). Rotated flags with `pin_top=1` work without the patch.
- `.aero/bin/aero-run` was not rebuilt (lead owns `.aero/bin`); Rattle fuzz ran against the existing binary while Rattle library tests ran against our edits via `cargo aero check`.
- `collapse 40 6` `after 60..180` was only measured under heavy shared CPU load (`load 10–15`); re-run 5× alternating on a quiet host for a clean comparison.
- `dense_pile(6t)` still spends `1.78 ms` in `cache` (cluster-pair dedup sorting) and `2.85 ms` in `solve`; widening `PARALLEL_COLORS` (24 -> 31 free bits) and reusing cached cluster constraints are the next levers.

## Round 9 & 10 updates (2026-12-26)

Merged Round 9 (`a864494`) plus Round 10 edits (uncommitted on `agents` branch):

- **Cloth, ropes, soft bodies & materials (Round 9):**
  - Rendered via `crates/aero-render/src/soft.rs`, wired via `crates/aero-app/src/soft.rs` (`flag`, `curtain`, `cape`, `sail`, `net`, `tablecloth`, `banner`, `bridge`, `lamp`, `crane`, `grapple`, `chain`, `tear`, `soft`).
  - `Softs::refresh_materials` called after `kept.refresh` in `crates/aero-render/src/draw.rs` fixes descriptor reuse when `Textures::rebuild_image` upgrades textures mid-frame (live `burn_banner` charring and clean PBR textiles).
  - `crates/aero-app/src/soft.rs` persists `pending_props` in a `PROP0001` trailer wired into `Physics::save_to`/`load` (`pending_props_roundtrip_and_compat` test added).
- **Walls, concrete houses & progressive tower collapse (Round 10):**
  - `crates/aero-mech/src/rubble_blast.rs`: Hopkinson-Cranz scaled blast decay (`s = (power/30)^(1/3)`, `push * 1.35 / (d * (0.75 + 0.25 * d/s))`), matching `reach()`, smooth velocity saturation (`soft_max * raw / (raw + 11)`), per-piece speed/direction spread, stair-stepped brick mortar clustering (`0.52` vs `1.08..1.80`, core `crush_r = 1.75 * s` -> `0.40`, corners `1.45×`), stone interior `conf_gain = 2.1`, mid-span roof cracks (`0.48`), thin-stone running cracks (`0.48`).
  - `crates/aero-mech/src/rubble.rs`: loose brick cluster breakup on impact (`crack_k = 0.95`), slender unbraced chimney tipping in `release_unstable`, stronger rebar slab hang hints (`cells >= 4`, `1.6 m`, `2.2× / 1.4× wt`), `MAX_NEW_BODIES_PER_TICK = 180` + defer `next` in `come_off` so vertical collapse cascades one floor per tick.
  - `crates/aero-mech/src/tests_round10.rs`: verifies brick clustering/speed spread, concrete roof/wall fracture, 10-floor side-tipping cascade (`dropped_slabs=10/10`, `mean_x=-1.32`, `first_drop=[0..9]`), and 12-house save/determinism.
  - `crates/aero-mech/src/tests_game.rs`: updated `a_house_stands_until_a_blast_takes_its_walls` roof check from `distance((0,3.1,0)) < 3.5` (matched pieces resting on ground at `y=0.1`) to `y > 1.5` (verified `min=0.10 med=0.10 max=0.39 up>1.5=0`).
- **Snapshot & solver speed:**
  - `crates/aero-mech/src/snapshot.rs` (`VERSION = 11`) and `snapshot_extra.rs`: bit-packed `stands`/`grounded`, skipped zero `burden`/non-metal `bend`/calm `stress.way`/`left`, bulk LE `f32` slices, pre-reserved buffers; removed unsound raw cast of non-`repr(C)` `Six`.
  - `crates/aero-physics/src/snapshot.rs`: pre-reserved `save_world` capacity.
  - `crates/aero-physics/src/world_step.rs`: enabled `skip_quiet` during velocity/relax loops on `tight_balls`.

### Round 9 & 10 measurements (note: shared host load 5.4–19.5 during runs)

| Case | Before | After | Note |
|---|---:|---:|---|
| `60 flags (24x16) + 100 ropes` (6t) | — | **1.14 ms** (in-game `bench60`) | Rattle dev: `1.71 ms` best / `1.90 ms` mean |
| `hundred_things (6t)` rustc `--release` | 3.14 ms | **3.09 ms** (worst 5.58) | `own 0.67 phys 2.42 (bp 0.19 ca 0.17 np 0.35 col 0.06 slv 1.45)` |
| `hundred_things (6t)` Rattle `cargo aero check` (dev!) | 7.72 ms | **10.84 ms** (worse, load 5–13) | `own 2.03 phys 8.81 (bp 0.45 ca 0.84 np 0.97 col 0.26 slv 5.53)`; `aero check` compiles Rattle with `release: false` |
| `12 houses save @t=20` | 5.60 ms | **4.00 ms** (`3.75 MB`) | Rattle dev: `5.39 ms` (`3.98 MB`); noisy host |
| `collapse 12 6` blast 0..7 (load 10–15) | 13 ms (quiet) | 4.40–50.30 ms (noisy) | **Needs quiet re-measurement** (host contended by `land`/`people`/lead) |
| `collapse 40 6` after 0 (load 10–15) | 16.73 ms | 53.49 ms (noisy) | **Needs quiet 5× alternating re-measurement** |
| `street_base` steady tick (`fast` / `integrated`) | — | **3.11–6.40 ms** | `exit 0`, 0 VUIDs; worst spikes 124–307 ms under load 12–18 (`minds` also spiked 700×) |

### Verification & pictures

- `cargo aero check aero-physics aero-mech aero-physics2d aero-mech2d`:
  - `rust`: **235 passed, 0 failed**
  - `rattle`: `aero-physics` **96/96**, `aero-mech` **64/64**, `aero-physics2d` **41/41**, `aero-mech2d` **30/30**
- `cargo test --release -p aero-app`: **30 passed, 0 failed** (incl. `whoever_fell_gets_up_by_itself`, `hands_lie_on_a_wall...`, `cloth_goes_on_the_same...`, `pending_props_roundtrip_and_compat`).
- `scripts/try.sh` with `--validate`: `exit 0`, 0 Vulkan VUIDs on `showcase` (`fast` + `integrated`), `street_base` (`fast` + `integrated`), `bench60` (`fast`), `tower10` (`fast`).
- Best pictures (`.aero/physics-shots/`):
  - Cloth/rope/soft: `r9-showcase-final.png`, `r9-burn-final.png`, `r9-props-final.png`, `r9-bench60.png`.
  - Ruins/collapse: `r10-v3-0.6s.png`, `r10-v3-12.6s.png`, `r10-v4-12.6s.png`, `r10-tower-1s.png`, `r10-tower-2.5s.png`, `r10-tower-4.5s.png`.

### Weak spots & Rattle findings

- Quiet-host (`load < 2`) measurements still needed for `collapse 12 6`, `collapse 40 6` (5× alternating), and `street` worst tick `< 8 ms` (shared host stayed at load 5–19).
- `cargo aero check` runs Rattle in `release: false` (`-dev`, no `-O3`, no `--whole-program`), so comparing it to `rustc --release` inflates the apparent ratio (`3.5×` across all phases: `ca` 4.9×, `col` 4.3×, `slv` 3.8×, `own` 3.0×). Add a `--release` Rattle benchmark (`aero build --release`, `-O3 --whole-program`) to measure real Rattle speed.
- GPU `soft` zone ms is not surfaced by `builder -- perf` when `--hidden` runs without the frame-cost string populated.
- Mottled dark camo pattern on broken concrete faces originates from `broken_looks.rs` (owned by `ruins`).

## Cars, as they are now (27 December 2026)

- `car.throttle` goes from -1 to 1. Against the way it rolls it is the brake, and once the car stands the gear changes. `steer=1` is to the right for every kind (a plane used to yaw one way and roll the other).
- Tyres push at 0.6 of the way from the ground up to the middle (`LOW` in `vehicle.rs`). A body of one density has its weight too high, and with a grip of 2.2 it rolled over in every fast bend.
- `wheel number=0..3` on a child of the car is put where the wheel that carries it is, each tick, by `Mechanics::place_wheels`: spring, steering, rolling. The command `wheels CAR [SHAPE]` makes all of them, scaled to `wheel_radius`; a wheel's shape has a radius of 0.4 around X.
- `mover` on something with `car` drives it: `drive` in `aero-app/src/mover.rs`. The camera turns with the car unless somebody looked around in the last second. A plane: sprint and crouch are the throttle, forwards and back the nose.

## Places

`Place` is in the space of its parent. Whoever asks where something is in the world calls `aero_script::placed(world, index)`. `row_of::<Place>` alone was wrong for a flag on a pole, eyes on a head, and the terrain around a camera that sits on a player.
