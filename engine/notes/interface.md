# Interface area notes (`aero-shader`, `aero-draw`, `aero-fx`, `aero-ui`, `aero-render/overlay`, `aero-app/interface`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), NVIDIA GeForce RTX 4050 Laptop GPU, Linux.
Updated: 2026-12-26 (Round 4).

## Status (Rust + Rattle)

| Crate | Rust | Rattle | Notes |
|---|---|---|---|
| `aero-shader` | **22 passed** | **21 passed, 0 failed** (2.1 s) | 56/56 engine shaders pass `spirv-val`; `inout` member test added |
| `aero-ui` | **64 passed** | **63 passed, 0 failed** (1.0 s) | Fixed double Y-flip in `font_face.rs` |
| `aero-draw` | **2 passed** | **2 passed, 0 failed** (1.3 s) | `ui_blur_check` validated at 1080p + 1×/1.5×/Arabic |
| `aero-fx` | **5 passed** | **4 passed, 0 failed** (1.3 s) | Fixed `p_lin_depth`, half-res depth-aware merge, `sun_seen_tex`, preset polish |
| `aero-render` / `aero-app` / `aero-run` | release build OK | — | Verified in real game with `--validate` (`exit 0`, zero validation errors) |

## Measured Numbers (release, RTX 4050 Laptop GPU)

### 1. `aero-shader` Optimizer Passes (`opt_sroa`, `opt_unroll`, `opt_hoist`) — 56 engine shaders
| Config | Total words | `OpVariable` | `OpLoopMerge` | Compile ms |
|---|---:|---:|---:|---:|
| `base` (all 3 off) | 385,959 | 1,211 | 214 | 319 ms |
| `+sroa` | 393,550 | 922 | 232 | 383 ms |
| `+unroll` | 391,149 | 1,211 | 188 | 336 ms |
| `+hoist` | 385,725 | 1,211 | 214 | 346 ms |
| **`all` (kept)** | **382,698 (−0.8%)** | **893 (−26.3%)** | **188 (−12.1%)** | **389 ms** |
| `glslang -Os` (55/56*) | 374,644 | 414 | 285 | — |

\*`sky.comp.glsl` hit a macro redefinition under naive header injection.
- `water.comp.glsl`: `OpVariable` **125 → 37** (below `glslang -Os`'s 42), words **42,761 → 42,472** (vs `glslang` 47,635), loops **33 → 27**.
- `surface.comp.glsl`: `OpVariable` **44 → 29**, words **18,244 → 18,044**, loops **7 → 4**.
- **Cold driver compile** (`__GL_SHADER_DISK_CACHE=0`, interleaved, `street`): r0 all **4508 ms** vs base **4290 ms**; r1 base **2973 ms** vs all **3095 ms** (within ~4% noise).
- **Picture parity** (`scripts/picture.py same` base vs all): **0.000%** clear pixel diff across all 7 scenes (`street`, `mist`, `materials`, `glass`, `fog`, `lens`, `hills`).

### 2. UI Backdrop Blur (`shaders/render/ui_blur.comp.glsl`) — 1920×1080
- Quarter-res (480×270) 3-pass Dual-Kawase blur: **0.0266 ms median** (5.6× below 0.15 ms budget). Skipped (0.0 ms) when `DrawList.blurs` is empty.

### 3. World Particles (`aero-fx` + `aero-render/src/effects.rs`) — 200 emitters / 200k particles
| Pass | Before | After |
|---|---|---|
| Full-res draw (1 call) | 1.997 ms (Round 3: 2.272 ms) | **1.639 ms** (−17.9%) |
| **Half-res + bilateral depth-aware merge** | — | **1.180 ms** (−41.0% vs 1.997 ms, −48.1% vs 2.272 ms) |
| 1M particles step+sort (median) | 0.683 ms | **0.615 ms** |

## Round 4 Deliverables & Bug Fixes

- **Real-game UI**: `aero-render/src/overlay.rs` (dynamic `1024²` R8 glyph atlas with overflow retry, linear→sRGB encoding for `Format::Rgba8`, `Draw2d` + `ui_blur.comp` drawn **after** `moved`/`blur`/`unsharp`/`focus`/`bloom`/`finish` at full `output_size`). `aero-app/src/interface.rs` routes mouse/wheel/keyboard/pad to `UiSystem` before the game, discovers `*.ui` files automatically, appends `ui: [Button*] ...` to `look`, exposes `ui` live commands, and paints at exact window/shot size.
- **Bug fixes**:
  - `aero-ui/src/font_face.rs`: `aero_font::rasterize_coverage` already flips Y-up→Y-down; removed double `p.y = -p.y` flip that rendered every Latin & Arabic glyph upside down.
  - `aero-fx/src/gpu_pool_shaders.rs`: fixed `p_lin_depth` returning `wp.w` (`1/z`) instead of `1.0 / wp.w` for reversed-Z `Mat4::perspective`, fixing wall soft-edges and ground depth bounce.
- **Visual proofs**: Verified `game_ui_1x.png`, `game_ui_15x.png`, `game_ui_arabic.png`, `game_ui_scale05.png`, `ui_blur_check` (`ui_1x.png`, `ui_15x.png`, `ui_arabic_1x.png`, `ui_arabic_15x.png`), `fx_day.png`, `street_after.png`, `mist_after.png`. Hot reload verified live (`PAUSED` → `RESUMED_LIVE` in running game). `ui` tick cost: **8 us**.
- **Particles**: Added `sun_seen_tex` shading, `draw_all_half` bilateral merge (used when no world flat sprites interleave), crisp `rain` streak (`mode=8`), feathered `snow` (`mode=9`), tapered autumn `leaves` (`mode=10`), luminous `magic` orbs (`mode=5`), brighter `explosion` bloom core, warmer `dust` motes.

## Honest Weak Spots / Not Done

- **UI**: `ui look` reports `ui empty` before the first `step`/`shot` (tree builds lazily in `paint_to`/`update`). `Toggle` label in `paint.rs` hardcodes `15.0` instead of scaling with `font_scale`. `Text` with `align=center` inside `Auto`-width `panel` aligns to the text box width (left) unless given full width. `q.image` / `q.nine_slice` are not yet wired into `UiOverlay`.
- **Particles**: Scene point lamps (`scene.lights`) are not yet uploaded to `GpuPoolFx`'s light buffer (only particle-spawned lights + sun + `sun_seen_tex` shadow + sky ambient). Half-res merge is used when no world flat sprites interleave; interleaved scenes still fall back to 32 full-res slice draws.
- **Physics→Dust hook (needs physics patch)**: Spawning `dust` bursts where walkers land or broken rubble hits the ground requires emitting an impact event from `aero-mech` / `aero-app/src/physics.rs` (same pattern as `library.water` splashes). Not edited here to avoid crossing into physics' files.
