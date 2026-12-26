# Physics (`aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`)

Date: 2026-12-26 (Round 7).
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with **both** `rustc` and Rattle via `cargo aero check` (`CARGO_TARGET_DIR=$PWD/target/physics`, `CARGO_INCREMENTAL=0`, `.aero/sdk`).
For navigation, senses, and behaviour trees, see [minds.md](minds.md).

## Round 7 changes

- **Dense pile & solver performance (`world.rs`, `world_step.rs`, `world_pairs.rs`, `world_solve.rs`, `solver_wide.rs`, `sap.rs`, `sap_grid.rs`, `island.rs`, `body.rs`, `joint_ball.rs`, `snapshot.rs`):**
  - Fixed persistent graph colouring (`world_step.rs` passed `OVERFLOW_COLOR` instead of `self.group_color_hints[gi]`).
  - Split `SapBroadphase` `static_valid` into `sap_static_valid` / `grid_static_valid` so the 2D grid path stops rebuilding and 4-pass radix-sorting `static_entries` every tick; swapped `pair_scratch` instead of copying in `radix_sort_pairs`.
  - Eliminated convex `ContactConstraint` double-copying (`PairOut::constraints` -> `self.constraints`) via `ManifoldGroup::cand`, writing wide-solver impulses directly to `pair_cache` and running restitution/rolling/impacts strictly over `fast_groups`.
  - Reused cached effective masses and tangent bases (`prev_cons` + `CachedPairPose::con_slot`, persisted in `AEROPH3D` v4 for exact save/load determinism).
  - Adaptive pose-reuse tolerance (`world_pairs.rs`) scaled by `ShapeSlot::min_half` and relative speed (keeping thin splinters strict at `0.0014 m`, allowing chunky slow pairs up to `0.0045 m` / `age 16`).
  - Partitioned each colour by `ManifoldGroup::fast` (computed in parallel in `merge_pairs`) so quiet blocks skip extra `vel_iters` / alternating `relax` passes.
  - Added `BallJoints::has_tight_chains` so breakable rebar joints do not force triple interleaved floor-contact passes on all 20,000 unrelated rubble bodies.
  - Parallelized `sleep_edges`, `group_color_hints`, and `fast_groups` joins in `merge_pairs`; skipped `rolling_res` work when `w_rel^2 <= 1e-4`.
  - Changed `island.rs` awake barrier from 2 hops to 1 hop, lowered `BodyStore::stays` `LONG` from `1.0 s` to `0.35 s` (setting `sleep_timer >= sleep_time` once still), and raised wake speed threshold from `0.10` to `0.15 m/s`.
- **Wall & tower demolition (`pieces.rs`, `rubble.rs`):**
  - Multi-scale `PatternKind::Stone` Voronoi (16% dropped seeds for larger slabs, 28% split seeds for clustered rubble with spacing guard `> 0.28` squared so no microscopic high-`inv_inertia` slivers form), `wild = 0.46`, and `furthest` recomputed only when a clip occurs.
  - Floor piece mass at `1.0 kg`, set rubble `friction` (`0.90` stone, `0.86` brick, `0.65` wood), `linear_damping = 0.08`, `angular_damping = 0.42`, and `rolling_resistance = 0.0` (avoiding scalar post-solve sweep overhead while heaping cleanly).
  - Brick head joints (`normal.y.abs() < 0.5`) tear at `0.62×` strength and bed joints at `0.88×` for stair-stepped mortar breaks.
  - Detached multi-cell slabs (`>= 4` cells) receive tipping angular velocity from their last corner bond pivot; large concrete slabs (`>= 8` cells above pivot) attach a brief breakable rebar `Ball` joint (`1.6×` weight force, `0.9×` torque).
  - Fixed `find_ground` auto-grounding floating lintels/roofs above `y = 0.25 m`.
- **First tick (`rubble.rs`):**
  - Parallelized building unique missing box `Pattern::new(cut)` instances in `sync_rubble(world, pool)`.
- **Limp ragdolls (`ragdoll.rs`, `rubble_blast.rs`):**
  - Per-bone blast velocities/whip spins computed from each bone's world position relative to `blast.at` with core-heavy gains (`1.12/1.08` pelvis/torso vs `0.34–0.59` arms/forearms, `0.44–0.81` legs) passed through `pending_ragdoll_poses` so limbs trail from tick 1.
  - Added subtle limp asymmetry to `Ragdoll::humanoid_template` so upright bodies buckle at once instead of balancing ~3.5 s.
- **Robustness (`sync.rs`, `shape_build.rs`, `deform.rs`, `rubble_blast.rs`, `extras.rs`, `walker.rs`, `pieces.rs`, `sap_grid.rs`):**
  - Clamped positions (`±1e5`), linear velocities (`500 m/s`), angular velocities (`100 rad/s`), scales/half-extents (`1e4`), ragdoll scale (`[0.1, 20]`), cloth/rope spacing and mass, blast power (`1e5`) and push (`100`), vehicle wheel/suspension limits, `Pattern::new` half-extents (`500`) + iteration guard (`256`), and `sap_grid` cell indices (`±1e6`).
  - Added `crates/aero-mech/src/tests_round7.rs`.

## Honest 5× alternating benchmark (`collapse 40 6`, `0d8dfcd` vs HEAD, min mean of 5 runs)

| Phase | `0d8dfcd` | Round 7 | Change | `0d8dfcd` worst | Round 7 worst | Round 7 breakdown (`own phys: brd cac np col slv tree slp`) |
|---|---:|---:|---:|---:|---:|---|
| `first` | 10.83 ms | **7.07 ms** | **-34.7%** | 10.83 | **7.07** | `7.06 0.00` |
| `standing` | 0.07 ms | **0.07 ms** | 0% | 0.62 | **0.61** | `0.07 0.00` |
| `blast 0` | 6.17 ms | **5.82 ms** | -5.7% | 6.17 | **5.82** | `2.76 3.07: 0.15 0.46 1.07 0.26 1.02 0.05 0.03` |
| `blast 6` | 11.08 ms | **10.59 ms** | -4.4% | 11.08 | **10.59** | `3.85 6.74: 0.57 0.95 2.67 0.47 1.74 0.07 0.14` |
| `blast 7` | 13.71 ms | 13.79 ms | +0.6% (worse) | 13.71 | 13.79 | `4.79 9.00: 0.51 1.16 4.16 0.73 2.01 0.09 0.18` |
| `after 0` | 14.18 ms | **11.34 ms** | **-20.0%** | 23.47 | **20.56** | `1.91 9.42: 1.20 1.03 2.59 0.64 2.83 0.38 0.44` (`13856/19946`) |
| `after 60` | 11.24 ms | **8.96 ms** | **-20.3%** | 18.95 | **14.93** | `0.81 8.15: 1.22 0.89 1.89 0.54 2.49 0.36 0.44` (`13098/19434`) |
| `after 120` | 12.81 ms | **10.49 ms** | **-18.1%** | 15.42 | **11.99** | `0.82 9.66: 1.27 1.21 2.42 0.79 2.94 0.28 0.46` (`10802/19079`) |
| `after 180` | 12.84 ms | **10.59 ms** | **-17.5%** | 17.66 | **14.24** | `0.81 9.78: 1.17 1.44 2.57 0.92 2.86 0.18 0.43` (`6656/19056`) |

## `aero-physics` `bench` (Round 7, shared CPU)

| Case | Result |
|---|---|
| `5000 boxes (6t)` falling / awake_pile | **4.02 ms** / **4.01 ms** (`sleep 3607/5000 @4s`, `66.4%` reused) |
| `dense_pile (6t)` (5,000 interlocked) | **7.82 ms** (`bp 0.65 cache 1.49 np 1.88 color 1.01 solve 2.67`, `42.8%` reused) |
| `10000 raycasts (6t)` | 3.22 ms (`10000` hits) |
| `1000 ragdolls (11000 bodies, 6t)` | `8.18 ms/tick` awake / `0.0115 ms/tick` asleep |
| `ragdoll 2m drop (upright)` | **`11/11 asleep @3.35s, max_v=0, max_w=0`** (was `0/11 @4s, max_w=0.50`) |
| `ragdoll 2m drop (tilted)` | **`11/11 asleep @2.62s, max_v=0, max_w=0`** (was `3.78 s`) |
| `street` 24 blasts (`tests_round5`) | **`0 awake, 0.00 ms @7s`** (was `9s`), `max_y=15.0 m, max_v=20.3, 0 fallen` |

## Verification (`cargo aero check`, both rustc and Rattle)

- `rust`: **220 passed, 0 failed** (`aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`)
- `rattle`:
  - `aero-physics`: **95 passed, 0 failed (5.2 s)** (`Stone 0/99`, `Brick 0/232`, `Wood 0/150`, `Glass 0/120`, `500 crates on hill: 1.75 ms/tick`, `deep_overlaps: mean 6.28 us, slowest 87 us`)
  - `aero-physics2d`: **41 passed, 0 failed (0.3 s)**
  - `aero-mech`: **50 passed, 0 failed (9.5 s)** (`10,000 still bodies: 0.45 us/tick`, `ball at x=27.05, loose 35`)
  - `aero-mech2d`: **30 passed, 0 failed (0.4 s)**
- Fuzz (`scripts/fuzz_live.py`, 500 rounds × 5 seeds × 3 scenes on `target/release/aero-run`): zero physics/mech crashes. Unowned issues found:
  - `shapes seed=5`: panic at `crates/aero-render/src/kept.rs:510:38`.
  - `RUN=.aero/bin/aero-run street seed=1`: panic at `crates/aero-render/src/cells.rs:82:27: attempt to subtract with overflow`.
- Real game (`scripts/try.sh target/physics/street fast`, baseline `target/release/aero-run`, `exit 0`): `tick 1: physics 29868 us`. Could not build updated `aero-run` because unowned `crates/aero-app/src/hits.rs:39:50` references missing `Body.made`.
- Baseline 900 px demolition shots saved under `.aero/physics-shots/`: `brick-ball-0.5s.png`, `brick-ball-1s.png`, `brick-ball-4s.png`, `brick-car-1s.png`, `door-ball-1s.png`, `door-ball-4s.png`, `tower-ball-4s.png`, `tower-car-2s.png`.

## Weak spots & not done

- `collapse 40 6` `after 0..180` improved by ~18–20% (`12.84 -> 10.59 ms`) but is still above the `< 8 ms` mean / `< 12 ms` worst target. Neighbour body-welding after 20 still ticks was not implemented yet; it is the next big lever for `after 60..180`.
- `blast 7` regressed by `+0.08 ms` (+0.6%) because multi-scale Voronoi hulls cost more in narrowphase (`np 3.34 -> 4.16 ms`).
- `5000 boxes` sleeping at 4 s dropped from `4960/5000` to `3607/5000` after `skip_quiet` reduced passes on quiet blocks (`sleep` threshold tuning needed).
- `door-ball-4s.png` and `tower-ball-4s.png` (captured on baseline `target/release/aero-run`) showed cantilevered concrete lintels/upper floors floating rigidly when one pier was blown out; `find_ground` auto-grounding above `y = 0.25` is now fixed, but re-shooting with our updated `aero-mech` is blocked by unowned `crates/aero-app/src/hits.rs:39:50`.
- `brick-ball-0.5s.png` / `1s.png` showed dark checkerboard gaps around the hole in the standing brick wall (`slim = 0.985` / brick crack shift).
- `aero-render` crashes noted above (`kept.rs:510:38`, `cells.rs:82:27`) are outside physics ownership.
