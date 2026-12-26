# Physics (`aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`)

Date: 2026-12-26 (Round 5).
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with **both** `rustc` and Rattle via `cargo aero check` (`CARGO_TARGET_DIR=$PWD/target/physics`, `CARGO_INCREMENTAL=0`, `.aero/sdk`).
For navigation, senses, and behaviour trees, see [minds.md](minds.md).

## Round 5 changes

- **Ragdolls on screen & blast triggers (`rubble_blast.rs`, `deform.rs`, `aero-app/src/physics.rs`):**
  - Fixed `blast_bodies` returning early when `near.is_empty()` before calling `blast_walkers` — blasts with no nearby dynamic bodies now trigger walker ragdolls and apply a deterministic tumble spin.
  - Fixed walker→ragdoll spawn height (`place.position - Vec3::Y * foot_offset`) and `humanoid_shape()` vertical alignment (`-0.9 * Y`), so standing humanoids touch the ground and don't jump up 1 m on ragdoll spawn.
  - Verified in the real game via `Kept::limp` (`ragdoll` falls limp, blends smoothly upright on `active=0`, and draws again each frame).
- **Walker sensors in 3D & 2D (`walker.rs`, `snapshot.rs`, `aero-script/src/components/mod.rs`):**
  - Added sorted, snapshot-persisted `sensors: Vec<Entity>` on `WalkerSlot` (`AEROMECH` v8) and `WalkerSlot2D` (`AEROM2D` v2).
  - Active walkers query `overlap_shape` with `include_sensors: true` and emit `enter`/`leave` events (including cleanup on removal/ragdoll), with no duplicate `enter` and exact `leave` right after save/load.
  - Updated `Body.sensor` and `Walker` help text in `aero-script/src/components/mod.rs`.
- **Sleeping zeroing & rubble sleeping (`writeback.rs`, `sync.rs`, `body.rs`, `rubble_blast.rs`):**
  - `write_bodies_to_world` (3D) and `write_bodies` (2D) now iterate only `awake_indices()`/`active_indices()` plus `prev_awake`, writing exact `Vec3::ZERO` velocity and spin when dynamic bodies transition awake→asleep (0.24 us/tick rust / 0.40 us/tick rattle with 10,000 still bodies).
  - `BodyStore::sleep()` (3D) and `BodyStore2D::sleep()` (2D) also zero `dpx/dpy/dpz/dqx/dqy/dqz` / `dpx/dpy/da`.
  - Fixed runaway blast compounding in `rubble_blast.rs` (capped added velocity along blast direction at `22 m/s`, reduced off-center arm): `street` rubble previously flew to `max_y = 549 m` at `129 m/s` (`3,716` awake at 10 s); now `max_y = 16.6 m`, `0` fallen off map, and **`0` awake at 9 s (`0.00 ms`)**.
- **Zero-alloc idle `rubble()` & `collapse 40 6` (`rubble.rs`, `snapshot_extra.rs`, `aero-app/src/physics.rs`):**
  - Added `Mechanics::rubble_version()` and `has_awake_rubble()` (O(min(awake, rubble))); `Physics::show_broken` skips `Mechanics::rubble()` and `Library::set_broken` when nothing changed/moved, and `show_ragdolls` skips `set_ragdolls` when empty.
  - Skipped `cull_and_crumble_pieces` when `awake_indices()` is empty and piece count ≤ budget.
  - Switched `regroup` to batched `World::add_bodies(&descs)` for posts and loose pieces.
  - Added deterministic `pending_breaks` queue (persisted in `snapshot_extra.rs`) capping new rubble bodies spawned per tick at `MAX_NEW_BODIES_PER_TICK = 700`.
- **Shapes on hills & water (`collide_round.rs`, `collide_mesh.rs`, `water.rs`):**
  - Fixed `cylinder_triangle` fallback emitting a sideways ghost internal-edge normal `(0.707, 0, 0.707)` on flat heightfields; cylinder/box/hull all now merge into 1 manifold per ground square.
  - Verified `500 crates on hill`: **0.75 ms/tick (rustc) / 1.66 ms/tick (Rattle)**, `0` fell through, `475/500` moved downhill.
  - Verified water fills valleys, flows down slopes, updates its bed from `HeightField` samples, and fills newly dug pits (`water_fills_valley_flows_down_slope_and_fills_dug_pit`).
- **Determinism hash:** `FIXED_HASH_3D` updated from `0x7e3f_37a5_a8bd_b3e2` to `0xfaa5_2ac4_9e05_e4a1` (shifted by Round-4 merge `9cb5c87`, before Round 5; `1t == 2t == 6t` remains bit-identical).

## Benchmarks (`--release`, `collapse 40 6`, ~21k bodies)

| Slice | Baseline (`HEAD` 3d6b3d4) | Round 5 | Change |
|---|---:|---:|---:|
| `blast 0` | 11.50 ms (`own 5.83`) | **5.64 ms (`own 2.67`)** | **2.0× faster** |
| `blast 7` | 20.07 ms (`own 8.28`) | **13.02 ms (`own 4.83`)** | **-35% (< 16 ms)** |
| `after 0` | 42.64 ms (worst 175.15) | **11.81 ms (worst 20.52)** | **3.6× faster** |
| `after 60` | 14.83 ms (worst 26.24) | **9.61 ms (worst 11.75)** | **-35%** |
| `after 120` | 16.12 ms (worst 27.74) | **11.95 ms (worst 17.57)** | **-26%** |
| `after 180` | 21.63 ms (worst 54.60, 12,169 mov) | **14.42 ms (worst 16.36, 8,368 mov)** | **-33%** |
| 500 crates on hill | — | **0.75 ms/tick** (`1.66` Rattle) | 0 fell through |
| 10,000 still bodies (`aero-mech`) | — | **0.24 us/tick** (`0.40` Rattle) | zero idle alloc |

## Verification (`cargo aero check`)

- `rust`: **270 passed, 0 failed** (all 6 crates)
- `rattle`:
  - `aero-physics`: **87 passed, 0 failed (4.5 s)**
  - `aero-physics2d`: **41 passed, 0 failed (0.4 s)**
  - `aero-mech`: **40 passed, 0 failed (8.5 s)**
  - `aero-mech2d`: **30 passed, 0 failed (0.4 s)**
  - `aero-nav`: **31 passed, 0 failed (0.2 s)**
  - `aero-minds`: **35 passed, 0 failed (0.5 s)**

## Weak spots & not done

- `collapse 40 6` `after 0` worst spike is `20.52 ms` (above `16 ms` target) and `after 180` mean is `14.42 ms` (above `7 ms` goal), mainly narrowphase/solver over 10k+ moving rubble pieces under shared load.
- `street` rubble with 24 simultaneous `power=30` blasts lands around `t=3–4 s` and hits `0` awake at `t=9 s` (some spinning shards still tumble until `t=7–8 s`).
- `ragdoll 2m drop` in `aero-physics` `bench` still shows `0/11 asleep @4s` (`max_v=0.64, max_w=2.17`); ball-joint solver damping/limits need tuning.
- Point 5 (new `vehicle` component beyond existing `Car("car")`) was not started.
- `aero-mech` Rattle test runtime is `8.5 s` (includes the new 10 s `street` sleep + 10k idle tests).
