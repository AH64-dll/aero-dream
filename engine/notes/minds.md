# Navigation and Decisions (`aero-minds`, `aero-nav`)

Date: 2026-12-25.
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Note: `.aero/sdk/rattle` is absent in this workspace; Rattle compatibility was followed by convention (`aero_math` trig/exp/pow, no `mul_add`, no `HashMap` order dependence, bounds checks, zero steady-state allocations on hot paths) and was **not** checked by the Rattle compiler.

## Architecture & components (`component!`, exported by `minds_schemas()`)

- **`Goal("goal")`**: `active`, `target` (`Entity`), `position` (`Vec3`), `speed`, `radius`, `stop_dist`, `state` (`0` idle, `1` moving, `2` traversing link, `3` arrived, `4` stuck), `repath`, `jump_speed`. Steers a `Walker` (writes `Walker.wish` and `Walker.jump`) or advances `Place.position` directly when an entity lacks `Walker`. Uses an `O(1)` `goal_slot_map` indexed by entity index, parallel deterministic `aero_nav::OrcaSim`, and cached `NavMesh` obstacle segments.
- **`Eyes("eyes")`**: `range`, `half_fov`, `half_pitch`, `eye_height`, `memory_time`, `mask`, `best_target`, `best_pos`, `seeing`. Uses sight cone + ray occlusion (static body AABBs by default, or custom `Minds::set_ray_occluder`) + `SenseMemory` exponential decay.
- **`Ears("ears")`**: `threshold`, `range_mult`, `memory_time`, `last_source`, `last_pos`, `heard_loudness`. Detects `Noise` pulses (bump `trigger`) and `Minds::emit_sound(...)`.
- **`SenseTag("sense_tag")`**: opt-in `bits` bitmask matched against `Eyes.mask` (when no `SenseTag` rows exist, all `Place` entities are eligible).
- **`Noise("noise")`**: `radius`, `loudness`, `tag`, `trigger`.
- **`NavDoor("nav_door")`**: `end_offset`, `open`, `cost`, `bidirectional`. Toggle `open` while running to enable/disable the `LinkKind::Door` off-mesh link and force affected agents to repath.
- **`NavJump("nav_jump")`**: `end_offset`, `enabled`, `cost`, `bidirectional`. Triggers `Walker.jump = Goal.jump_speed` when crossed.
- **`Mind("mind")`**: `tree` (`Text` ID in `World::texts`), `active`, `status` (`0` success, `1` failure, `2` running), `action` (`Text`), `version`. Hot-reloads whenever `tree` or `version` changes.

## Short-text behaviour tree syntax (`bt_text.rs`)

- Comments: `// ...` to end of line.
- Composites: `seq(...)` / `sequence(...)`, `sel(...)` / `selector(...)`, `mseq(...)` / `mem_seq(...)`, `msel(...)` / `mem_sel(...)`, `par(required, ...)`.
- Decorators: `not(x)` / `invert(x)`, `repeat(n, x)`, `until_ok(x)`, `until_fail(x)`, `cooldown(seconds, x)`.
- Conditions: `?flag` (bool == true), `cond(key op val)` where `op` is `==`, `!=`, `<`, `<=`, `>`, `>=` (bool/int/float; rejects NaN/Inf).
- Actions: `!name` or `action(name)` or bare identifier `wait` / `fail` / `patrol` / `chase` / `investigate` / `stop` / `idle`.
- Built-in blackboard facts synced from senses/goal: `sees_target`, `heard_sound`, `has_goal`, `arrived`, `stuck`, `target_dist`. Scripts/host can also read/write via `Minds::blackboard_get` / `blackboard_set`.
- Built-in actions: `chase` / `goto_target`, `investigate`, `stop` / `idle`, `wait`, `fail`; unknown action names return `Running` and still publish `Mind.action` for scripts.
- Depth cap (32) and empty/malformed syntax checks reject invalid text safely without panicking.

## Incremental background navmesh (`nav_builder.rs`)

- Tracks only static (`Body.kind == 0`), non-sensor bodies. Dynamic/kinematic bodies are ignored.
- Hashes world AABBs into per-tile `(tx, tz)` FNV-1a signatures (`tile_cells = 16`, `cell_size = 0.4` -> `6.4 m` tiles). Only tiles whose signature changed or disappeared are queued in `dirty_tiles` (sorted order).
- `Minds::tiles_per_tick` (default `2`) caps tile rebuilds per tick deterministically; `Minds::flush_nav` finishes all pending tiles immediately. Parallel tile builds commit in strictly sorted `(tx, tz)` order.
- Solid static boxes emit interior horizontal filler plates every `0.5 m` so `voxel.rs` clearance filtering rejects hollow interiors under tall box roofs (fixes agents pathing straight through solid walls).

## Fixes made in `aero-nav` during integration

- **`relink_local` & tile-index shifting (`crates/aero-nav/src/navmesh.rs`):** `set_tile` / `remove_tile` now insert/remove with `partition_point` and remap `PolyRef.tile` indices for portals pointing outside the `3x3` neighborhood, and `relink_local` only clears portals whose target lies inside `local`. Previously, rebuilding a neighbor erased outer portals one-way (causing partial paths on flat floors).
- **ORCA exact head-on tie-break (`crates/aero-nav/src/orca.rs`):** On the cutoff circle when `|rel_pos.cross(w)| < 0.05 * w_len * dist`, rotates `dir` by a fixed CCW angle (`sin = 0.15`) so both agents steer to their own right instead of stalling nose-to-nose.
- **`BtInstance` snapshot helpers (`crates/aero-nav/src/bt.rs`):** Added `Blackboard::entries()`, `clear()`, `BtInstance::export_state()`, and `import_state()`.

## Events, snapshots, and benchmarks

- Events emitted to `World::events`: `sees`, `loses`, `hears`, `arrived`, `stuck`.
- Snapshot (`AEROMIND`, v1, FNV-1a checksum, bounds/non-finite checks): saves navmesh tiles, links, static AABBs, tile signatures, dirty queue, link/goal/eye/ear/mind slots, BT runtime memory/repeat/cooldown arrays, and blackboard entries. Fixed swapped `seen`/`memory` order in `load_minds` for `ear_slots`.
- **1,000 steered walkers (`--release`, `target-cpu=x86-64-v3`, load avg 9.4–11.1 on 6 cores):**
  - 1 thread: **0.402 ms/tick**
  - 6 threads: **0.201 ms/tick** (target < 2 ms)
- **Verification:** `aero-minds` **28/28** unit tests + **1/1** doc-test passed; `aero-nav` **31/31** unit tests + **1/1** doc-test passed (including save/load + 500 ticks exact `World::hash()` across 1 vs 6 threads).

## Limits and host integration

- `nav_builder.rs` voxelizes static `Body` world AABBs (not arbitrary `TriMesh` / `HeightField` triangles yet) and clamps huge floors (`span > 64` tiles) to `-16..=16` tiles to avoid OOM tile spam.
- `Eyes` default LOS raycaster tests `static_boxes` linearly; supply `Minds::set_ray_occluder` pointing at `Mechanics::ray` for mesh/dynamic occlusion in large worlds.
- `aero-minds` is not yet registered as a system in `crates/aero-app/src/run.rs` (see proposed host patch in `notes/physics.md`).
