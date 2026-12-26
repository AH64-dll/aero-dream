# Navigation and Decisions (`aero-minds`, `aero-nav`)

Date: 2026-12-26 (Round 5).
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with **both** `rustc` and Rattle via `cargo aero check` (`CARGO_TARGET_DIR=$PWD/target/physics`, `.aero/sdk`).
`aero-minds` is wired into `crates/aero-app/src/physics.rs` (`Creatures` system passing `around.ray` and `NavGeometry`).

## Round 5 changes

- **On-demand spatial navmesh (`nav_builder.rs`, `lib.rs`, `crowd.rs`, `snapshot.rs`):**
  - Replaced whole-world building and `Vec::contains` dirty queue with `dirty_tiles: BTreeSet<(i32, i32)>` and `empty_tiles: BTreeSet<(i32, i32)>`.
  - Without goals/thinkers/links (and no pending external dirty tiles), `step_with_geo` skips `update_nav` completely (builds 0 tiles; **< 2 us/tick**; `street` dropped from `100–345 us/tick` to ~`0–2 us`).
  - Goal corridors build **nearest-first** using integer squared tile distance from goal anchors, supporting 2+ km flat floors and terrain (`steps` up to `1024`, expanding radius when blocked). When corridor tiles ahead are still building, `crowd.rs` advances agents toward the corridor frontier so they **start walking within 5 ticks**.
  - Unused tiles are evicted after **60 s** (`TILE_EVICT_SECS`, checked lazily every `5.0 s`).
  - Statics live in `static_grid: BTreeMap<(i32, i32), Vec<u32>>`, with statics spanning `> 16` tiles placed in `large_statics` (never silently clipped to 100 m around origin). Moved/added/removed statics diff old vs new sorted lists and dirty only touched tiles.
  - `segment_visible` uses deterministic 2D DDA grid traversal over `static_grid` + `large_statics`.
  - Snapshot bumped to `AEROMIND` v3 (`snapshot.rs`) persisting `dirty_tiles`, `sim_time`, `last_evict_time`, `tile_last_used`, and `goal_expand`; rebuilds `static_grid`/`large_statics` on load.
- **Real shapes, CSG, `.shape`, and terrain (`aero-app/src/physics.rs`):**
  - `NavSnapshot` feeds `Mechanics::nav_solids_near(&query, false)` (covering `TriMesh` from glTF / CSG / `.shape` colliders, `ConvexHull`, and sleeping rubble pieces) plus `SolidSquare` heights and on-demand far `TerrainTile` generation for > 24 m paths.

## Verification (`cargo aero check`)

- `aero-nav`: **31 passed, 0 failed** (`rattle`: `0.2 s`)
- `aero-minds`: **35 passed, 0 failed** (`rattle`: `0.5 s`), including:
  - `without_goals_minds_costs_under_2us_and_builds_no_tiles`
  - `goal_starts_walking_within_5_ticks_and_walks_2km_floor`
  - `unused_tiles_evicted_after_one_minute`
  - `dda_los_and_save_load_thread_identity`
  - `idle_scene_with_moving_dynamic_bodies_costs_near_zero`
  - `real_shapes_cylinder_sphere_and_capsule_carve_walkable_space`
  - `navmesh_follows_broken_wall_and_changing_ground_tile_by_tile`

## Remaining limits

- `crowd.rs` frontier-advance walks straight toward `dest` while corridor tiles ahead build; a wall directly in front of the creature before the side detour builds will wait until `goal_expand` discovers the detour tiles.
- `NavSnapshot::far_tiles` in `aero-app/src/physics.rs` caches generated far terrain tiles without an eviction cap.
