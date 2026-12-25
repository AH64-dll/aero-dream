# Area: assets (`aero-codec`, `aero-model`, `aero-font`, `aero-cluster`, `aero-assets`, `aero-render/src/textures.rs`)

Date: 2026-12-25 (Round 5).
Machine: Linux x86-64, rustc + Rattle SDK (`.aero/sdk`), release builds (`CARGO_INCREMENTAL=0`, `target/assets`).
Workspace: `/home/amrhares/engine-work/now-agents/engine` (moved after `/dev/sda1` disconnected read-only).

## Changed `aero-render` files
- `crates/aero-render/src/textures.rs` (ONLY file edited directly in `aero-render`).
- All other `aero-render` and shader changes (`data.rs`, `draw.rs`, `flat.rs`, `shaders/render/frame.glsl`, `shaders/render/surface.comp.glsl`) are in `engine/notes/patch-assets.diff` (`git apply --check`: OK).

## What was built & measured

### A. GPU-steered texture streaming
- Rewrote `crates/aero-render/src/textures.rs` to use `aero_assets::TextureStreamer`:
  - Base tails (`<= 64x64`) load first on a background thread; no eager read of full mips `0..first`.
  - Triple-buffered `Memory::Readback` ring (`prepare_feedback` / `consume_feedback`): 1 `u32` per 8x8 tile `(tex_id << 8) | mip` rotating sample per frame, read back 2 frames later with zero CPU wait.
  - Per-frame budget: `256 MiB` default VRAM cap, `16 MiB` upload cap, **`500 us` CPU upload budget per frame** (when not waiting).
  - Newly promoted mips fade in smoothly via per-texture `min_lod` (`1.0 -> 0.0` at `-0.125/frame`).
  - Streamed mip buffers above the tiny base tail are freed from CPU RAM immediately after GPU upload and re-read per slice from `.atex` on promotion.
- **2 GB in 256 MB test** (`aero-assets::stream::tests_2gb`): `1,536` x `1024x1024` BC7 textures (**2.00 GB** full chains), **peak `114.3 MB / 256 MB`**, `320` uploads, `0` evictions, all `40/40` visible textures reached mip `0`.
- **Real GPU check:** `scripts/try.sh target/assets/scene-street fast builder "step 5t; shot 640"` exited `0` with Vulkan validation (`640x360` rendered cleanly).
- Shader feedback + `min_lod` clamp wiring is in `engine/notes/patch-assets.diff`.

### B. Memory & quantized geometry (`aero-cluster/src/compact.rs`)
- Added `CompactVertex` (**12 B**: `u16x3` cluster-box position, `snorm8x2` octahedral normal, `u16x2` cluster-box UV), `CompactCluster` (**112 B**, 16 B scalar aligned), and **3 B/tri** packed indices (`u32` words with 1 pad word), eliminating the separate `corners` indirection array.
- Round-trip accuracy on all 5 shapes: position error `< 1e-3 m`, normal error `< 2.0 deg`, UV error `< 1e-3`, exact triangle index match.
- Measured 10,000,000-triangle GPU byte breakdown (`print_10m_memory_breakdown`):

| Shape (10M tris) | Uncomp MB (v / cl / cr / t) | Compact MB (v / cl / t / skin) |
|---|---:|---:|
| `rock` | `175.8` (88.5 / 13.3 / 35.9 / 38.1) | **`153.2`** (107.7 / 16.9 / 28.6 / 0.0) |
| `building` | `351.6` (230.5 / 21.7 / 61.2 / 38.1) | `301.2` (183.7 / 27.6 / 28.6 / 0.0) |
| `skinned_tube` | `183.2` (98.8 / 12.4 / 33.9 / 38.1) | `281.4` (101.6 / 15.8 / 28.6 / 135.5) |

- Note: `building` and `skinned_tube` exceed 250 MB when vertices/colors/skin are duplicated per cluster (without deduplicating shared vertices or packing joints/weights to `u8x4`); `rock` (typical organic/static mesh) is **153.2 MB** (< 250 MB).
- `frame.glsl` compact unpack structs/helpers are included in `engine/notes/patch-assets.diff`; shader readback timing delta vs unpatched was not benchmarked on GPU because `mesh.rs` / `cluster.glsl` / `surface.comp.glsl` compact switch is not yet applied to the live shared tree.

### C. Loading, importing, KTX2/DDS, hot-swap, fuzzing
- `aero-codec`: added `dds.rs` (DX9 `DXT1`/`DXT5`/`ATI1`/`BC4U`/`ATI2`/`BC5U` + DX10 `BC1`/`BC3`/`BC4`/`BC5`/`BC7`/`RGBA8` UNORM/SRGB + mips) and `ktx2.rs` (KTX2 2.0 `BC1`/`BC3`/`BC4`/`BC5`/`BC7`/`RGBA8`, clean error with byte offset on supercompression != 0).
- `aero-model`: added `meshopt.rs` (`EXT_meshopt_compression`: `ATTRIBUTES` v0/v1, `INDICES`, `TRIANGLES`, `OCTAHEDRAL`/`QUATERNION`/`EXPONENTIAL` filters), `EXT_mesh_gpu_instancing` (`Node::instances`), `KHR_materials_{ior,specular,sheen,volume}` (alongside existing `unlit`, `emissive_strength`, `transmission`, `clearcoat`, `KHR_texture_transform`, `KHR_mesh_quantization`, `TEXCOORD_0/1`, `COLOR_0`). Restored `obj.rs` from `HEAD` after USB drop and kept `instances: Vec::new()`.
- `aero-assets`: wired `AssetKind::Dds` and `AssetKind::Ktx2` in `types.rs`, `sniff.rs`, `convert.rs`, `manager.rs`, and direct BC/HDR handling in `model_tex.rs`. Added half-write reload retry scheduling in `manager_worker.rs` and test `hot_reload_half_written_file_keeps_old_then_swaps` (keeps old Ready asset + records error during partial write, swaps cleanly once completed).
- Mutation fuzzing (all passing, zero panics):
  - `aero-codec/src/tests_fuzz.rs`: 4,000 mutations each for PNG, JPEG, HDR, TGA, DDS, KTX2, WAV, Ogg, LZ, zlib, JSON + 1,500 random buffers.
  - `aero-model/src/tests_fuzz.rs`: 4,000 mutations each for glTF/GLB, OBJ, and meshopt (ATTRIBUTES/TRIANGLES/INDICES).
  - `aero-font/src/tests_fuzz.rs`: 2,000 mutations of built-in SFNT + hostile BiDi/Arabic/linebreak strings.
  - `aero-assets/src/tests_fuzz.rs`: 4,000 mutations each for `ATEX`, `APCK`, `AMOD`, and `detect_kind` + DDS BC7 end-to-end test.

### D. Speed
- **BC7 (`1024x1024`, 12 threads, `aero-codec` `bench_bc7_1024`):** rewritten with `aero_math::F32x8` SoA PCA/projection and faster Mode 5 alpha fitting:
  - Before: grad `7.22 ms` (`54.75 dB`), noise `37.42 ms` (`15.55 dB`), edges `0.81 ms` (`55.91 dB`), alpha `18.47 ms` (`43.01 dB`) — total **`63.91 ms`**.
  - After: grad `2.66 ms` (`54.53 dB`), noise `15.30 ms` (`15.80 dB`), edges `0.65 ms` (`55.91 dB`), alpha `3.79 ms` (`43.27 dB`) — total **`22.40 ms`** (**2.85x faster**; alpha 4.87x faster & +0.26 dB, noise 2.45x faster & +0.25 dB).
- **200 MB folder (`189.7 MB`, 150 files, `aero-assets`):** split `manager.rs` + `manager_worker.rs` with priority-sliced multi-core `Pool`, `yield_now()` between slices, `Condvar` shutdown, unique atomic temp filenames in `cache.rs::store_raw`, fast `hash64` warm check in `cache.rs`, bulk PCM copy in `cache.rs` (kept full SHA-256 on `AMOD` so every-byte damage test passes 100%).
  - Cold: **`2,820.8 -> 529.8 ms`** (**5.32x faster**).
  - Warm: **`219.5 -> 85.9 ms`** (`wait=63.1 ms`, under 100 ms target).

### E. Clusters (`aero-cluster`)
- Parallel multi-material bucketing in `cut.rs::parallel_sort_keys`.
- Stronger crease/silhouette normal weight and vertex-color border preservation (`simplify_math.rs`).
- Locked open boundary vertices in `simplify.rs::lock_edges` — fixed missing/triangle-clipped windows on `multipart_building`.
- **1,000,000 triangles (12 threads):** **`0.544 -> 0.524 s`** (well under 1.0 s).
- **5 shapes rendered visually** (`lod_compare_5shapes.png`, smooth normals, visually inspected):
  - `rock`: mid rmse `9.28`, hi `8.05` (silhouette preserved).
  - `blob`: mid rmse `1.55`, hi `4.20` (smooth & indistinguishable).
  - `building`: mid rmse **`0.00`**, hi **`0.00`** (all rectangular windows preserved).
  - `skinned_tube`: mid rmse `1.98`, hi `3.04`.
  - `foliage_cards`: mid rmse `15.22`, hi `16.61` (area ratio `1.00` across all levels).

### F. Fonts (`aero-assets/src/sdf_page.rs` + `notes/patch-assets.diff`)
- Visually inspected `font_8_to_400.png` (`"AV To Café مرحبا"` at 8, 16, 48, 128, 400 px) — caught and fixed inverted baseline offset `oy_em` in `sdf_page.rs` (`oy_em = -cell_top_y / upem`). Re-rendered and verified crisp, upright Latin + kerning + Arabic RTL shaping from 8 px to 400 px.
- Wrote `DynamicSdfFont` + `Font::builtin()` multi-page replacement patch for `aero-render/src/flat.rs` and `draw.rs` into `engine/notes/patch-assets.diff`.
- `DynamicSdfFont` 5,000-glyph stall test: max frame **`251 us`** (`shape=36 us`, `poll=251 us`).

## Honest limits & remaining gaps
- `building` (301.2 MB) and `skinned_tube` (281.4 MB) exceed 250 MB at 10M tris because `CompactCut` duplicates per-cluster vertices/colors/16 B skin attributes; vertex-chunk deduplication + `u8x4` skin packing will bring both under 250 MB.
- `mesh.rs` / `cluster.glsl` / `surface.comp.glsl` compact vertex readback and shader timing (`<= 3%`) and 2 GB-in-256 MB GPU-rendered `picture.py same` comparison need the orchestrator to apply `notes/patch-assets.diff` and finish wiring `mesh.rs`/`cluster.glsl`.
- `EXT_meshopt_compression` `TRIANGLES` (`0xE1`) is not yet roundtrip-tested against real `meshoptimizer`-encoded output (only `ATTRIBUTES` `0xA0`, `INDICES` `0xD1`, and fuzzing).
- `foliage_cards` shows visible card gaps when viewed much closer than its coarsest switch distance (`rmse 15-16` at close-up).
- KTX2 supercompression (BasisLZ/ZSTD) returns an actionable unsupported error.
