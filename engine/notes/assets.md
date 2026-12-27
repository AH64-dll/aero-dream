# Area: assets (`aero-codec`, `aero-model`, `aero-font`, `aero-cluster`, `aero-assets`, `aero-paint`, `aero-render/{textures,flat,mesh}.rs`)

Date: 2026-12-26 (Round 6).
Machine: Linux x86-64, NVIDIA GeForce RTX 4050 Laptop GPU (`ray_query=true`), Vulkan 1.3 validation layer enabled (`0` messages), rustc + Rattle SDK.

## What was completed & verified

### 1. GPU-steered texture streaming
- Wired `feedback`, `min_lods`, `current_mips`, `feedback_cols`, `feedback_rows`, `tex_table_len` in `crates/aero-render/src/data.rs`, `draw.rs`, and `shaders/render/frame.glsl`.
- Fixed feedback ring safety in `crates/aero-render/src/textures.rs`:
  - `sent_frame` recorded as `c.gpu.sent() + 1` and checked with `gpu.is_done(sent)` before CPU reads (no race, no `u64::MAX + 2` overflow).
  - Latest completed slot consumes older completed slots so stale frames cannot overwrite newer views.
  - Feedback buffer cleared every frame (`c.fill(buf, 0)` + `COPY -> COMPUTE` barrier).
  - `forget()` skips textures still above `base_mip` so `TextureStreamer` resident accounting stays exact.
  - Added `Renderer::set_texture_budget` and `Renderer::texture_stats`.
- `sample_streamed` in `frame.glsl`: computes 8x anisotropic footprint from `textureSize` of the currently loaded mip, writes signed relative level biased by `+16` (`rel_lod + 16`), keeps `textureGrad` for full anisotropic filtering on oblique floors, and lengthens gradients proportionally only when `min_lod > 0` during fade-in.
- `surface.comp.glsl` rotates feedback reporting across all present maps (`image`, `surface`, `bumps`, `shine_image`) via `f.number % fb_count`.
- `ground.glsl` uses `sample_streamed` for `image` (both scales, reporting `min(rel0, rel1)`), `surface`, and `bumps` (now also dual-scale rotated `0.65 * b0 + 0.35 * b1` on normals to break up snow/sand ripple repetition), reporting on the dominant triplanar axis (`f.number % 9u`). `ground_far` offsets `textureLod` by `current_mip`.
- `trace.glsl` offsets `textureLod` by `current_mip` in `is_solid`, `found` (`image`, `surface`, `shine_image`). `mirror.comp.glsl` reports smooth mirror hits (`rough <= 0.25`) every 4th frame.
- `rebuild_image` copies overlapping mips directly on the GPU (`Commands::copy_image`); old images retire via `Gpu::destroy_image` timeline trash (never destroyed while still in flight).
- **Real GPU proof** (`aero-render/examples/assets_proof.rs stream`, **60 x 2048^2 BC7 = 320.0 MB**, **64 MB budget**, `1280x720`, 270 frames flying through 3 stops):
  - `mean=1.83 ms`, `p95=2.64 ms`, `worst=5.05 ms`
  - `peak=63.8 MB / 64.0 MB`, `final=63.1 MB`, `uploads=224`, `evictions=18`, `streamer_peak=64.0 MB`
  - All 3 stops (`stream_0/1/2.png` vs `ref_0/1/2.png`) visually indistinguishable and razor sharp with full anisotropic filtering on oblique walls.
  - All-loaded reference (`512 MB` budget, feedback active) needed only `11.8 MB` resident at 720p because mip selection is exact.
  - `0` Vulkan validation messages.

### 2. Letters (`DynamicSdfFont` + `Letters::use_game_dir`)
- Added `Assets::folder()` and `Library::folder()`, and `Letters::use_game_dir(&mut Commands, Option<&Path>)` so game fonts (`game/fonts/*.ttf`) load automatically inside the active command buffer (no `gpu.now()` stall/error; old page images retire via deferred `destroy_image`).
- Added `Commands::RASTER -> Commands::COPY` WAR barrier before overwriting existing atlas pages in `Letters::sync`, and skipped glyphs whose page is not yet allocated in `Letters::put`.
- In `draw_flat()`: live mode (`waits = false`) drains worker uploads *before* `collect` (zero wait, shows 1 frame sooner); shot mode (`waits = true`) collects, flushes once, and re-collects so every letter is present on shot 1.
- Fixed missing punctuation tofu box (`—`, `–`, `…`, `•`): `font_lookup.rs` now picks a cross-platform symbol/Latin fallback font from fontconfig directories alongside the Arabic fallback.
- **Real GPU proof** (`assets_proof letters`, 1280x720, game font in `fonts/` + Arabic + punctuation fallbacks):
  - Latin, Arabic, and mixed lines crisp at 12 px and 60 px, including em-dash `—` and Arabic joining/RTL.
  - First shot complete; live non-blocking update adding new Arabic glyphs (`"شكراً جزيلاً — تحديث مباشر 60px"`): 30 frames, `worst draw()=1541 us`, `live vs flushed RMSE=0.68`, `0` Vulkan validation messages.

### 3. Painted materials & 8 default ground looks
- Fixed invalid `| normal 1.0` modifier on `grass` in `crates/aero-assets/src/paint_tex.rs` (`DEFAULT_GROUND_RECIPES`).
- Exposed `Library::paint(recipe, size)` backed by `Assets::paint_pictures` (worker thread, BC7 albedo + BC5 normal + BC7 ORM, cached under `.aero/cache/pa/`).
- Wired `material image="paint:RECIPE"` in `draw.rs::material()` and default BC7/BC5 ground looks in `draw.rs::looks()` (falling back cleanly to `LOOKS` base colors while baking or without a game folder).
- **Real GPU proof** (`assets_proof ground`, 448 m x 448 m hills blending all 8 default looks + `paint:oak planks=4 wear=0.3` and `paint:brick wear=0.2` cubes):
  - 30 `.atex` files created in `.aero/cache/pa/` (24 ground + 6 cubes).
  - Visually verified near (`ground_near.png`), 20 m (`ground_20m.png`), and 200 m (`ground_200m.png`): crisp oak/brick cubes, natural blended hills, no visible tiling grid.
  - 200 m 0.5 m-shift RMSE (shimmer check): `1.41 / 255`.
  - `0` Vulkan validation messages.
- `material look=NAME` schema/mapping patch for shared files (`aero-script/src/components/mod.rs`, `aero-render/src/things.rs`) is in `engine/notes/patch-assets.diff`.

### 4. Compact clusters
- Tried and removed in commit `8906664` (`compact.rs` deleted; no leftover references). Done.

## Dual-compiler checks (`cargo aero check`)
- `aero-codec`: 18 passed (rustc + Rattle)
- `aero-model`: 17 passed (rustc + Rattle)
- `aero-font`: 47 passed (rustc + Rattle)
- `aero-cluster`: 10 passed (rustc + Rattle)
- `aero-assets`: 85 passed (rustc + Rattle)
- `aero-render`: 16 passed (rustc + Rattle)
- `aero-gpu`: 2 passed (rustc + Rattle)

## Known limits & patches for others
- `engine/notes/patch-assets.diff` contains:
  1. `material look=NAME` field on `aero-script/src/components/mod.rs` and lookup in `aero-render/src/things.rs` (mapping to `paint:` recipes).
  2. Removing cyclic `[dev-dependencies]` from `crates/aero-paint/Cargo.toml` (only used by `examples/paint_check.rs` and `vs_glslang.rs`), which currently causes Rattle to fail `cargo aero check aero-paint` with `error: a dependency has this crate's name` due to `aero-render -> aero-assets -> aero-paint`.
- `aero shaders --validate` fails on `render/glass.comp.glsl [("RAYS", "1")]` with an `OpPhi` predecessor count mismatch inside `aero-shader` (not triggered by our GLSL: all 7 edited shaders pass `glslangValidator` + `spirv-val --target-env vulkan1.3 --scalar-block-layout`).
- In mixed RTL+LTR lines (e.g. `"مرحبا بالعالم — نص عربي 60px"`), Arabic+Latin run seam spacing is slightly tight between `"مرحبا"` and `"60px"`.
- `EXT_meshopt_compression` `TRIANGLES` (`0xE1`) and KTX2 supercompression limits remain as recorded in Round 5.

## Cutting shapes (27 December 2026)

There is one way to cut now (`boolean_fast.rs`): only triangles that touch are cut, each by those that it meets. The older one with a tree of planes, which small shapes used, left shards where sides lay on each other, and is gone. What helps it: coordinates that are a round number but for the last digit become that number if three corners share it (a wall), and corners on either side of a rounding are still one. Where three sides meet at angles of a few degrees, slits of 0.1 mm can remain; draw it differently rather than fight that.

Normals after a cut (`recompute_normals_crease`): a flat side counts once and with its whole area, into however many triangles it was cut. So doors stay flat and only narrow faces beside them bend the light. This holds for any number of triangles; above 1,500 all edges used to be smoothed away.

`SHAPE_VERSION` in `aero-assets/src/cache.rs`: raise it when words make other models than before, or games keep showing the ones they have made earlier.
