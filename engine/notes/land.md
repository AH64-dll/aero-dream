# Land: Landscapes and Plants (`land` notes)

Date: 2026-12-26 (machine: local Linux x86_64, `fast` NVIDIA RTX 4050 + `integrated` GPU, Vulkan validation).
Base commit: `7d72285` (lead's `beside.rs` commit preserved untouched).

## Round 3 Summary (What Works)

### Eroded 1024×1024 Landscapes & Zero Cracks (`aero-terrain/src/macro_map.rs`, `landforms.rs`, `heightfield*.rs`, `splat.rs`, `aero-render/src/ground.rs`)
- **Real multi-kilometre geomorphology**: upgraded `MacroMap` from `256×256 @ 16 m` to **`1024×1024 @ 4 m` (`4.096 km` square, compact 8 MB RAM/disk cache `CACHE_VER = 7`)**. Runs priority-flood + D8 drainage accumulation + **Braun-Willett implicit stream-power erosion** + elevation-aware **thermal talus slip** + signed multi-scale **Laplacian curvature** (`+` convex crest, `-` concave gully/cirque). Sampled directly via C2 bicubic B-spline (eliminates the old 4 m bilinear lattice creases) with smooth crossfade into endless non-repeating `macro_base` beyond ~1.76 km.
- **Root cause of snow hairline cracks proven & fixed**: diagnostic triangle/skirt/no-rays renders proved the hairline cracks were NOT ray self-shadowing or LOD skirts — they were caused by the hard `if steep > 0.08` branch discontinuity in `landforms.rs::fine_detail` (`Mountains`) and `if steep > 0.05` (`Canyon`). Replaced with strictly branchless `sstep(...)` blends. Zero cracks remain.
- **Jagged alpine mountains**: tectonic ridge folds + sharper pyramidal horns (`cross^1.32`) + steeper high-altitude talus angle keep summits sharp while cliff bases shed 30° scree aprons.
- **Canyon sawtooth & rib-cage fixed**: replaced hard `strata_curve` cake steps with differential `canyon_erodibility(h, x, z)` (hard caprock sandstone vs soft shale) during 4 erosion cycles. Added alternating quad diagonals `(x + z) & 1` in `ground.rs` to break up diagonal contour aliasing. Zero sawtooth edges remain.
- **Splat weights use heightfield curvature, flow, scree & aspect**: convex ridge crests scour bare to rock; concave gullies trap wind-drifted snow; high drainage cuts natural gravel streambeds; cliff bases accumulate talus/scree.

### Height Blending, Shattered Rock & Near Relief (`shaders/render/ground.glsl`, `plant_grass.mesh.glsl`)
- **Height-blended crisp borders**: combines CPU eroded-field vertex weights with per-pixel slope/elevation and material height relief (`ground_pick_height`, tight `DEPTH = 0.095`). Snow fills crevices first, grass sits in soil seams, rock ledges cut sharply out — borders are cm–1 m instead of 20 m mush.
- **Biome rock detail**: canyon (`kind == 3`) uses non-periodic ochre/terracotta/buff/varnish sedimentary bedding; alpine granite (`kind == 1`) uses warped diagonal/vertical shattered rock (no horizontal stripes or rounded grids).
- **Rich ground near the eye**: 4-step height parallax occlusion within 14 m, height-blended humus/leaf litter/twigs under tree crowns, dry flecks, micro-pebbles, and desert wash grit. `plant_grass.mesh.glsl` raised to `GRASS_GROUPS_PER_PATCH = 24` with clumped leaning tufts and dry/olive/emerald variation.

### Far Tree Shadows & Biome-Tinted Stones (`aero-render/src/plant_canopy.rs`, `plants.rs`, `ground_looks.rs`, `draw.rs`, `aero-shape/src/plants_extra.rs`, `aero-terrain/src/plants.rs`)
- **Sun-projected far tree shadow & litter map (`plant_canopy.rs`)**: compact `512×512` `RG8` (`1600 m` span) stamped only when visible impostors/sun/origin change. `R` = leaf litter/humus circle under crowns; `G` = sun-projected elliptical shadow stretched along sun angle, faded in at `70..112 m` past near ray shadows. Passed via `whole_material_with_params` (`images[0]`, `color.zw`, `repeat`) with zero `frame.glsl`/`data.rs` changes.
- **Canyon/mountain stones**: angular cleaved geometry (`build_stone`), biome-matched linear tints (`stone_biome_tint`: dark terracotta sandstone for canyon, cool granite for mountains, basalt for islands), clustered beneath cliffs/talus fans with power-law sizes and half-buried sinks.

### Fuzzing Fixes (`todo-land.md`, `aero-terrain/src/system.rs`, `aero-render/src/ground.rs`)
- Terrain/actors beyond `500_000 m` or non-finite produce zero squares (fixes `set *.place.position-=1e30`).
- Clamped `cell_size`, `height`, `view_dist`, and `reach`; hard caps `MAX_SOLID_SQUARES = 64`, `MAX_SEEN_SQUARES = 128`, `MAX_GPU_SQUARES = 128`, `MAX_IN_FLIGHT = 12` (nearest first).
- `catch_up` uses bounded `MAX_WAIT_MS = 600` timeout and publishes ready ground immediately instead of stalling 5–18 s. Regression test added in `tests_system.rs`.

### Scene Framing (`fixtures/scenes/hills/start.aero`)
- Repositioned `cam` (`30,30.8,-172`, `rotation=-4,-6`), `ball` (`34,27.0,-182`), and `man` (`30,27.4,-184`) onto the forested alpine valley floor facing the jagged peaks. **Scene look changed intentionally — lead should keep the new `fixtures/pictures` baseline.**

## Measurements (Honest Before / After)

| Metric | Before (Round 2) | After (Round 3) | Target |
|---|---|---|---|
| `fast` 1920×1080 `surface + impostors` (`perf gpu`) | unmeasured | **`2.77 ms`** (`surface 2.63, impostors 0.14`) | `< 3.0 ms` |
| `integrated` 960×540 `surface + grass + impostors` (`perf gpu`) | unmeasured | **`2.61 ms`** (`surface 2.40, grass 0.05, impostors 0.16`) | `< 8.0 ms` |
| `terrain` CPU tick steady state (`perf`) | `5.5–7.6 ms` tick 1 | **`54 us`** `fast` / **`63 us`** `integrated` (worst tick 1: `11.9 ms`) | `< 10 ms` steady |
| `cargo aero check` (`aero-terrain`, `aero-render`, `aero-shape`) | r26/25, r20/20, r54/52 | **rust 104 passed; rattle: terrain 26, render 22, shape 53 (0 failed)** | pass both |

- `scripts/try.sh` exits `0` with zero Vulkan validation errors on both `fast` (`mtn`, `can`, `forest`, `isl`, `dun`, `hills`) and `integrated` (`hills`).

## Best Pictures
- Mountains & valley: `.aero/land-r7-mtn.png`, `.aero/land-r6/mtn-morning.png`
- Canyon & sandstone boulders: `.aero/land-r7-can.png`, `.aero/land-r6/can-close.png`
- Forest near eye & far tree shadows: `.aero/land-r6/forest-500m.png`, `.aero/land-r6/forest-2m.png` (yellow bark at 1280 noted below)
- Final `hills` scene (both GPUs): `.aero/land-final-hills-fast.png`, `.aero/land-final-hills-int.png`
- Islands & dunes: `.aero/land-r6/isl.png`, `.aero/land-r6/dun.png`

## What is Weak / Open
- **Yellow oak/pine bark at `1280×720` (pre-existing engine bug, reproduced on unmodified `HEAD`)**: at `640×360` tree trunks are rich dark brown on both GPUs (`.aero/land-final-hills-int.png`), but at `1280×720` `bark_ids[0]` (`library.paint("bark scale=2 seed=19")`) renders yellow (`(185,173,53)` even with `HEAD`'s `target/release/aero-run`). Likely an unowned `textures.rs` feedback/descriptor issue triggered at higher resolution.
- **Line counts slightly over 500**: `macro_map.rs` (537), `aero-terrain/src/plants.rs` (521), `system.rs` (542), `aero-render/src/ground.rs` (519).
- **Canyon close mesa tops**: subtle sandstone mottling helped, but near-eye rock relief on flat desert rims could still use scattered small scree chips.
- **Patches for unowned files**: none required; all changes sit in owned files plus minimal 4-line hooks in `aero-render/src/draw.rs` and 1 line in `aero-render/src/lib.rs`.
