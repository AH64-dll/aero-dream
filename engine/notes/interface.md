# Interface area notes (`aero-shader`, `aero-draw`, `aero-fx`, `aero-ui`, `aero-render/{overlay,effects}`, `aero-app/interface`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), NVIDIA GeForce RTX 4050 Laptop GPU, Linux.
Updated: 2026-12-26 (Round 5).

## Status (Rust + Rattle)

| Crate | Rust | Rattle | Notes |
|---|---|---|---|
| `aero-shader` | passed | **21 passed, 0 failed** (1.3 s) | **65/65** engine shaders pass `spirv-val` |
| `aero-ui` | **64 passed** | **63 passed, 0 failed** (1.3 s) | Uniform scale, crisp glyphs, RTL mirroring, icons, states, world tags/damage/panels |
| `aero-draw` | **2 passed** | **2 passed, 0 failed** (1.5 s) | `ui_blur` 1080p: **0.0266 ms** median (budget < 0.15 ms) |
| `aero-fx` | **5 passed** | **4 passed, 0 failed** (0.8 s) | Volumetric 6-way light maps + motion vectors + disk cache + blackbody fire/explosion + rain splashes |
| `aero-render` / `aero-app` / `aero-run` | release build OK | — | Verified in real game with `--validate` (`exit 0`, zero validation errors) |

## Measured Numbers (release, RTX 4050 Laptop GPU)

| Metric | Round 4 (before) | Round 5 (after) | Change |
|---|---:|---:|---|
| 1M particles step+sort (median) | 0.615 ms | **0.589 ms** | **−4.2%** (min 0.587 ms) |
| 200 emitters / 200k full-res draw | 1.639 ms | **3.267 ms** | 6-way + motion-vector volumetric shader (cut from 8.787 ms first draft) |
| 200 emitters / 200k half-res+merge | 1.180 ms | **2.216 ms** | Cut from 4.519 ms first draft via early-out + single MV fetch |
| `ui_blur` 1920×1080 Dual-Kawase | 0.0266 ms | **0.0266 ms** | 5.6× below 0.15 ms budget |

## Round 5 Deliverables

- **Uniform scale & auto-scale (`ui_system.rs`, `ui_bind.rs`, `paint.rs`)**:
  - Removed double-scaling in `ui_bind.rs` and hardcoded `1.0` in `UiSystem::paint_to`.
  - Default scale auto-follows viewport height (`h / 1080.0`, clamped `0.5..=3.0`); `ui scale F` overrides, `ui scale auto` restores.
  - Boxes, padding, gaps, borders, radii, shadows, focus rings, bars, toggles, slider knobs, list rows, tabs, icons, and text all scale identically at 1.5× without wrapping.
- **Crisp letters, exact baseline & RTL mirroring (`font_face.rs`, `layout.rs`, `paint.rs`, `input.rs`, `overlay.rs`)**:
  - Switched `font_face.rs` to exact 1:1 bitmap dimensions `(w, h)`, `GLYPH_PAD = 2.0`, exact `y_top` baseline alignment, and variable-font `wght=400` matching `hmtx` advances.
  - Switched `GLYPH_COV` in `overlay.rs` from `SHARP_CLAMP` (2) to `SMOOTH_CLAMP` (1), eliminating dropped/uneven 1 px stems on `PAUSED`, `Music`, `Resume`, and `BRIDGE`.
  - Stretched `Align::Center`/`End` `Text` nodes inside `Auto`-wide columns in `layout.rs` so titles center cleanly.
  - Mirrored RTL widgets (`Toggle` checkbox on right with vector checkmark, `Slider`/`Progress`/`HealthBar` fill right-to-left, `KeyPrompt` badge on right, icon placement mirrored, Arabic default `End` alignment).
- **Shared font discovery (`overlay.rs`)**:
  - `UiOverlay::new` / `set_font_dir` now call `aero_assets::load_font_chain(font_dir)` into `AeroFont::from_chain`, using the same priority chain as `Letters` in `flat.rs` and removing hardcoded system paths from `font_face.rs`.
- **Default design polish, icons, textures & world UI (`theme.rs`, `icons.rs`, `paint.rs`, `ui_doc.rs`, `overlay.rs`, `ui_system.rs`)**:
  - Added 23 normalized vector icons (`crates/aero-ui/src/icons.rs`), `variant=secondary|danger|ghost`, `disabled=true`, `icon=NAME`, `nine_slice=L,R,T,B`, `align=start|center|end`.
  - Added hover/press/focus/disabled states, button gradients, panel shadows, and wired `image`/`nine_slice` GPU loading into `UiOverlay::sync_images`.
  - Added projected world tags (`ui name ENT TXT`), rising damage numbers (`ui damage ENT NUM`), and world screen panels (`ui panel ENT SCREEN`), all drawn razor-sharp in the post-FX overlay completely free of `look bands/line/pixels/shake`.
- **Input & mouse capture (`interface.rs`, `run.rs`, `input.rs`)**:
  - Automatically frees window mouse when interactive UI is visible (`wants_free_mouse`), forwards `Event::Text` and `Event::PadAxis`, moves sliders (`Left`/`Right`) and list selection (`Up`/`Down`) with pad/arrows, and strictly consumes UI events.
- **Volumetric 6-way flipbooks, motion vectors, lamps, interleaved half-res & impact dust (`aero-fx`, `effects.rs`, `draw.rs`, `interface.rs`)**:
  - Procedural 4×4 billow/curl volumetric flipbooks (`96²` cells) with 5-step raymarched **6-way directional transmittance maps**, curl **motion vectors**, and disk cache (`~/.cache/aero/fx_vol_*.bin`).
  - Blackbody temperature curve for `fire` & `explosion`, wispy `dust`, soft rain streaks with **ground depth-buffer splash morphing**.
  - Scene point/spot lamps (`scene.lights`, up to 48) uploaded into `GpuPoolFx`'s light buffer and shaded with 6-way self-shadowing.
  - Interleaved `draw_slices_half` in `draw.rs` renders all particles at half-res with bilateral depth-aware merge even with sprites/trails between them.
  - Physics `"hit"` events (`speed >= 2.2`) trigger material-tinted rate-limited impact dust puffs (`DUST_SLOTS = 12`).

## Visual Proofs (`engine/.aero/interface_proof/`)

- `v5_ui_1x.png`, `v5_ui_15x.png` — proportional 1.0× / 1.5× UI scaling, centered title, vector icons, disabled state, crisp glyphs, cinematic explosion backdrop.
- `v5_ui_arabic_1x.png`, `v5_ui_arabic_15x.png` — RTL Arabic layout mirrored across panels, bars, checkboxes, sliders, icons, and text.
- `v5_ui_sharp_over_drawn.png` — razor-sharp UI overlay + `Guard Tower` floating tag + `-45` damage popup over `look bands=3 line=2 pixels=180 shake=0.6`.
- `v5_fx_1_fixed.png`, `v5_fx_impact_fixed.png`, `v5_fx_late.png` — volumetric explosion/fire/smoke, warm lamp underlighting, rain ground splashes, falling crate seen through smoke at tick 20.

## Weak Spots / Patches

- **Cross-area patches in `notes/patch-interface.diff`**: (1) `play press NAME` in `aero-live/src/play.rs` / `aero-game` (player-role UI pressing); (2) `Arc<Font>` sharing in `aero-assets`/`aero-font` so TTF bytes are parsed once across `Letters` and `UiOverlay` (discovery is already shared).
- **Half-res draw cost**: `2.216 ms` on 200k heavily overlapping volumetric particles (vs `1.180 ms` in Round 4) due to 6-way + motion-vector sampling; step+sort improved to `0.589 ms`.
- **World panels**: since 2026-12-28 `panel` is a component. Each is painted into a picture of its own when it looks different, and drawn as a flat thing that leans, hides behind walls and stands in the fog (`aero-ui/src/panels.rs`, `aero-render/src/panels.rs`). `ui panel ENT SCREEN` adds one.
- **Impact dust scene check**: physics `"hit"` wiring compiled and validated cleanly, though in `fx_demo` the crate dropped behind explosion smoke; a dedicated clean drop shot was skipped to save disk/time.

## 30 December 2026: words and menus without a graphics card

- `aero-render/src/letters.rs` holds the letters of labels for all ways of drawing. `gather` asks for the game's fonts first, so
  the plain way has them too. `label.font` names a file; its font only stands in for itself.
- A letter's square is cropped to its ink and three pixels more (`sdf_page.rs`). Lines are shaped once and kept.
- `screen_word.frag` and `screen_picture.frag` draw what is on the screen. A driver on the processor goes through all branches of a
  shader for every pixel, so one shader for everything was the waste, more than the empty parts of the squares.
- In lines of joined letters all outlines are drawn before all insides.
- `button` knows `focus_bg`, `focus_color`, `focus_border` and `focus_size`, and `radius=0` is square. `screen.chosen` tells scripts
  where the player is.
- The left stick counts once for each push (0.6, and again below 0.4), for `key` lines too, but only in menus.
- Sound files are always whole in memory (up to 128 MB). The stream for large ones had no resampling, no loop and one channel.
