# Area: files & assets (`aero-cluster`, `aero-codec`, `aero-model`, `aero-font`, `aero-assets`)

Date: 2026-12-25 (Round 4).
Machine: AMD Ryzen 5 8645HS (12 logical threads), Linux x86-64, rustc + Rattle SDK (`.aero/sdk`).

## What was built & verified

### `aero-cluster` (new crate, no `aero-gpu`)
- Exact shader-matching bytes verified by layout assertions: `Vertex` (24 B), `Cluster` (88 B), octahedral `fold`/`unfold`, `corners`/`triangles` word arrays (`MOST_VERTICES = 64`, `MOST_TRIANGLES = 124`).
- Fast parallel deterministic cutting (`topology.rs`, `cut.rs`, `levels.rs`, `simplify.rs`, `simplify_math.rs`, `foliage.rs`) using `aero_jobs::Pool` with zero `BTreeMap` in hot paths; bit-identical output on 1 vs 8 threads.
- QEM + attribute-aware edge collapse: plane quadric + normal bend + UV seam lock/stretch + vertex color + skin weight divergence + signed volume preservation (optimal interior placement projected onto zero-volume-change plane).
- Skinned meshes keep normalized `[u16; 4]` joints + `Vec4` weights through all levels; multi-material meshes keep one material per cluster and lock cross-material borders; morph targets emit level 0 only (`morph_level0_only = true`); foliage cards thin spatially and widen surviving cards to keep covered area.
- Hostile tests: empty, NaN/Inf positions/attrs, bad indices, 1-triangle, zero-area, duplicate vertices, 4,096-tri vertex fan, 4-way non-manifold edges.

### `aero-codec`
- Added `pack_orm`, `generate_normal_and_orm_mips` (unnormalized normal pyramid + Toksvig variance in GGX roughness^4 space), `alpha_coverage`, and `generate_cutout_mip_chain` (Castaño 2x2 bilinear sub-texel coverage binary search).

### `aero-assets`
- **Cooked models (`AMOD` v1)**: single contiguous 16-byte-aligned blob storing GPU slices (`vertices`, `clusters`, `corners`, `triangles`, `cluster_materials`, optional `colors` u8x4, `joints` u16x4, `weights` u16x4) plus `parts`, `nodes`, `scene_roots`, `raw_matrices`, `skins`, `inverse_bind`, `materials` + texture names, sparse `morphs`, compact `clips` (48-bit smallest-three quats, normalized `u16` times), `missing_textures`, and UTF-8 `strings`.
  - Per-vertex storage: 24 B static (+4 B color, +16 B skin = 44 B max). Per-cluster overhead: 4 B (`cluster_materials`) above the 88 B shader `Cluster`.
  - Note: `aero_anim::CompressedClip` fields are private with no serde API, so `AMOD` stores its own compact quantized clips.
  - Damage tested: truncated at every byte `0..len` and flipped at every byte `0..len` — 100% rejected cleanly, including header reserved word.
- **Zero-parse warm start (`manifest.rs`)**: `ACMF` stat manifest checks source and dependency metadata (`len`, `mtime`, Unix `ino`, `ctime_nsec`). Warm start reads/parses zero source files and loads `AMOD` in one aligned read plus hash/bounds checks.
- **Texture streaming (`stream_tex.rs`, `stream.rs`)**: `ATEX` v1 places small base mips (`<= 64x64`) immediately after the CRC32-checked directory for frame-0 readiness, followed by independently seekable CRC32-checked finer mips. `TextureStreamer` supports `request(handle, wanted_mip, priority)`, `submit_gpu_feedback(&[(tex_id, mip)])`, byte budget, cooldown + promotion streak anti-thrashing, and gradual finest-mip eviction.
- **Textures**: BC7 sRGB (color + cutout alpha with coverage-preserving mips), BC5 linear (normals), BC7 linear (ORM, paired Toksvig helper `cook_normal_and_orm`), BC4 linear (single-channel masks/heights).
- **Renderer integration docs**: complete compiled example in `aero-assets/src/lib.rs` crate docs (`cargo test --doc -p aero-assets` passes).
- Dropped unused `examples/` directories from `aero-assets`, `aero-codec`, `aero-font`, and `aero-model`.

### `aero-font` + `DynamicSdfFont`
- Embedded built-in **Aero Sans** display font (`Font::builtin()`, 17,304 B raw TrueType, 192 glyphs covering ASCII + Latin-1 + `kern` table) built from our own parametric quadratic-Bezier outlines with zero overlapping contours, stored as base64 Rust data (no `include_bytes!`). Visually inspected at 12–112 px PNGs.
- Paged, growing, LRU-evicting `DynamicSdfFont` (`sdf_font.rs`, `sdf_page.rs`) with font fallback chain, BiDi/Arabic shaping, fast path for pure CJK ideograph runs, and background `aero_jobs::Pool` MSDF worker + budgeted `poll_uploads`.
- Split `aero-font/src/tests_hard.rs` (424 lines) + `tests_hard_b.rs` (222 lines) so `tests_hard.rs` is under 500 lines.

## Measured numbers (release, `-Ctarget-cpu=x86-64-v3`, 12 threads)

### `aero-cluster` 1,000,000 triangles
- **1.144 s** on 12 threads (`29,196` clusters, `15` levels; target < 1.5 s).

### `aero-cluster` five shapes (release)
| Shape | Time ms | Levels | Level tris -> coarsest | Max dist (nearest src vert) | Coarsest area ratio |
|---|---:|---:|---|---:|---:|
| `rock` | 21.51 | 7 | 6768 -> 5176 -> 3350 -> 1624 -> 104 | 0.0921 | 0.89 |
| `blob` | 30.94 | 7 | 6768 -> 5356 -> 3762 -> 2366 -> 104 | 0.0545 | 0.98 |
| `building` | 20.39 | 9 | 3512 -> 2466 -> 1891 -> 1737 -> 1681 | 2.6993 (flat panel vertex spacing) | 0.94 |
| `skinned_tube` | 18.78 | 7 | 4896 -> 3657 -> 2442 -> 1458 -> 74 | 0.0944 | 0.95 |
| `foliage_cards` | 25.59 | 6 | 640 -> 531 -> 322 -> 161 -> 20 | 0.8024 | 1.00 |

### `aero-assets` 200 MB folder (189.7 MB, 150 files: 60 TGA, 80 WAV, 10 GLB)
- **Cold start:** `5,321.3 ms`
- **Warm start:** `323.3 ms` (**16.5x faster**, 0 source parses)

### `TextureStreamer` (500 x 1024x1024 BC7 textures, 256 MB budget, 240 frames)
- Peak resident: **`256.0 MB`** (never exceeded budget).
- Uploads: `2,126`, evictions: `1,045`, alternating-phase churn (frames 20..120): `734` ops.
- Textures ever too coarse: `457 / 500`; coarse frames per texture: mean `30.9`, p95 `85`, max `87`.

### `DynamicSdfFont` (5,000 Latin + Arabic + CJK glyphs, 8 pages of 512x512, 24 px cells)
- Total: `2,742.8 ms` across `2,465` frames (`4,998` uploaded, `4` LRU evictions, `3,234` cached).
- Max frame-thread stall: **`598 us`** (`shape = 48 us`, `poll = 597 us`, target < 1,000 us).

## Honest limits & weak spots
- `building` max-distance metric measures vertex-to-nearest-source-**vertex**, not point-to-source-**triangle**, so flat simplified panels report `2.70` even though plane error is ~0.
- `building`'s small sharp-normal boxes stop simplifying at 1,681 tris because seam/corner protection preserves split cube normals.
- `aero_cluster`'s `parallel_sort_keys` falls back to single-threaded `sort_unstable` when a single mesh contains multiple material IDs (bucketed by material first would keep it parallel).
- `AMOD` uses its own compact quantized clip format rather than `aero_anim::CompressedClip` (private fields, no serde).
- `AMOD` clip `morph_weights` channels store raw f32 scalars; `Vec3` tracks store raw f32 keys (only rotations use 48-bit smallest-three packing).
- `DynamicSdfFont`'s pure-CJK fast path skips GSUB/GPOS; vertical/proportional CJK punctuation or complex Indic scripts still use full shaping.
- `aero-render` has not yet been switched over (orchestrator-owned).
- `aero-cluster`'s `tests.rs` `bench_one_million_triangles`, `aero-assets`'s `bench_200mb_folder_cold_and_warm`, and `dynamic_sdf_5000_glyphs_under_1ms_frame_stall` are marked `#[ignore]` so regular `cargo test` stays fast.
- `aero-font` MSDF still lacks overlap error correction on intersecting contours (Aero Sans avoids overlaps, third-party fonts may show minor corner artifacts).
