# Land: Landscapes and Plants (`land` notes)

Date: 2026-12-26 (machine: local Linux x86_64, integrated GPU `--gpu fast` with Vulkan validation).

## Architecture

### Terrain generation (`aero-terrain`)
- `landforms.rs`: pure-function multi-scale landforms with rotated derivative gradient noise (`noise_d`, plus scalar `noise_v` for derivative-free octaves), domain warps, ridged multifractals, and strata curves across all 6 kinds (`0` Hills, `1` Mountains, `2` Islands, `3` Canyon, `4` Dunes, `5` Flat).
  - Smoothed `Mountains` valley-to-range ramp (`range_t * (0.35 + 0.65 * range_t)`) to remove the abrupt cliff rim around every valley.
  - Added gentle glacial moraine undulation in mountain valleys and richer rolling relief in `Hills`.
  - Softened `Canyon` strata benches and damped `Dunes` ripple amplitude (`0.0045 -> 0.0010`) to eliminate 100 m diagonal moire.
- `macro_map.rs`: deterministic 256×256 (16 m cell, 4.096 km) coarse drainage/erosion/talus cache (`XDG_CACHE_HOME/aero/terrain/`).
  - Samples `delta_h` with cubic B-spline and `slope/flow/deposit/wetness` with bilinear filtering.
  - Masks river/mud drainage wetness down cleanly above `0.44 * max_height` so snowfields stay free of muddy tracks.
- `heightfield.rs`: `TerrainTile::generate_kind` evaluates low-frequency `macro_base` on a global 4 m lattice (interpolated bilinearly when `cell_size < 4.0`) so borders stay bit-identical across tiles and LOD levels while cutting `noise_d` evaluations ~4.9×.
- `splat.rs`: biome-specific `rules_for_kind` / `looks_for_kind`:
  - Snow line varies by elevation **and** slope aspect relative to the SE sun direction (`MAT_SNOW` min height `0.58 * h_max`, `max_slope: 0.22`), and steep cliffs (`slope >= 0.17`) shed snow to expose rock.
  - High-altitude snow suppresses `MAT_MUD` / `MAT_RIVER` so grey tracks never cut across snow.
  - `Islands` uses sandy seabed/beaches instead of brown mud.
  - `Canyon` uses terracotta/ochre sandstone (`dirt`, `rock`, `sand`) with no grass or snow.
  - `Dunes` uses warm sand and subtle trough gravel with no grass or snow.
  - Uses fast 2D `noise_d` instead of 3D `aero_math::noise::fractal(Vec3)` for border jitter.
- `system.rs`:
  - `earth` entity edits (`tests_system.rs` fixed for `Said::Edit`, `texts.put`, `World::load`, non-Debug `Said`).
  - Added `TerrainSystem::version()`, `kind()`, `plants()`, `grass_patches()`, `tree_colliders(center, radius)`.
  - Background prefetch of the 1-square ring around `solid` tiles keeps moving ticks near zero.
  - Caches `looks`, `plants`, and `grass` in `Kept`; skips plant/grass scatter on coarse tiles (`cell_size > 2.5`).
- `plants.rs`: pure deterministic scattering of `pine`, `oak`, `birch`, `bush`, `stone`, `boulder`, `flower` (3 color variants) respecting terrain kind, material weights, slope, elevation, seed, and `ground clear` / `ground plant` edits. Emits tightly bounded 16 m `GrassPatch` records with 5×5 height grids.

### Ground shading (`aero-render/src/ground.rs`, `shaders/render/ground.glsl`, `aero-render/src/draw.rs`)
- Fixed the thin pen-drawn outline in `ground_pick`: grain height modulation is now keyed to material index `which[k]` (not sort order `0,1,2`), faded smoothly from zero with `smoothstep(0.0, 0.18, part)` (replacing `step(0.004, ...)`).
- Fixed `ground_far` vs `ground_near` color parity: `ground_far` now blends directly by normalized top-3 weights (true spatial average) with matched `ground_patches` range (`0.78 + 0.44 * patches`).
- Added procedural strata banding on untextured steep slopes.
- Added biome palette tinting (`looks_for(kind)`, `biome_tint(kind, layer)`) on top of `assets`'s painted BC7/BC5 ground textures so Canyon, Dunes, Islands, and Mountains look true to their biomes.

### Procedural plants and grass (`aero-shape/src/plants.rs`, `aero-render/src/plants.rs`, `shaders/render/plant_grass.*.glsl`)
- `aero-shape/src/plants.rs`: `plant_shape(kind, age, seed)` and `plant_by_name` hooked into `aero_shape::ready_made`:
  - `pine`, `oak`, `birch` (ages `0..=2`): recursive tapered branches tucked into parent joints (no seam cracks) with volumetric multi-puff waxy canopies (`waxy: 0.48..0.66`).
  - `bush`: woody stems + clustered foliage puffs.
  - `flower` (`0` yellow, `1` white, `2` violet): stems + angled waxy petals.
  - `stone` / `boulder`: displaced `icosphere(1.0, 2)` with flattened grounded underside.
- `aero-render/src/plants.rs` + `draw.rs` + `kept.rs` + `library.rs` + `targets.rs`:
  - Trees, bushes, stones, boulders, flowers go through `Kept` / `aero-cluster` / `Rays` (still ray instances, wind-swayed `rows` + previous-frame `before` rows for motion vectors).
  - Near grass uses a real mesh shader (`shaders/render/plant_grass.mesh.glsl` + `plant_grass.frag.glsl`) writing directly into G-buffer `color`, `normal`, `motion`, `glow` with hardware depth test/write (`target: true` in `targets.rs`).
  - 16 workgroups × 32 crossed 2-blade V-tufts = up to 1,024 blades per 16 m patch, thinning/widening smoothly with distance (`28 m` / `56 m` / `92 m` cutoff) with zero pop.
  - Responds to `sky.wind` (dual-time `before` motion vectors), walkers (up to 16), and booms from `Library::air` (up to 8).

## Measurements

| Metric | Before | After | Target |
|---|---|---|---|
| `113 x 113` heights (1 thread, release) | `5.26 ms` | **`1.08 ms`** | `< 1.5 ms` |
| `scatter_plants` on `113 x 113` (release) | — | **`0.13 ms`** | — |
| `hills` settled tick (`perf` tick 200) | `5 us` (tick 5: `94 ms`) | **`3 us`** (tick 5: `56 ms`) | `< 0.1 ms` |
| Worst tick moving at 30 m/s (`bench.rs`) | — | **`0.03 ms`** | `< 2.0 ms` |
| `aero-terrain` `cargo aero check` | compile error | **rust 25 passed / rattle 24 passed, 0 failed** | pass both |
| `aero-shape` `cargo aero check` | — | **rust 48 passed / rattle passed** | pass both |

- Validation: `scripts/try.sh ... fast` exits `0` with zero Vulkan validation errors across `hills` (640p/1280p/1920p), `k0..k4`, and `close-eye`/`close-grove`.
- Proof images archived in `.aero/land-shots/`: `baseline-k0..k4.png`, `after2-k0.png`, `after2-k1.png`, `after-k2.png`, `after-k3.png`, `after2-k4.png`, `close-grove.png`, `close-eye.png`, `hills-1080p.png`.

## What is weak / not done
- **GPU pass timing (`perf gpu`)**: `perf gpu` did not print per-pass GPU timings in headless `try.sh` output, so the 1080p plant+grass `< 1.2 ms` GPU budget could not be directly verified numerically (CPU side and validation pass cleanly).
- **Close-up foliage cards**: oak/birch canopies have 4 small protruding diamond frond cards sticking slightly past the rounded foliage puffs in `close-grove.png`.
- **1080p Mountains (`hills-1080p.png`)**: slight sawtooth pixel stepping on steep far-LOD snow-to-rock borders and a hairline crease in the foreground ridge (likely from coarse per-vertex splatting + diagonal crossing on the 4 m bilinear lattice).
- **Solid tree colliders**: `TerrainSystem::tree_colliders` is implemented, and the `aero-mech` / `aero-app/src/physics.rs` wiring is delivered as `engine/notes/patch-land.diff` (not applied directly since `aero-mech` belongs to physics).
- **`system.rs` / `ground.rs` length**: `aero-terrain/src/system.rs` (637 lines) and `aero-render/src/ground.rs` (568 lines) exceed the 500-line guideline slightly; splitting plant/edit helpers into a sibling module is a clean follow-up.
- **Persistent blasts**: `Library::air::booms_now()` only reports booms from the last tick, so blast-flattened grass recovers immediately on the next tick unless kept in a decaying timer list in `PlantPlan`.
- **Rattle `aero-terrain` doc test**: `rust` reports 25 passed (24 unit + 1 doc), `rattle` reports 24 passed.
