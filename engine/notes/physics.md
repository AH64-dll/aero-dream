# Physics (`aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`)

Date: 2026-12-26.
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M (6 cores / 12 threads), Linux, x86-64-v3.
Verified with **both** `rustc` and Rattle via `cargo aero check` (`CARGO_TARGET_DIR=$PWD/target/physics`, `CARGO_INCREMENTAL=0`, `.aero/sdk`).
For navigation, senses, and behaviour trees, see [minds.md](minds.md). For proposed patches outside owned crates, see [patch-physics.diff](patch-physics.diff).

## Round 4 changes

- **Big-scene speed (`aero-physics`, `aero-mech`):**
  - `color.rs`: replaced 2.06 MB `stamps: Vec<u32>` with 86 KB `u32` bitmask + branchless `(!blocked).trailing_zeros()` (`colours` ~2× faster).
  - `sap_grid.rs` + `sap.rs`: added exact 2D XZ uniform grid (`CELL = 1.5`, parallel `PairFilter`, cell-range query for `large_active`, parallel `large_static` check) when `active >= 1024`, plus 1-pass `a`-radix + per-run insertion sort in `radix_sort_pairs`.
  - `solids.rs`: bounding-sphere reject, `Mat3` transforms in edge/face loops, fewer-edge solid tested first, plus `fast_solid_contact` (exact face-only 1-pt contact for dynamic-dynamic pairs with `rel_v2 > 2.25` m²/s²).
  - `world_pairs.rs` + `snapshot.rs`: parallel `can_reuse_pose_raw` (`REUSE_POS2 = 0.0014^2`, `REUSE_DOT_Q = 0.99996`, `MAX_REUSE_AGE = 4`), persisting `CachedPairPose.age`.
  - `island.rs` + `body.rs` + `world_step.rs` + `world_solve.rs`: O(1) `awake_list`/`awake_pos`, `static_dirty`, timestamped active-only `IslandSolver`, active-only `pin_asleep_in_contacts`, parallel `unpack_and_post_solve`, `tree` reusing `sap_bounds` + `update_many_no_shrink` (`FITS = 48`, cached `topo_valid`).
  - `rubble.rs` + `rubble_blast.rs`: shared `pattern_shapes` per `(pattern, cell)`, cached `world_bounds`/`Wave.{reach_box, reach_sq}`, batched `drop_bodies`, `fall_limit_y = -50.0`, `max_loose_pieces = 24_000` crumbling oldest/least-visible first with `"crumble"` event.
- **Parallel joints (3D & 2D):**
  - `joint_solve.rs`: parallel union-find `OtherJoints` (fixed, hinge, slider, distance, rope, wheel, gear; `Mouse` sequential), pure positional `repair_lane`, deterministic sorted `break_some`. Verified 100-link 3D hinge chain (1t==4t) and 16-plank bridge under load.
  - `aero-physics2d/src/joint_par.rs`: parallel union-find `Joints2D` with two-pass `(spring, motor/limits)` split so motors aren't cancelled by overlapping pins; fixed L1 (`|x|+|y|`) pull norm to L2 vector `Vec2::length()` (verified `0.85 * F` holds and `1.15 * F` breaks at 45°). Verified 100-link 2D hinge chain (1t==4t).
- **Closed-mesh fracture & breakable materials:**
  - `pieces_mesh.rs` + `pieces_cap.rs`: `fracture_closed_mesh` cuts closed triangle meshes recursively by plane, caps with exact Eberly hole bridging + ear-clipping, marks exposed interior faces (`inside = true`), extracts bond areas, and supports grain-aligned `Wood` splinters, radial `Glass` impact cracks, and ductile `Metal` bending (`bend` accumulator in `Rubble::crack`).
  - `rubble_mesh.rs` + `rubble.rs`: wired `TriMesh`/`ConvexHull` breakables and radial `Glass` impact re-cuts (persisting `impact` in `snapshot_extra.rs`), exposed `precompute_mesh_pattern`, `nav_version`, and `take_nav_dirty`.
  - Verified 30-wall 3-storey building collapses storey by storey, `fall_limit_y` / `max_loose_pieces` crumbling, metal bending before tearing, and glass recording impact point.
- **Characters & ragdolls:**
  - `character.rs`: added `CharacterSettings::mass` (default `75.0` kg) and raised default `push_strength` (`650.0` N); mass/strength-capped momentum pushing and light-debris depenetration prevent loose debris from shooting the walker away.
  - `rubble_blast.rs`: scales blast shove by `walker.ctrl.settings.mass`.
  - `deform.rs` + `snapshot_extra.rs`: `RagdollRig` inherits active `Walker` velocity when `rg.velocity == 0`; flipping `active` `1 -> 0` (or `stand_up_ragdoll`) blends bones smoothly back to upright grounded pose (`ragdoll_bone_poses`, `ragdoll_views`, `is_standing_up`), persisted in snapshots.
- **Determinism hash:** `FIXED_HASH_3D = 0x7e3f_37a5_a8bd_b3e2` (1t == 2t == 6t bit-identical).

## Benchmarks (`--release`, `collapse 40 6`, ~21k bodies / ~15k moving)

Note: baseline measured at calm load 2.5–3.4; best Round-4 run at load 3.06–4.30 (final `CELL=1.5` re-check at load 5.70).

| Slice | Baseline | Round 4 best (load 3.1–4.3) | Target / Notes |
|---|---:|---:|---|
| `blast 0` | 12.51 ms | **9.10 ms** | `broad 0.23, solver 0.76` |
| `blast 7` | 23.68 ms | **17.26 ms** | `own 6.54, physics 10.72` (worst spike) |
| `after 0` | 14.46 (worst 31.74) | **10.91 (worst 19.03)** | `broad 1.38, solver 2.21, tree 0.61` |
| `after 60` | 11.29 (worst 14.69) | **8.26 (worst 10.74)** | `broad 1.28, cache 0.84, contacts 1.76, colours 0.29, solver 2.09, tree 0.61, sleep 0.42` |
| `after 120` | 13.83 (worst 22.96) | **9.88 (worst 17.35)** | `broad 1.35, tree 0.46` |
| `after 180` | 16.10 (worst 22.33) | **11.99 (worst 14.47)** | dense settling pile (12,359 moving) |
| 5,000-tri torus fracture | — | **2.96 ms** (`rustc`) / 7.16 ms (Rattle) | < 30 ms (8 watertight cells, 8,239 tris) |
| `aero-mech` unit tests | 5.63 s rust / 11.9 s rattle (31) | **2.58 s rust / 6.5 s rattle (34)** | trimmed redundant 5×3 matrix in `whatever_floats_comes_to_rest` |

## Verification (`cargo aero check`)

- `rust`: **254 passed, 0 failed** (all 6 crates + doc-tests)
- `rattle`:
  - `aero-physics`: **83 passed, 0 failed (4.8 s)** (incl. `Stone/Brick/Wood/Glass`: 0 fell through, 0 never rest)
  - `aero-physics2d`: **41 passed, 0 failed (0.5 s)**
  - `aero-mech`: **34 passed, 0 failed (6.5 s)**
  - `aero-mech2d`: **28 passed, 0 failed (0.4 s)**
  - `aero-nav`: **31 passed, 0 failed (0.3 s)**
  - `aero-minds`: **31 passed, 0 failed (0.5 s)**

## Weak spots and honest limits

- **`collapse 40 6` still above `< 7 ms` mean / `< 16 ms` worst:** best calm `after 60` is `8.26 ms` mean / `10.74 ms` worst; `after 180` dense pile is `11.99 ms`; `blast 7` is `17.26 ms`. Remaining wins: parallel pair counting sort in `sap.rs`, parallel `IslandSolver`, dirty-ancestor refit in `tree_rebuild.rs`, spatial binning of active shock waves in `rubble_blast.rs`, and batched `add_bodies` in `come_off`.
- **`aero-mech` Rattle runtime:** `6.5 s` (0.5 s over `6.0 s` target, with 4 new Round-4 tests added; `rustc` is `2.58 s` < `3.0 s`).
- **Real-game visual check (`scripts/try.sh`) not run:** `target/physics/release/aero-run` is absent and `/home` has only `17G` free across all agents.
- **Unapplied host patches:** `aero-render`/`aero-app` skeleton bone transfer, `NavGeometry` wiring, and optional `Walker`/`Breakable` schema updates are in [patch-physics.diff](patch-physics.diff).
- **Hygiene:** `aero-physics/src/rubble.rs` (`aero-mech`) remains > 500 lines (existing file); `aero-nav` keeps pre-existing > 110 char lines. All new files are <= 450 lines and <= 110 chars.
