# Land: Landscapes and Plants (`land` notes)

Date: 2026-12-26 (machine: local Linux x86_64, `fast` NVIDIA RTX 4050 + `integrated` GPU, Vulkan validation).

## Round 2 Summary (What Works)

### Snow, rock, and biome shading (`shaders/render/ground.glsl`)
- **Snow wallpaper repetition eliminated**: `ground_near` now bypasses the striped painted `snow` texture (`which[k] == 4u`) and shades silky wind-swept snow directly using domain-warped multi-scale rotated `ground_noise` drifts and cool-blue shaded undertone (`vec3(0.90, 0.96, 1.09)`). Verified clean on `hills` normal, `world.sky.wet=1` (natural glistening snowmelt pooling), and `world.sky.white=1`.
- **Non-repeating rotated 2nd tap**: `ground_side` uses an irrational-ratio rotated second tap (`mat2(0.491, 0.369, -0.369, 0.491)`, `0.52 / 0.48` blend) with exact inverse bump rotation for rock, dirt, grass, and sand.
- **Integrated GPU 8×8 tile artifact fixed**: bisected on `integrated` with `--no-rays`; keeping `HEAD`'s `ground_side` structure (no divergent `if (is_snow)` / `best_rel` loop) with `nonuniformEXT(first + which[k])` and branchless strata/snow blocks eliminated all 8×8 snow/rock blocks. `r4-hills-integrated.png` matches `r4-hills-fast.png`.
- **Layered rock strata**: `ground_strata` adds warped geological beds and subtle fracture seams on cliffs (both near and far ray hits). Distant forest-floor darkening aligns with the impostor horizon fade (`820..1480 m`).

### Mountains and landforms (`crates/aero-terrain/src/landforms.rs`, `macro_map.rs`, `splat.rs`)
- Upgraded `TerrainKind::Mountains` with sweeping primary alpine chains, steeper branching arêtes/spurs (`ridged_fbm_sharp` with 4-octave spine, softened `0.024 / 0.030` floors), U-shaped flat glacial valleys, and subtle couloir chutes (`CACHE_VER` bumped to `5`).
- Lowered `MAT_ROCK` cliff threshold (`0.13`) and `MAT_SNOW` max slope (`0.19`) in `splat.rs` to match `ground.glsl`, so dark layered granite ribs cut dramatically through high snowfields.
- Smoothed `strata_curve` riser into an S-curve in `TerrainKind::Canyon`.
- Prevented stones and boulders from scattering onto deep snow (`MAT_SNOW < 24`).

### Trees, foliage, and horizon impostors (`aero-shape/src/plants*.rs`, `aero-render/src/plant*.rs`, `draw.rs`, `shaders/render/plant_impostor.*.glsl`)
- **Fuller branching crowns & softer undersides**: expanded `oak` and `birch` lower scaffold boughs, layered card clusters, raised inner canopy brightness and `waxy` translucency (`0.56..0.78`), and softened `up_bias` (`0.40..0.50`) so crown undersides no longer look pitch-black (`r3-forest-canopy.png`).
- **Overlapping alpine spruce tiers**: increased tiers (`9/13/16`), started lower (`0.08`), and increased droop to remove flat horizontal pancake gaps.
- **Root cause of distant green cones & blurry near trees fixed**: `ATEX` streaming started `1024×1024` impostors at `base_mip = 4` (`8×8` px per tree) and `1024×512` foliage at `64×32` (`16×16` px per leaf). `upload_impostor_atex` now uploads the full mip chains of impostors (`IMP_VER = 3`), foliage, and birch bark into resident GPU `Image`s once (`Plants::ensure_impostor_images` / `ensure_plant_images`).
- **Clean 3D-to-impostor handoff**: aligned near 3D tree cutoff (`112.0 m`) with `IMP_NEAR_START = 104.0` / `IMP_NEAR_END = 124.0` to eliminate overlapping double trees seen in `isl`.
- **Cross-GPU shader safety & wind**: replaced float `mod(...)` in `plant_impostor.mesh.glsl` with integer bitmask `& 7u`, wired `sky.wind`, and added gentle aerial pitch tilt for high overhead shots. Removed redundant `write_feedback` from `plant_impostor.frag.glsl`.

## Measurements

| Metric | Before | After | Target |
|---|---|---|---|
| `hills` tick 1 (warm, `live-times.sh`) | `61 ms` (round 1) / `8.47 ms` (pre-edit) | **`5.51–7.61 ms`** (`terrain 5.28–7.34 ms`) | `< 10 ms` |
| `hills` tick 1 (cold uncached `MacroMap`, `live-times.sh`) | — | **`60.19 ms`** (`terrain 59.87 ms`, noisy run) | `< 10 ms` |
| `aero-shape` `cargo aero check` | — | **rust 54 passed / rattle 52 passed, 0 failed** | pass both |
| `aero-render` `cargo aero check` | — | **rust 20 passed / rattle 20 passed, 0 failed** | pass both |
| `aero-terrain` `cargo aero check` | — | **rust 26 passed / rattle 25 passed, 0 failed** | pass both |
| Modified file max line count | — | **`499` lines** (`crates/aero-render/src/plants.rs`) | `<= 500` |

- `scripts/try.sh` exits `0` with zero Vulkan validation errors on both `fast` (`hills`, `mtn`, `forest`, `isl`, `can`, `dun`) and `integrated` (`hills`).
- **Scene look change for `fixtures/pictures`**: `fixtures/scenes/hills` changed intentionally (new alpine mountain relief and silky non-repeating snow; lead should keep the updated picture).

## Best Pictures (`.aero/land-shots/`)
- `r4-hills-fast.png`, `r4-hills-integrated.png`, `r4-hills-wet.png`, `r4-hills-white.png`
- `r4-mtn-noon.png`, `r3-mtn-morning.png`, `r3-mtn-evening.png`
- `r3-forest-2m.png`, `r3-forest-canopy.png`, `r3-forest-100m.png`, `r3-forest-500m-1080p.png`
- `r3-isl.png`, `r3-can.png`, `r3-dunes.png`

## What is Weak / Open
- **Thin snow trough crack**: one faint dark hairline crack still runs along the bottom of a steep snow crease in `r4-mtn-noon.png` (likely from residual slope flip across the 4 m bilinear lattice diagonal where rock barely peeks through snow).
- **Canyon sawtooth edge**: one steep diagonal bench edge in `r3-can.png` still shows mild triangulation stepping; boulders in `can` are cool grey instead of warm sandstone tint.
- **Cold-start tick 1**: warm cached `hills` tick 1 is `5.5–7.6 ms`, but a cold uncached `MacroMap::build` took `60.2 ms` on the main thread (building `MacroMap` on workers or faster parallel build would bring cold start under 10 ms).
- **GPU pass timings (`perf gpu`)**: `try.sh` headless output did not log per-pass `impostors`/`grass` millisecond timings (`aero live` truncated/omitted them), so the 1080p `< 1.5 ms` (`fast`) / `< 6 ms` (`integrated`) GPU budget could not be quoted numerically.
- **Tree impostor aerial fullness & grass variety**: `forest` ground between trees is still somewhat uniform flat green (`r3-forest-500m-1080p.png`); denser forest-floor litter/shrub variation would make aerial views feel richer.
- **Test fixture actor heights**: in `fixtures/scenes/hills/start.aero`, the new taller mountain relief shifts ground height beneath `ball` (`0,109,0`) and `man` (`12,106,8`) and places the camera slightly lower behind a ridge.
- **Patch from round 1**: `notes/patch-land.diff` was already reviewed separately; no new unowned-file patches are needed in this round.
