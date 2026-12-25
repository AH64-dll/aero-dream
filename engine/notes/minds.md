# Navigation and Decisions (`aero-minds`, `aero-nav`)

Date: 2026-12-26.
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with **both** `rustc` and Rattle via `cargo aero check` (`CARGO_TARGET_DIR=$PWD/target/physics`, `.aero/sdk`).
`aero-minds` is already integrated into `crates/aero-app/src/physics.rs` (`Creatures` system passing `around.ray`).

## Round 4 changes

- **Zero-idle cost (`lib.rs`, `nav_builder.rs`):**
  - Previously, any dynamic `Place` edit bumped `Place::version`, forcing `refresh_static_boxes_and_dirty_tiles` to re-scan all `Body` rows, sort, rebuild `BTreeMap` tile signatures across entire floors, and run empty table scans (`0.1–1 ms` in nearly empty scenes).
  - Now `Minds::step_with_geo` skips `sync_nav_links`, `step_senses`, `step_minds`, and `step_goals` completely when no thinkers/links/slots exist; `sync_nav_links` caches `(door_ver, jump_ver, place_ver)`; and `update_nav` caches `StaticShapeKey` raw transform words so dynamic-body movement does 1 integer-slice compare per static body with zero allocations. Verified `< 80 us/tick` with 100 moving dynamic bodies over a 240×240 m floor.
- **Real shapes & dynamic broken-wall/terrain rebuilds (`nav_shapes.rs`, `nav_builder.rs`):**
  - `StaticSolid::push_tris` now tessellates real oriented boxes (with interior clearance slices), spheres, capsules, and cylinders instead of axis-aligned body bounding boxes.
  - Added `pub trait NavGeometry: Sync` and `Minds::step_with_geo` / `flush_nav_with` / `mark_region_dirty(bounds)` so host code can supply exact `ConvexHull`/`TriMesh`/`HeightField` triangles, broken walls, and changing terrain. Only tiles overlapping `dirty_bounds()` rebuild, respecting `tiles_per_tick` in sorted `(tx, tz)` order.
  - Snapshot bumped to `AEROMIND` v2 (`snapshot.rs`) persisting `StaticSolid`, `StaticShapeKey`, and cached version counters.

## Architecture & components (`minds_schemas()`)

- **`Goal("goal")`**: pathfinds over `NavMesh` with `O(1)` `goal_slot_map`, parallel deterministic `OrcaSim`, door/jump links, steering `Walker.wish`/`Walker.jump` or `Place.position`.
- **`Eyes("eyes")`** / **`Ears("ears")`** / **`SenseTag("sense_tag")`** / **`Noise("noise")`**: sight cone + ray occlusion (`Sight` callback or `StaticSolid` bounds), sound falloff, fading `SenseMemory`.
- **`NavDoor("nav_door")`** / **`NavJump("nav_jump")`**: off-mesh links toggled live at runtime.
- **`Mind("mind")`**: hot-reloaded text behaviour trees (`bt_text.rs`, depth cap 32, rejects NaN/Inf).

## Verification (`cargo aero check`)

- `aero-nav`: **31 passed, 0 failed** (`rattle`: `0.3 s`) + doc-test (`rustc`)
- `aero-minds`: **31 passed, 0 failed** (`rattle`: `0.5 s`) + doc-test (`rustc`), including:
  - `idle_scene_with_moving_dynamic_bodies_costs_near_zero`
  - `real_shapes_cylinder_sphere_and_capsule_carve_walkable_space`
  - `navmesh_follows_broken_wall_and_changing_ground_tile_by_tile`
  - `save_load_500_ticks_exact_hash_and_thread_identity`

## Remaining limits & host patch

- `crates/aero-app/src/physics.rs` currently calls `Minds::step_with` (sight ray only). Proposed patch to pass `NavGeometry` backed by `Mechanics::nav_version()`, `take_nav_dirty()`, and `solids_near()` is in [patch-physics.diff](patch-physics.diff).
- Huge static floors (`> 64` tiles wide) are still clamped to `-16..=16` tiles to avoid OOM tile spam.
- `Eyes` default standalone LOS raycaster uses `StaticSolid` AABBs when no `Sight` callback is supplied (the app supplies `around.ray`).
