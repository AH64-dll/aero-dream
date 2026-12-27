# Land: Landscapes and Plants (`land` notes)

Date: 2026-12-26 (machine: local Linux x86_64, `fast` NVIDIA RTX 4050 + `integrated` Intel GPU, Vulkan validation).
Branch: `agents`. Base commit checked: `277331f`.

## Round 4 Summary (Woods, Leaves, Bark, Rock, Grass, Paths, Wind, Async Add)

### 1. Yellow Trunks Root-Caused & Fixed (`plants.rs`, `draw.rs`, `textures.rs`, `plant_impostor.rs`)
- **Cause proven**: all cached `paint_*-c.atex` mip levels had consistent brown RGB (`bark mip0..7 ≈ (89.7, 73.2, 60.1)`), while `bark -s.atex` (ORM: R=AO, G=roughness, B=metal=0) averaged **`(170.1, 206.4, 0.0)`** — matching the yellow trunks **`(140.9, 134.3, 21.0)`** in `fast-1280.png` after tinting `(0.86, 0.78, 0.70)`. `draw.rs` grabbed `bark_ids` via `self.textures.number()` **before** `self.textures.load()`, and `kept.plant_material()` cached those initial IDs forever. When 1280×720 feedback promoted `bark` to finer mips, `rebuild_image()` destroyed the old albedo image and the freed descriptor slot was reused by `bark`'s ORM texture.
- **Fix**: uploaded `bark` (and `rock` for boulders/stones) once as resident full-res images in `Plants` (`ensure_bark_images`, `ensure_rock_images`), reusing `textures::gpu_format(&hdr)` in `upload_impostor_atex` so BC7/BC5/Rgba8 all work cleanly. Zero descriptor churn, zero yellow trunks on either GPU at any resolution.
- **Test added**: `textures::tests::engine_color_pictures_keep_consistent_mean_across_mips` checks header flags (`sRGB`, not normal/ORM) and mean RGB consistency across all mip levels down to `4×4` for every cached `*-c.atex` picture.
- **Birch & oak bark polish (`plant_atlas.rs` v7, `plants.rs`)**: darkened silver birch from glowing chalk-white (`0.88` linear) to `0.36..0.48` with crisp dark horizontal lenticels/knots; darkened oak/pine/spruce bark tint (`0.48, 0.36, 0.27`) with vertical `repeat(1.6, 2.2)`.

### 2. Dense Closing Woods & Far Canopy (`aero-terrain/src/plants.rs`, `plant_canopy.rs`, `plants.rs`, `ground.glsl`)
- **Density map**: `forest_density` blends multi-scale warped noise, moisture, slope, and alpine timberline to create **closed woods (~350–680 trees/ha)** with **55–70% cover**, distinct open meadow clearings, and dense younger/lower forest edges (`age=0`, understory shrubs).
- **Real tree scale (15–30 m beside a 1.8 m man)**: `spruce` 18–29.5 m, `pine` 17–28.5 m, `oak` 14.5–25 m, `birch` 14–23.5 m (mature/old-growth).
- **Zero-pop canopy beyond 380 m**: upgraded `CanopyMap` to `RGBA8` (`512×512`, `2400 m` span): `R`=cover/litter, `G`=sun-projected shadow, `B`=crown dome height, `A`=species tint (evergreen/oak/birch). Near 3D trees (`0..94 m`) crossfade into impostors (`72..560 m`), which fade smoothly into cellular crown domes (`ground.glsl` `340..520 m`) color-matched to sunlit crowns.

### 3. Natural Leaves & Spruce Needles (`plant_atlas_draw.rs`, `aero-shape/src/plants*.rs`, `plant_impostor.frag.glsl`)
- Upgraded foliage atlas slots from `256×256` to **`512×512`** (`2048×1024`, `ATLAS_VER=7`, `IMP_VER=7`).
- **Spruce**: tapered feathery hanging boughs packed with hundreds of 2–3 cm needles (no fern fronds, no clipped square card bottoms); wood limbs shortened to `0.68×` reach so needles hide bare poles. Calmer deeper forest-green (`#2f4a2e` / `#84a478`, `rough 0.88–0.92`, `waxy 0.42–0.50`).
- **Oak & birch**: smaller multi-leaf cards (`oak rad 1.28–1.38`, `birch 1.04–1.12`) holding 125–150 small 4–12 cm leaves instead of dinner plates.
- **Backlight**: `waxy` translucency on leaves/needles plus `sun_back` translucency glow in `plant_impostor.frag.glsl`.

### 4. Near-Eye Rock, Layered Grass, Trodden Paths & Wind (`ground.glsl`, `plant_grass.mesh.glsl`, `plants.rs`)
- **Rock (`0–45 m`)**: anisotropic warped fracture planes, broken weathered cracks, horizontal bedding seams, moss in hollows/ledges/north faces; smoothly reverts to non-tiled craggy alpine granite on distant mountains (`macro_rk` + `crag_rk`). Stones/boulders use cleaved fracture planes (`build_stone`) and resident PBR granite textures.
- **Grass**: `patch_span` shrunk `16 → 10 m` (**2.56× higher tuft density**, `GRASS_GROUPS_PER_PATCH=32`), varied heights (`0.09–0.59 m`), ~18% dry straw, soft muted clover/buttercup/violet spots, `25–80 m` short fur blending into matched `blade_mean` ground albedo (`ground_looks.rs` + `ground.glsl`).
- **Paths**: `GrassPatch.path_mask` (`[u32; 7]` packed 5×5 `MAT_ROAD` bytes) shortens/clears grass blades smoothly toward paths; `ground.glsl` renders compacted warm earth, subtle grit, worn grass shoulders, and dusty embedded stones (confetti polygons and round polka dots eliminated).
- **Wind**: synchronized traveling multi-scale `squall + eddy + crown + flutter` gusts driven by `sky.wind` across near 3D trees (`wind_rows`), grass (`plant_grass.mesh.glsl`), and impostors (`plant_impostor.mesh.glsl`). Verified `9.36%` (`86,301` px) motion over `1.6 s` at `wind=14,0,4`.

### 5. Async Land Add (`aero-terrain/src/system.rs`, `macro_map.rs`, `tests_system.rs`)
- Removed synchronous `make()` for missing solid squares in `TerrainSystem::step()`; all missing solid & seen squares build on background workers and swap in when ready. Hidden runs (`catch_up()`) wait up to `1500 ms` for both solid and wanted squares. Added `BUILD` mutex in `MacroMap::get` so concurrent workers never double-build an uncached seed.

## Ten Visual Rounds (1280×720 in real game)
- R1 (`r1/`): confirmed brown trunks (0 yellow); caught cobblestone Voronoi mountain tiles, bare spruce poles, low forest cover, sparse grass spikes.
- R2 (`r2/`): forest-far & mtn closed woods jumped dramatically; caught frosty mint spruce glare, dark canopy seam, dark floor litter.
- R3 (`r3/`): warm forest-green spruce, matched canopy, craggy mountains, lush grass/buttercup blend; caught underground cam & oak bark pattern.
- R4 (`r4/`): towering 15–30 m spruce scale next to 1.8 m man confirmed; caught white confetti polygons on `forest-path`, harsh white flower thorns.
- R5 (`r5/`): confetti gone, soft flowers; caught circular polka-dot path stones & sideways cam roll on `forest-rock`.
- R6 (`r6/`): realistic dirt forest trail & moss in rock cracks confirmed; caught glowing chalk-white birch trunks & smooth grey untextured boulder.
- R7 (`r7/`): **photographic `forest-path`** (silver birch lenticels, rich chocolate oak bark, textured granite boulder, bare earth/stone path); caught clipped square bottom edge on spruce cards.
- R8 (`r8/`): feathered tapered spruce silhouettes in `forest-rock`, deep natural needle green; R9 (`r9/`): verified traveling wind (`9.36%` pixels moved over `1.6 s`).
- R10 (`r10/`): clear mossy fractured rock slope beside dark spruce wall (`rock-face.png`), verified `fast` & `integrated` both show brown trunks.

## Measurements (Honest Before / After)

| Metric | Before (Round 3) | After (Round 4) | Target |
|---|---|---|---|
| Yellow trunk RGB at `1280×720` (`fast`) | `(140.9, 134.3, 21.0)` (ORM leak) | **Brown `(95, 76, 57)`** (resident bark) | Brown |
| `fast` RTX 4050 `1920×1080` `surface+grass+impostors` (`hills`) | `2.77 ms` (`surface+imp`) | **`1.79 ms`** (`1.60 + 0.08 + 0.11`) | `< 4.0 ms` |
| `fast` RTX 4050 `1920×1080` total GPU (`hills`, 149,761 clusters) | unmeasured | `18.25 ms` (`direct 5.42, gather 3.01`) | — |
| `integrated` `960×540` `surface+grass+impostors` (`hills`) | `2.61 ms` (`2.40 + 0.05 + 0.16`) | **`2.10 ms`** (`1.87 + 0.15 + 0.08`) | `< 8.0 ms` |
| `integrated` `960×540` total GPU (`hills`, 149,761 clusters) | unmeasured | `42.98 ms` (`direct 19.78, gather 6.31, probes 6.10`) — **worse for rays** | — |
| `terrain` steady CPU tick (`hills`) | `54 us` `fast` / `63 us` `int` | **`20 us`** `fast` / **`23 us`** `int` | `< 10 ms` |
| Live `add land` peak `terrain` tick (`live-times.sh`) | `~44 ms` | **`7.94 ms`** (worst turn `6.8 ms`, ticks `0.2 ms`) | `< 8.0 ms` |
| `cargo aero check` (`render`, `terrain`, `shape`, `app`) | r104 / rattle 26,22,53 | **rust 129 passed; rattle: 25, 27, 55, 19 (0 failed)** | pass both |

- Note: `hills` on `fast` ran `try.sh` with `exit 0` once cleanly at `1920×1080` (`18.25 ms`); one earlier run transiently hit `NVIDIA ... stopped responding` during `shot 1920` and fell back to iGPU (`35.74 ms at 640x360`).

## Best Pictures
- Forest trail, birch/oak bark, textured boulder, grass transition: `.aero/land/rounds/r7/forest-path.png`
- Closed broadleaf woods, clearings & far canopy domes: `.aero/land/rounds/r3/forest-far.png`, `.aero/land/rounds/r9/wind-a.png`
- Alpine spruce valley & craggy peaks: `.aero/land/rounds/r3/mtn.png`
- Feathery deep-green spruce boughs: `.aero/land/rounds/r8/forest-rock.png`
- 15–30 m spruce scale next to 1.8 m man: `.aero/land/rounds/r4/forest-close.png`
- Mossy fractured rock slope beside spruce wall: `.aero/land/rounds/r10/rock-face.png`
- Final `hills` on both GPUs: `.aero/land/rounds/r10/hills-fast-1280.png`, `.aero/land/rounds/r10/hills-int-960.png`

## What is Weak / Open
- **Ray-tracing cost in dense leaf cards** on `integrated` (`direct 19.78 ms, gather 6.31 ms` at `960×540`) is heavier with dense 15–30 m overlapping canopies (land/plants passes themselves are only `2.10 ms`).
- **Close-up oak bark pattern**: `aero-paint`'s `bark` still has slightly isotropic cracked-plate shapes (unowned file; suggested vertical-fiber patch in `notes/patch-land.diff`).
- **Fixed `hills` camera** (`fixtures/scenes/hills/start.aero`) was left untouched; with dense woods now filling the valley, its default position `(30, 30.8, -172)` sits right behind a spruce bough.
- **Line counts slightly over 500**: `textures.rs` (667), `aero-terrain/src/plants.rs` (566), `system.rs` (547), `macro_map.rs` (544), `ground.glsl` (549), `aero-render/src/plants.rs` (553).
- **Patches for unowned files**: `notes/patch-land.diff` (optional vertical-fiber `bark` improvement + `kept.rs` note).

## Placed trees and rays
Plants that somebody places (`model shape="plant live_oak"`) get what forests have: exact leaves for eyes and the sun within 30 m, and small solid triangles for all light from everywhere (`Kept::sort_leaves`). A place under big oaks went from 19.7 to 10.5 ms, its bounced light from 8.4 to 2.0. Water still looks for exact leaves in what it mirrors.
Rays never look at the pictures of leaves any more: `cutout.rs` cuts each card into up to 4^3 small triangles along `aero_paint::is_leaf` (masks of 128 dots, made by the test in `masks.rs` with `KEEP=1`), as much area as the leaves have, less a third for the light that goes through. At most 50,000 a mesh, 1 to 2 ms when a plant is loaded. Shadows under oaks: 36 -> 14 ms on the small chip, mirrored trees in water 39 -> 15. Pieces carry `CUT` in their instance number, and `whole_leaf` in trace.glsl finds the triangle and colour. Imported trees with holes still take the slow way.
