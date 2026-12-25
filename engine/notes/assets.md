# Area: files & assets (`aero-codec`, `aero-model`, `aero-font`, `aero-assets`)

Date: 2026-12-25 (Round 3).
Machine: AMD Ryzen 5 8645HS (12 logical threads), Linux x86-64, rustc (`-Ctarget-cpu=x86-64-v3`).
Rattle status: **Rattle has not checked round-3 changes yet** (Rattle SDK is missing in this environment).

## What works & verified

### `aero-font`
- Copied from rescued `/home/amrhares/engine-work/incomplete/aero-font` and restored `raster.rs`, `ucd_join.rs`, and `ucd_lb_a.rs`.
- `ucd_join.rs` (232 lines) and `ucd_lb_a.rs` (271 lines) match `/home/amrhares/engine-work/original/aero-font/src/` byte-for-byte (generated from Unicode 16.0 UCD).
- `raster.rs` (192 lines) fixes left-clipped winding accumulation (`area[row]` missed edges left of pixel 0 in the original) and guards non-finite/zero-size inputs.
- Fixed `linebreak.rs` `wrap_lines` checking `BreakOpportunity::Mandatory` before `width > max_width`.
- Verified with `tests_hard.rs` (47 total tests passing): Arabic joining/marks/mixed BiDi vs `hb-shape`, metrics/bounds vs `fontTools`, UAX #14 examples, and damaged `glyf`/`gvar`/`GSUB`/`GPOS` fonts.

### `aero-codec`
- Hashes (`crc32`, `adler32`, `hash64` XXH64, `sha256`), DEFLATE/zlib/gzip, `ALZ1`, RFC 8259 JSON, PNG read/write, baseline+progressive JPEG read, HDR read, TGA read, WAV read/write, Ogg Vorbis read/stream, BC1/3/4/5/7 encode/decode, sRGB/linear/normal mip chains.
- Split BC7 shared helpers into `bc7_common.rs` (294 lines) alongside `bc7.rs` (449 lines), removed dead `subset_bbox_err`.
- BC7 speedups: solid-block fast path, 4-iteration PCA, projection index binning (`{est-1, est, est+1}`), skip Mode 5 on opaque blocks, max-variance rotation only in Mode 5, XOR+popcnt Mode 1 partition ranking (luminance + max-range channel, top 2 partitions) with winner-only least-squares refinement, Mode 6 LS refinement when `err > 512`, `grain = 64 * 16`.

### `aero-model`
- Upgraded `process.rs` (377 lines) and split `quantize.rs` (190 lines):
  - `weld_vertices` normalizes `-0.0` to `+0.0`.
  - `compute_tangents` splits vertices where corners disagree on handedness sign (`w = +-1`).
  - `optimize_vertex_cache` uses Forsyth 32-entry cache scoring (replaces naive DFS).
  - `quantize_mesh` / `QuantizedMesh` packs `i16x3` positions, octahedral `snorm16x2` normals/tangents + sign, `u16x2` UV0/UV1, `u8x4` colors (>2x vertex shrinkage).
- Added `import.rs` (227 lines): `DrawPart` (per primitive with material, vertex colors, skin, morphs, world transform, `flip_winding` on negative-determinant non-skinned nodes), `MaterialImages`, `Model::node_names()`, `clip_names()`, `bone_names()`, `all_bone_names()`, `extract_parts()`, `material_images()`, `read_safe_relative()` (canonicalized + symlink escape check + 64 MiB cap), `fs_asset_loader`, `load_gltf_path`, `load_obj_path`, `load_image_bytes`.
- Added primitive attribute length and index bounds validation in `gltf.rs`.
- Added `tests_import.rs` covering skins, morphs, sparse accessors (including omitted base `bufferView`), negative scales (uniform, single-axis, double-neg, matrix, skinned), multi-primitive vertex colors & textures, external `.bin`/`.png` loading, symlink escape rejection, Forsyth cache win, seam splitting, `-0.0` welding, and compact quantization.

### `aero-assets` (new crate)
- `Assets::new(folder, cache)`, non-blocking `get(name) -> Handle` (stand-in immediately, background dispatcher thread driving `aero_jobs::Pool`), `poll()`, `wait_idle()`, `pin()`/`unpin()`, `set_budget_bytes()`.
- `FolderIndex`: recursive scan, lookup with/without extension in any subfolder, case-insensitive fallback, sidecar preference (`.mtl`/`.bin` ignored only when a primary asset shares the bare stem), clash detection, Levenshtein near-name suggestions.
- Content-based sniffing (`sniff.rs`): `glb`, `gltf`, `obj`, `png`, `jpg`, `hdr`, `tga`, `wav`, `ogg`, `ttf`, `otf`, `proc`, `json`, `level` — ignores file extensions; actionable errors (`what went wrong. Fix: ...`).
- Versioned content+deps hash cache (`cache.rs`): `ACOK` BC7/BC5/BC4+mips textures, `ACOK` primary mesh clusters, `ALZ1`-compressed f32 PCM audio, pre-baked ASCII R8 SDF font atlases, 4-map procedural bundles, JSON, levels. Atomic `.tmp` writes; degrades gracefully when cache is unwritable/full.
- Hot reload (`manager.rs`): 50 ms background watcher using Unix `ino` + `ctime_nsec` + `mtime` + `len`; detects change, atomic replace, and removal within 300 ms; broken new versions keep the old working asset alive and record the error. Mid-read changes retry up to 3 times.
- Dynamic `SpriteAtlas` (RGBA8 shelf packer) and `DynamicSdfFont` implementing `aero_draw::SdfFont` with real `aero_font::Font` outlines, runtime MSDF->R8 packing, and `shape_text` (Arabic joining, marks, BiDi).
- Seamless periodic procedural material DSL (`proc_tex.rs`): `noise`, `bricks`, `planks`, `stone`, `scratches`, `moss`, `rust` outputting `albedo`, wrap-Sobel `normal`, `roughness`, and `height` together (sampled at pixel centers `(x+0.5)/s`).
- `APCK` pack builder and Unix `mmap` reader (`pack.rs`) with `hash64` + `sha256` verification (archive and per-entry); heap fallback outside Unix or under `rattle`.
- Short agent import reports (`report.rs`), e.g. `robot.glb: 1 part, 48,200 triangles, 41 bones, 2 textures missing: skin.png, bump.png`.

## Measured numbers (release, `-Ctarget-cpu=x86-64-v3`, 12 threads)

### BC7 before vs after (`1024x1024`)
| Image | Before ms | After ms | Speedup | Before PSNR | After PSNR |
|---|---:|---:|---:|---:|---:|
| `grad` | 93.05 | 7.83 | 11.9x | 51.41 dB | 49.20 dB |
| `noise` | 103.01 | 37.35 | 2.8x | 21.83 dB | 21.88 dB |
| `edges` | 22.51 | 3.21 | 7.0x | 54.15 dB | 54.15 dB |
| `alpha` | 29.55 | 20.94 | 1.4x | 46.41 dB | 46.41 dB |
| Total | 248.12 | 69.33 | 3.6x | — | — |

### `aero-assets` 200-file mixed folder (80 PNG, 40 WAV, 30 GLB, 20 proc, 20 JSON, 10 level)
- **Cold start:** `154.8 ms` (200/200 ready, `hits=0, misses=200`)
- **Warm start:** `22.4 ms` (200/200 ready, `hits=200, misses=0` — **6.9x faster**)

## Known limits & weak spots
- `ModelAsset` caches `cooked_primary` `ACOK` clusters on disk; full multi-primitive `Model` metadata (nodes/clips/skins/morphs/materials) is still re-parsed on warm start from source bytes.
- `aero_jobs::Pool` is fork-join only (`run`/`slices`), so `aero-assets` runs one background dispatcher thread + one 50 ms watcher thread that drive `Pool`.
- `DynamicSdfFont::atlas_r8()` returns `&[u8]` against a fixed-capacity page (`512x512` default) with no page eviction/resize once full.
- `proc_tex` encodes `normal` from Sobel height only (no AO/curvature output), and `bricks`/`planks` use fixed mortar/seam widths.
- `aero-font` MSDF uses sampled curves without overlap error correction; `tests_hard.rs` is 623 lines (over the 500-line target).
- `aero-render` has not been updated yet (owned by another agent); exact patches are listed in the handoff report.
- Rattle has not checked round-3 edits (`aero-font`, `aero-codec`, `aero-model`, `aero-assets`), including `extern "C"` `mmap`/`munmap` under non-`rattle` cfg in `pack.rs`.
