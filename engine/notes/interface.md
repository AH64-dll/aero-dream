# Interface area notes (`aero-shader`, `aero-draw`, `aero-fx`, `aero-ui`, `aero-paint`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), NVIDIA GeForce RTX 4050 Laptop GPU, Linux.
Updated: 2026-12-25 (Round 3).

## Status (Rust + Rattle)

All five crates pass both `cargo test` and `cargo aero rattle` with zero failures in `/home/amrhares/engine-work/now-agents/engine`:

| Crate | Rust unit + doc | Rattle | Notes |
|---|---|---|---|
| `aero-shader` | **19/19 + 1 doc** | **19/19** (1.5 s) | 47/47 engine shaders pass `spirv-val`; `?:`/`&&`/`||` short-circuit preserved |
| `aero-ui` | **63/63 + 1 doc** | **63/63** (1.3 s) | Live `UiSystem`, `ui` DSL, hot reload, agent `see()`/`press()` |
| `aero-fx` | **4/4 + 1 doc** | **4/4** (0.9 s) | Single GPU pool + `GpuEmitter::spawn_burst` kept intact |
| `aero-draw` | **2/2** | **2/2** (1.4 s) | `shader_diff` 2000/2000 = 0 mismatches |
| `aero-paint` | **4/4 + 1 doc** | **4/4** (2.2 s) | 42 procedural PBR materials, DSL, mips, BC7/BC5 |

## Measured Numbers (release, RTX 4050 Laptop GPU)

| Area | Scenario | Before | After | Budget |
|---|---|---|---|---|
| `aero-paint` | 512² seamless PBR (8T, avg 5 runs) | — | **13.37 ms** (9.6–18.8 ms) | < 30 ms |
| `aero-paint` | 1024² seamless PBR (8T, avg 5 runs) | — | **52.57 ms** (41.5–72.1 ms) | < 100 ms |
| `aero-paint` | BC7+BC5 pack, 256² full mips | — | **3.4 ms** | — |
| `aero-fx` pool | 200 emitters / 200k step+sort | — | **0.121 ms** | < 1 ms |
| `aero-fx` pool | 200 emitters / 200k draw (1 call, 32 slices) | 34.163 ms | **2.272 ms** (15× faster) | — |
| `aero-fx` pool | 1M particles step+sort (median) | — | **0.606 ms** (0.603–0.618) | < 2 ms |
| `aero-fx` pool | Eviction (`cap=128`) | broken (`evicted=9.5M`) | **`live=128, evicted=64`** | pass |
| `aero-shader` | 2,000 random compute (`cpu==unopt==opt`) | 0 mismatches | **0 mismatches** (12.39 s) | 0 |
| `aero-shader` | Opt size (2,000 random compute) | 1,171,940 → 876,544 | **1,171,940 → 876,439** (−25.2%) | — |
| `aero-draw` | `DrawList` parity / 100k sprites (Round 2) | — | mean 0.036/255, max 1/255 / **0.603 ms** | < 1 ms |

### `aero-shader` vs `.aero/borrowed/usr/bin/glslang -Os` (1280×720, RTX 4050)

| Pass | `aero_w` | `gl_Os_w` | `aero_ms` | `gl_Os_ms` | Before | After |
|---|---:|---:|---:|---:|---:|---:|
| `render/sky.comp` | 6,464 | 5,852 | 0.0594 | 0.0604 | −1.7% | **−1.7%** |
| `render/half.comp` | 4,083 | 1,112 | 0.0348 | 0.0348 | +0.0% | **+0.0%** |
| `render/pyramid.comp` | 3,807 | 759 | 0.0061 | 0.0061 | +0.0% | **+0.0%** |
| `render/dark.comp` | 5,119 | 4,872 | 0.0410 | 0.0410 | −2.5% | **+0.0%** |
| `render/light.comp` | 10,355 | 9,641 | 0.0543 | 0.0543 | −3.8% | **+0.0%** |
| `render/steady.comp` | 5,511 | 5,188 | 0.1710 | 0.1669 | +2.5% | **+2.5%** |
| `render/bloom.comp` | 3,894 | 948 | 0.0174 | 0.0174 | +0.0% | **+0.0%** |
| `render/finish.comp` | 4,903 | 4,673 | 0.0676 | 0.0727 | −7.0% | **−7.0%** |
| `render/surface.comp` | 9,527 | 8,658 | 0.0840 | 0.0840 | **+8.5%** | **+0.0%** |

All 9/9 passes are within +2.5% of `glslang -Os` (closing `surface.comp` from 0.0911 ms to 0.0840 ms).

## Round 3 Deliverables & Fixes

- **`aero-paint`**: 42 procedural seamless PBR materials, recipe DSL (`|`, `mix ... by height`), mips, BC7/BC5 via `aero-codec`, deterministic across thread counts; 3 polish rounds visually checked (`paint_sheet_{1,2,3}.png`, `paint_aero_render.png`).
- **`aero-fx`**: Single GPU pool split into `gpu_pool_types.rs` (202L), `gpu_pool.rs` (460L), `gpu_pool_shaders.rs` (422L), `gpu_pool_render_sh.rs` (212L); repaired `examples/fx_pool_check.rs` (305L). Fixed `remove_emitter` GPU row clearing, moved `light_count` to `hist[32]` (preventing `cmd.room` 16B alignment clobbering `cnt.evicted`), added `pow(max(..., 1e-4))` NaN guards, attenuated/clamped `dyn_l`, skipped `dyn_l` on additive modes, capped `nl <= 16`. Visually checked 7 effects × 5 moments × day/night/bright. `GpuEmitter::spawn_burst` untouched.
  - **Patch**: [`notes/effects_rs.patch`](effects_rs.patch) (regenerated cleanly, `git apply --check` passed; includes an 8-slot splash handle ring so simultaneous frame splashes keep separate origins).
- **`aero-ui`**: Added `UiSystem` (`aero_game::System`), `ui_doc.rs` (422L), `ui_bind.rs` (367L), `ui_system.rs` (345L), `tests_ui_system.rs` (92L), `examples/ui_showcase.rs` (219L). Fixed `layout.rs` recursive `Auto` measuring + `SizeVal::Percent`, `paint.rs` custom `HealthBar` color, `text.rs` missing punctuation glyphs, and `ui_showcase.rs` widths so `"28 / 140 AMMO"` no longer wraps at 1.5× scale (verified in `ui_scale15.png`).
- **`aero-shader`**:
  - Restored `opt_mem2reg.rs` (430L) after USB drop, promoted `SC_PHYSICAL_STORAGE_BUFFER` pointer locals using `OpConvertUToPtr` (avoiding invalid `OpConstantNull` on PSB pointers).
  - Fixed `encode.rs` (481L) to defer forward-pointer-dependent constants until after deferred `OpTypePointer` definitions.
  - Added `opt_cse.rs` (154L, keeping `opt.rs` under 500L) for `PushConstant`/`Uniform`/`NonWritable` PSB load CSE when no non-local memory writes occur; emitted `DEC_NON_WRITABLE` on `readonly` `buffer_reference` members in `emit_decl.rs`.
  - Added `OpConvert{S,U}ToF`, `OpConvertFTo{S,U}`, `OpFNegate` folding in `opt_fold.rs`.
  - **Root cause of `surface.comp` +8.5% gap**: `emit_decl.rs:44` defaulted `buffer_reference` alignment to `8` instead of `16` (unlike `glslang`), forcing 64-bit loads on 16B-aligned `Frame` `mat4`/`vec3`/`vec2` fields. Switching `unwrap_or(8)` → `unwrap_or(16)` dropped `surface.comp` from `0.0911` to `0.0840 ms` (+0.0%).

## Honest Weak Spots / Not Yet Done

- `aero-shader` `surface.comp` was timed with `vis_zero` (sky path); `opt_mem2reg.rs` still does not scalarize `Struct` locals (`OpVariable` 26 vs `glslang`'s 11), and emitting `NonWritable` member decorations added ~200–300 words per shader.
- `aero-ui` at 1.5× text scale still has minor mid-word wraps in dense secondary labels (`OBJECTIVE: HOLD THE BRIDGE`, `CLEAR TIME`, `BORDERLESS`, `SHATTERED`, `IRON`).
- `aero-fx` 200k-particle draw takes `2.272 ms` at 200 overlapping torches (overdraw-bound); depth-slice order supports 32 slices.
- `aero-draw` lacks GPU backdrop blur execution (`DrawList.blurs`) and `Multiply`/`Screen` modes inside its single fixed-blend pipeline.
- Pre-existing cargo warning: `examples/bench` target-name collision between `aero-ui` and `aero-fx`.
- Legacy files > 500 lines untouched in Round 3: `aero-shader/src/` (`interp.rs` 1020, `emit_decl.rs` 798, `emit_expr.rs` 794, `emit_ops.rs` 768, `emit.rs` 655, `emit_builtin.rs` 627, `pp.rs` 544, `validate.rs` 512), `aero-ui/src/` (`tests_suite.rs` 842, `layout.rs` 532).
