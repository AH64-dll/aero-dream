# Area: assets (`aero-codec`, `aero-model`, `aero-font`)

Date: 2026-12-25.
Machine: AMD Ryzen 5 8645HS (12 logical threads), Linux x86-64, rustc + Rattle (`-Ctarget-cpu=x86-64-v3`).

## What works & verified

### `aero-codec`
- Hashes/checksums: CRC-32 (slice-by-8), Adler-32, SHA-256 (verified byte-for-byte against `/usr/bin/sha256sum`), XXH64 `hash64`.
- Compression:
  - RFC 1951 DEFLATE decompress (64-bit LSB bit buffer + 2-level 10-bit Huffman table) and compress (levels 0..=9, dynamic Huffman, package-merge length limiting, hash chain + lazy matching). Verified both ways against Python `zlib` and `gzip`.
  - zlib (RFC 1950) and gzip (RFC 1952, concatenated multi-member + FHCRC/FEXTRA/FNAME/FCOMMENT).
  - Own fast LZ container `ALZ1`: 24-byte header (`magic`, `flags`, `raw_len`, `hash64(payload)`), LZ4-style byte tokens, verified and unchecked decompress paths.
- JSON: RFC 8259 parser with exact 1-based line/column errors, nesting depth limit, UTF-16 surrogate pairs, deterministic ordered `Object(Vec<(String, JsonValue)>)`, compact and pretty writer.
- Images (all decoders enforce `max_bytes` and checked dimensions):
  - PNG read (color types 0, 2, 3, 4, 6; bit depths 1, 2, 4, 8, 16; Adam7 interlacing; `PLTE`; `tRNS`; `sRGB`; CRC-32 check on every chunk) and write (8-bit Gray, GrayAlpha, RGB, RGBA with adaptive per-row filter choice). Verified 0-diff against Pillow.
  - JPEG read: baseline (SOF0) and progressive (SOF2), 4:4:4 / 4:2:2 / 4:2:0 / grayscale / 4-channel Adobe APP14 CMYK/YCCK, DRI/RSTm, bilinear (triangle) chroma upsampling. Compared vs Pillow on 6 real fixtures (`max_diff <= 3`, `mean_diff <= 0.26`).
  - Radiance HDR (`.hdr`) read: uncompressed, old RLE, adaptive new RLE, `+Y/-Y`, `+X/-X`, exposure header.
  - TGA read: uncompressed and RLE (color-mapped, true-color 15/16/24/32-bit, grayscale 8/16-bit, origin flips).
- Audio:
  - WAV read/write: 8, 16, 24, 32-bit PCM and 32-bit IEEE float, plus `WAVE_FORMAT_EXTENSIBLE` read.
  - Ogg Vorbis I read (whole-file and incremental `OggVorbisStream` pushing arbitrary byte chunks): Ogg CRC-32, codebooks, Floor 0 and Floor 1, Residue 0/1/2, polar coupling, fast radix-2 IMDCT, overlap-add, EOS granule trimming. Verified vs `ffmpeg -c:a libvorbis`: mono 44.1 kHz `max_diff=0.00030 rmse=0.000208`, stereo 48 kHz `max_diff=0.00033 rmse=0.000217`.
- Block textures & mip chains:
  - BC1 (PCA + LS refinement + optional 1-bit cutout alpha), BC3, BC4, BC5, and BC7 (modes 1, 5, and 6 with 64-partition bbox pre-ranking, rotation search, p-bits). Parallel over blocks via `aero_jobs::Pool::slices` (deterministic bit-identical output regardless of thread count).
  - Decoders for BC1, BC3, BC4, BC5, and BC7 (all modes 0..=7).
  - Mip chains down to `1x1` with proper sRGB<->linear averaging and normal-map renormalization.

### `aero-model`
- glTF 2.0 (`.gltf` and `.glb`): scenes, nodes (TRS + matrix), meshes, all accessor component/value types (`SCALAR..MAT4`, normalized ints, stride, **sparse** overrides), PBR materials + `KHR_materials_transmission`, `KHR_materials_clearcoat`, `KHR_materials_emissive_strength`, `KHR_texture_transform`, `KHR_materials_unlit`, skins, morph targets, animations (`STEP`, `LINEAR`, `CUBICSPLINE`), cameras, `KHR_lights_punctual`, base64 data URIs, GLB binary chunk, external URI callback.
- OBJ + MTL importer (negative indices, n-gon fan triangulation, `mtllib` path check).
- Path safety (`safe_asset_path`): rejects empty, NUL, leading `/` or `\`, backslashes, drive/scheme `:`, and `..` traversal before and after percent-decoding.
- Mesh processing: vertex welding, area-weighted normals, MikkTSpace-compatible tangents (splits corners disagreeing in handedness), Forsyth 32-entry vertex cache optimization (`ACMR=0.96`), first-use vertex fetch reordering, quantized vertex packing (`i16x3` pos + octahedral `snorm16x2` normal/tangent + `u16x2` UV0).
- Simplification: Garland-Heckbert QEM (`[f64; 10]`) preserving borders/UV seams/locked vertices, rejecting normal flips, blending & renormalizing top-4 skin weights.
- Clusters & hierarchy: meshlets (`<= 64` verts, `<= 124` tris) with sphere, AABB, normal cone cutoff; Nanite-style cluster group DAG welding coincident positions inside groups and locking exact boundary positions outside groups, monotonic rising `error`/`parent_error`. Verified `0` open edges (watertight) across every unique error threshold cut on a closed sphere.
- `ACOK` cook format: 64-byte header (magic, version, kind, flags, payload len, XXH64, SHA-256), 16-byte aligned little-endian sections, `-0.0` normalized to `+0.0`, optional `ALZ1` compression, bit-deterministic output, direct byte-slice views without per-element parsing.

### `aero-font`
- SFNT / TTC: `head`, `hhea`, `maxp`, `hmtx`, `cmap` (formats 4, 6, 12), `kern` (formats 0, 2).
- Outlines: `glyf` (simple + composite with scale/2x2/XY offsets and recursion limit), CFF1 and CFF2 Type 2 charstrings (local/global subrs, hint masks, flex ops, CFF2 `vsindex`/`blend` + `ItemVariationStore`).
- Variable fonts: `fvar`, `avar`, `gvar` (shared/private tuples, phantom points, contour IUP interpolation), plus CFF2 variable outlines. Exact outline bounds verified against `fontTools` on `NotoSans-Regular.ttf`, `SourceCodePro-Regular.otf`, `Cantarell-VF.otf`, and `NotoNaskhArabic[wght].ttf`.
- Unicode 16.0 compact range tables generated from `/usr/share/unicode/ucd`: BiDi class (`ucd_bidi_a`/`b`), mirroring (`BIDI_MIRRORS`), Arabic joining types (`JOINING_TYPE`), BMP Line_Break classes (`ucd_lb_a`/`b`).
- BiDi (UAX #9: explicit embeddings/isolates, W1-W7, N1-N2, I1-I2, L1-L2 visual runs, mirroring) and Line Breaking (UAX #14 + greedy wrapper).
- OpenType shaping: `GDEF` glyph class / mark attachment class, `GSUB` (types 1..=8 including Extension 7 & Reverse Chaining 8), `GPOS` (types 1..=6, 8, 9 including cursive, mark-to-base, mark-to-lig, mark-to-mark), two-stage Arabic shaping (`isol`/`init`/`medi`/`fina` before `rlig`/`liga`), RTL mark attachment chain root offset adjustment, legacy `kern` fallback. Verified exact glyph ID, advance, and x/y offset match against `hb-shape` on Latin (`"AV office"`) and Arabic (`"لا"`, `"مرحبا"`, `"بِسْمِ"`, `"السلام عليكم"`, `"الله أكبر"`, `"مدرسة"`).
- Rasterization: exact analytic scanline-trapezoid coverage rasterizer, and 3-channel MSDF generator with sharp-corner edge coloring, pseudo-distance, and nonzero winding sign.

## Design choices & known limits

- `ALZ1` hashes the compressed payload with XXH64 inside `lz_decompress` (and offers `lz_decompress_unchecked` for already-verified buffers).
- `aero-codec` DEFLATE keeps a fixed 32 KiB sliding window with lazy matching and exact package-merge code length limiting. zlib preset dictionaries (`FDICT`) return `Unsupported`.
- PNG writes 8-bit `Gray`, `GrayAlpha`, `Rgb`, `Rgba` (not indexed `PLTE` encoding). All PNG color types and bit depths (1/2/4/8/16) and Adam7 interlacing are decoded.
- `aero-codec` JPEG decoder supports baseline SOF0 and progressive SOF2 8-bit; lossless/arithmetic SOF modes return `Unsupported`.
- `aero-codec` Ogg Vorbis `floor1_db` uses the analytic exponential step (`-139.5/255 dB`), giving ~0.0002 RMSE vs `libvorbis` reference.
- `aero-model` QEM picks the best of `{u, v, midpoint}` rather than solving a singular 3x3 linear system directly; fast, numerically safe, never shoots vertices to infinity.
- `aero-model` `ACOK` currently cooks mesh geometry, normals, tangents, UV0, indices, clusters, and mip-chained textures (materials/skins/animations remain in `Model`).
- `aero-font` `GSUB` context format 1/2 (type 5) is not implemented (format 3 and all ChainContext formats 1/2/3 are implemented). `GPOS` type 7 (context) is omitted (type 8 ChainContext format 3 + types 1..=6, 9 are implemented). `glyf` composite point-matching offsets use `(0, 0)` fallback instead of point-lookup alignment.
- `aero-font` Line_Break table covers the BMP (`<= 0xFFFF`); SMP defaults to `AL`. `bidi` tables cover the full Unicode range.
- `aero-font` MSDF uses sampled+refined closest-point distance on quadratic/cubic segments instead of analytic cubic-root solving, and has no post-pass error correction for overlapping contour intersections.
- No Rattle compiler issues required workarounds across any of the three crates (`cargo aero check` passed on the first run).

## Benchmarks (release, `-Ctarget-cpu=x86-64-v3`, 2026-12-25)

### `aero-codec` (2 MiB realistic pseudo-source text, ~19.8% zlib ratio / 39.3% ALZ1 ratio)
| Benchmark | Result |
|---|---|
| `crc32` | 2518.8 MB/s |
| `hash64` (XXH64) | 3109.1 MB/s |
| `sha256` | 378.4 MB/s |
| `alz1 comp` | 309.9 MB/s (39.3%) |
| `alz1 decomp` (with hash64) | 1212.7 MB/s |
| `alz1 rawdec` | 1491.7 MB/s |
| `deflate l6` | 30.2 MB/s (19.8%) |
| `inflate` | 821.9 MB/s |
| `zlib decomp` (with Adler-32) | 702.1 MB/s |
| `bc1 1024x1024` (12 threads) | 2.40 ms (524,288 bytes) |
| `bc7 1024x1024` (12 threads) | 84.92 ms (1,048,576 bytes) |
| `png dec 1024x1024` | 22.92 ms |

(Also measured on 2 MB of actual concatenated `.rs` files in `engine/crates/`: `alz1 decomp` 1268.2 MB/s, `alz1 rawdec` 1586.4 MB/s, `deflate l6` 50.5 MB/s at 22.9% vs Python zlib 22.7%, `inflate` 578.2 MB/s, `zlib decomp` 505.3 MB/s.)

### `aero-model` (6,016-triangle closed sphere)
| Benchmark | Result |
|---|---|
| `cache+fetch` | 3.16 ms (ACMR=0.96) |
| `simplify -> 3008 tris` | 3.19 ms (err=0.00029) |
| `cluster DAG` (14 levels, 236 clusters) | 22.32 ms |
| `cook_model` (ALZ1) | 2.21 ms (242,987 bytes) |
| `CookedModel::load` (SHA-256 + hash64 + ALZ1) | 0.92 ms |

### `aero-font` (`NotoNaskhArabic[wght].ttf`)
| Benchmark | Result |
|---|---|
| `parse` | 0.03 ms |
| `shape Arabic` (200x 5-word phrase) | 3.52 ms (~17.6 us/phrase) |
| `coverage 48x48` (50x) | 0.28 ms (~5.6 us/glyph) |
| `msdf 48x48` (1x) | 8.90 ms |

## Rattle notes (`symptom -> fix`)
- No Rattle-specific refusals hit in `aero-codec`, `aero-model`, or `aero-font`. Avoiding `HashMap`, `core::arch`, `f32` trig methods, and `unsafe` pointer sharing across threads (using `aero_jobs::Pool::slices` and `BTreeMap`) kept both compilers aligned.

## Verification
- `cargo aero check aero-codec aero-model aero-font`:
  - `rust 28 passed` (25 unit tests + 3 doc tests)
  - `rattle aero-codec 14 passed, 0 failed`
  - `rattle aero-model 6 passed, 0 failed`
  - `rattle aero-font 5 passed, 0 failed`
