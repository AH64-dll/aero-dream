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
