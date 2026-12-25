# Interface area notes (`aero-shader`, `aero-draw`, `aero-fx`, `aero-ui`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), NVIDIA GeForce RTX 4050 Laptop GPU, Linux.
Updated: 2026-12-25 (Round 2).

## Status

All four crates pass `cargo test` cleanly with zero failures (and `aero-shader` passes `.aero/borrowed/usr/bin/spirv-val` on all 19 engine shaders and all feature shaders, both optimized and unoptimized):
- `aero-shader`: **18/18 unit tests + 1 doc-test passed** (0.25s), including 19 engine `shaders/*.glsl` w/ `shaders/aero.glsl`, 197+ feature shaders, 20,000 random source-damage fuzz tests (0 panics), and 500 random compute opt-vs-unopt CPU tests.
- `aero-draw`: **2/2 unit tests passed** (0.01s), plus `examples/game_ui.rs` (1280x720 game HUD, CPU/GPU parity, 3D depth occlusion, 100k sprite bench) and `examples/shader_diff.rs` (2,000-program differential test on RTX 4050).
- `aero-fx`: **4/4 unit tests + 1 doc-test passed** (0.04s), plus `examples/fx_showcase.rs` (all 12 presets x 3 moments, ribbons/beams, reversed-Z depth collision, CPU/GPU parity, 1M-particle GPU sim bench).
- `aero-ui`: **61/61 unit tests + 1 doc-test passed** (0.00s).

Rattle compiler is not installed in this internal-drive copy (`.aero/sdk/rattle` absent). None of Round 2's changes (`aero-shader`, `aero-ui`, `aero-fx`) or the new `aero-draw` crate have been checked by Rattle.

## Measured Numbers (release, RTX 4050 Laptop GPU, 2026-12-25)

| Area | Scenario | Measured | Budget |
|---|---|---|---|
| `aero-shader` | 2,000 random compute programs (`cpu == gpu_unopt == gpu_opt`) | **0 mismatches** in 2.04s | 0 |
| `aero-shader` | Optimizer word count (2,000 random compute programs) | **1,171,940 -> 876,544 (25.2% smaller)** | — |
| `aero-shader` | Optimizer word count (19 engine shaders) | **19.2%–40.9% smaller** (0% on tiny `cluster.frag`) | — |
| `aero-shader` | Round 1: 491-line compute compile (29,476 words, opt) | **4.745 ms/compile** | < 5.0 ms |
| `aero-draw` | `aero-ui` `DrawList` parity (CPU rasterizer vs GPU) | **mean 0.036/255, max 1/255** | < 1/255 |
| `aero-draw` | 100,000 sprites (1920x1080, single pass, single pipeline) | **0.603 ms median** (0.602–0.611 ms) | < 1.0 ms |
| `aero-draw` | 3D world sprite & label reversed-Z depth occlusion | **left hidden = false, right visible = true** | pass |
| `aero-fx` | 1,000,000 particles GPU sim (grav+wind+drag+attractor+turb) | **0.613 ms median** (0.585–0.620 ms) | < 2.0 ms |
| `aero-fx` | Reversed-Z depth image collision test | **16/16 bounced, 16 `OnCollision` sub-events** | pass |
| `aero-fx` | CPU vs GPU sim parity (free-flight forces/attractor/drag/spin) | **max pos error 0.000000** | < 1e-3 |
| `aero-ui` | Round 1: 10,000-row virtual list + 20 buttons | **8.0 us / 26.9 us / 5.0 ns** | unchanged ≈ 0 |

## Key Round 2 Fixes

- `aero-shader`:
  - **`opt_mem2reg.rs` literal-operand corruption**: `mem2reg` rewrote literal operands (such as `OP_EXT_INST` opcode ID `GLSL_F_MAX = 40` -> SSA ID `80` `GLSL_N_MAX`), causing 160/2,000 CPU/GPU mismatches. Reused `opt::is_lit_operand` in `opt_mem2reg.rs` -> **0/2,000 mismatches**.
  - **SPIR-V 1.6 `spirv-val` fixes**:
    - `CAP_SHADER_LAYER = 69`, `CAP_SHADER_VIEWPORT_INDEX = 70` (was 5379/5380).
    - `CAP_DERIVATIVE_CONTROL = 51` for `dFdxFine`/`Coarse`, `dFdyFine`/`Coarse`, `fwidthFine`/`Coarse`.
    - `CAP_INTERPOLATION_FUNCTION = 52` for `interpolateAt{Centroid,Sample,Offset}`.
    - Redeclared `gl_FragDepth` emits `BuiltIn FragDepth` (not `Location 0`) + `ExecutionMode DepthReplacing`.
    - `emit_tex.rs::emit_const_tex_offset` emits `OpConstantComposite` for `ConstOffset` even with `optimize: false`.
    - `samplerBuffer` / `DIM_BUFFER` emits raw `OpTypeImage` (not `OpTypeSampledImage`) per SPIR-V 1.6.
- `aero-draw` (new crate): single-pass, single-pipeline, bindless vertex-pulling 2D renderer on `aero-gpu` (AA rounded boxes/borders/shadows/gradients/circles/arcs/thick lines/triangles/ear-clipped paths/images/nine-slices/clips/transforms, SDF text via `SdfFont` trait with outline/glow/shadow, 100k+ sprites, 3D world labels/sprites with reversed-Z depth occlusion, `aero-ui` `DrawList` bridge).
- `aero-fx`: full GPU compute spawn/sim/depth-collision/bitonic-sort/billboard/ribbon/beam runtime (`gpu_fx.rs`, `gpu_shaders.rs`, `gpu_types.rs`) plus 8 procedural 4x4 RGBA8 flipbook generators (`flipbook_gen.rs`). Fixed descending `smoothstep(hi, lo, x)` bug in `flipbook_gen.rs` that inverted masks, added mitered/averaged vertex normals + flip-guard + end-cap fades in ribbon/beam shaders, and tuned preset shapes/sizes/colors after inspecting all 12 preset contact sheets and `fx_ribbons_beams.png`.
- `aero-ui`: expanded to 61 unit tests; fixed software rasterizer gaps (`Transform2D`, images, nine-slices, backdrop blur pass ordering, glyph underline, AA paths/gradients/shadows, blend modes), `TextFieldState::move_cursor` multi-step Unicode motion, arrow-key caret handling, and corner-touching grid pad focus tie-breaking.

## Honest Limitations / Not Yet Done

- **Rattle**: `.aero/sdk/rattle` is missing in this copy; none of Round 2's code or `aero-draw` has been verified with `cargo aero check`.
- `aero-shader`:
  - Uses `GLSL450` memory model (avoids requiring `vulkanMemoryModel`).
  - `shader_diff` ran 2,000 programs on RTX 4050 only (not Radeon 760M or llvmpipe in Round 2).
  - Benign `aero-gpu` dead-code warnings (`Trash::Structure`) and `examples/bench` target-name collision across `aero-shader`/`aero-ui`/`aero-fx` remain unchanged (out of scope).
- `aero-draw`:
  - Single fixed premultiplied blend-state pipeline supports `Normal` and `Additive` blending; `Multiply`/`Screen` modes are flagged in `ui_bridge.rs` but not implemented in one fixed-blend pipeline.
  - `DrawList.blurs` (backdrop blur) is not yet executed on GPU in `aero-draw`.
- `aero-fx`:
  - 1M-particle benchmark measures the compute simulation step (`0.613 ms`); depth-sorted rendering uses bitonic sort capped at `65,536` active particles per emitter (`sort_cap`).
- Files over the 500-line soft target (can be split in a later cleanup pass):
  - `aero-shader/src/`: `interp.rs` (1020), `emit_decl.rs` (795), `emit_expr.rs` (794), `emit_ops.rs` (768), `emit.rs` (655), `emit_builtin.rs` (627), `pp.rs` (544), `validate.rs` (512).
  - `aero-ui/src/`: `tests_suite.rs` (842), `layout.rs` (532).
  - `aero-fx/src/`: `gpu_fx.rs` (787), `gpu_shaders.rs` (754).
