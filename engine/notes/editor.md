# Editor notes (`notes/editor.md`)

Desktop editor for Aero built in plain Rust with Rune (`fe9b5cfd5409a32d66958d3ecad4645197ae2c75`) in its own standalone Cargo workspace at `engine/editor` (excluded from `engine/Cargo.toml`).

## How to run

`target/release/aero edit GAME` builds it if needed and opens the game. It is a client like any agent: whoever works on the same game at the same time sees each edit at once.

For work on the editor itself, in `engine/editor`:

```sh
export CARGO_TARGET_DIR=$PWD/../target/editor CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_DEBUG=0
cargo build --release
# A picture of it without a window, over a game that already runs with `aero-run GAME --hidden`:
../target/editor/release/aero-editor GAME --connect --select paint --size 1920x1080 --scale 1 --settle --snap out.png
# also --land, --play, --tab create|files|agents, --right tuning, --bottom perf|log
cargo test --release        # 12, against a real hidden aero-run. KEEP=FOLDER keeps the game with one of everything in the palette
```

A new thing in the palette is one line in `spawn_command` and one in `palette_items` (`src/model/palette.rs`): the commands that an agent would use. The test `everything_in_the_palette_is_understood` puts all of them into a game.

## Round 3 results (commit `219fccd` + `editor/` changes; live `aero-run --hidden --gpu fast`)

### Bugs fixed for today's engine
1. **`editor/Cargo.toml`**: added Rune `"tooling"` feature (previously `--snap` failed trying to open Wayland/X11 in release builds).
2. **`editor/src/link.rs`**: bare `help` is now 3 pages (>1.8 KB, `components:` sits on page 3) and `help {comp}` can exceed 1,400 bytes. Switched both to `ask_paged` and raised `ls *` `max_pages` from `128` to `1024` so 2,965-entity `town` loads completely.
3. **`editor/src/model/parse.rs`**: `parse_schema` now skips leading `command:` lines (so `help look` parses under `"look"` instead of `"command:"`, restoring all `look` sliders in `Tuning`).
4. **`editor/src/link_io.rs`**: `locate_aero_run` also checks `exe.parent()/../../release/aero-run`.

### Features added
- **Play in the editor (`F5`)**: saves `_editor_play_snap` before playing, runs `pace real`, hides edit chrome (`vp-tools`, `terrain_bar`), captures mouse via Rune's `El::pointer_lock`, `Escape` frees the mouse (click resumes; second `Escape` or `F5` stops and restores `_editor_play_snap`). Spawns `aero-run` unmuted so sound plays.
- **Land brushes (`T`, `src/model/terrain.rs`, `src/ui/terrain_bar.rs`)**: `Raise`, `Lower`, `Flat`, `Smooth`, `Paint` (8 engine materials), `Road`, `River` (multi-point spline preview + Apply/Pop/Clear), `Plant` (8 kinds), `Clear`; `Size` (`[`/`]`), `Power`/`Width`, brush ring projected onto live `ground at X,Z` height, single-step batch undo (`UndoEntry::Batch`) for an entire stroke.
- **Create palette & file drops (`src/model/palette.rs`, `src/ui/palette_view.rs`)**: 80+ ready-made items (shapes, people with custom speech words, props/furniture, world props, lights, water, smoke, fire, explosion, marks, sounds, AI/creatures) draggable onto the viewport; external OS file drops copy into `<game_folder>/assets/`, rescan, and place in the world.
- **Material & light (`src/model/mat_preview.rs`, `src/ui/material_panel.rs`, `src/ui/atmosphere.rs`)**: cached live software PBR preview sphere (`96×96` Cook-Torrance GGX + coat/fuzz/waxy/clear/glow) inside `material` cards, 24 clickable PBR look swatches (`oak` through `neon`), and slim top Atmosphere bar (`Hour` with day/night gradient + needle pill, `Cloud`, `Rain`, `Snow`, plus `Dawn/Noon/Dusk/Night/Storm/Snow` presets).
- **Tree, prefabs, perf, issues & agents**:
  - `Things` uses Rune `virtual_rows`: **2,965-house `town` dropped from `13,574` → `975` layout nodes (13.9× reduction)**.
  - Category filter chips (`All/Model/Light/Group/FX/Hid/Lock`, compact single-row labels at narrow widths), indent guides, `G` prefab icon/badge, per-row eye (hide via `model.visible` / local), padlock (lock prevents pick/drag/delete), `Ctrl+C`/`Ctrl+V`/`Ctrl+A`/`F2`, and `Pack` (`pack FILE.aero ...`).
  - `Perf`: auto-scaled dual CPU+GPU graph, sorted CPU systems + GPU pass zones bars, single-sample marker.
  - `Issues`: `All/Warn/Err` filters and clickable entity-name chips that select the entity.
  - `Agents` (`Changes`): 5-minute history (`All/Me/Other`), clickable entity links, and active `Claims` panel (`Claim sel`/`Free` + conflict parsing).

## Numbers

| Metric | Value |
|---|---|
| `cargo test --release` in `engine/editor` | **11 passed, 0 failed** (7.62 s), **0 compiler warnings** |
| Live `Viewer` stream (test scene) | **55.0 fps** (110 frames / 2 s), `Pixels::replace` mean **1.6 us** |
| Live exact `Viewer::pick` | **4.2 ms** (`hero`) |
| `town` (2,965 entities) layout nodes | **13,574 → 975** (via `virtual_rows`) |
| Live viewport FPS (during `--snap`) | `materials`: 68–77 fps · `hills`: 75 fps · `street`: 81 fps · `weather`: 74 fps · `town`: 32 fps |
| `target/editor` peak size | **1.6 GB** (release + test binaries; deleted at end) |

## Best snapshots (all inspected at full size)
- `/tmp/aero-ed-snaps/r2-materials-1080.png` (1920×1080: material preview orb, 24 look swatches, atmosphere bar, Perf)
- `/tmp/aero-ed-snaps/r2-town-things-1080.png` (1920×1080: 2,965 houses virtualized tree, `G` prefab badges, `group` card)
- `/tmp/aero-ed-snaps/r2-hills-land-1080.png` (1920×1080: Land brush bar + ring lying on snowy mountain)
- `/tmp/aero-ed-snaps/r2-weather-1080.png` (1920×1080: rain, wet ground, dry crate under roof, `Storm` active)
- `/tmp/aero-ed-snaps/r2-create-1080.png` (1920×1080: Create palette)
- `/tmp/aero-ed-snaps/r3-street-1080.png` (1920×1080: terracotta material orb + auto-scaled Perf graph showing `physics 2.10ms`)
- `/tmp/aero-ed-snaps/r3-play-1080.png` (1920×1080: unobstructed Play mode viewport + Stop pill + mouse-free hint)
- `/tmp/aero-ed-snaps/r3-mat-720-tuning.png` (1280×720: Tuning presets + swatches + Agents claims panel)
- `/tmp/aero-ed-snaps/r3-mat-853-150.png` (1280×720 physical @ 150% scale: zero overlaps, single-row chips, pill around `17:00`)

## Known weaknesses / patches needed outside `engine/editor`
- **Apply `notes/patch-editor.diff`** (`git apply --check` clean) to add:
  1. Lock-free per-frame `LiveInput` (`walk`, cumulative `look`, `held`) on `aero-live::view::{Feed, Viewer}` (`crates/aero-live/src/view.rs`, `crates/aero-app/src/view.rs`, `crates/aero-app/src/run.rs`). Until applied, Play mode falls back to coalesced `play` burst commands.
  2. Read-only `claims` verb in `crates/aero-live/src/desk.rs` so all other agents' claims show up before a conflict happens.
- **No live 3D raycast command on `aero-live`**: palette drops and terrain brush hover estimate height via plane intersection + async `ground at X,Z` (exact on terrain; flat `y=0` on non-terrain scenes without surface hit depth).
- **Initial handshake RTT**: the `ms` pill reflects the first `perf` call's RTT while pipelines finish warming up (~250–620 ms on first tick) rather than only steady-state IPC latency.
- **Headless `gpu 0.00 ms`**: `--hidden` with `view` reported CPU tick costs (`physics 2.10ms`) without GPU pass zone timings in these runs.
- **No `who` field in `changes`**: external diffs still display as `agent/sim` until `aero-live` records edit author names.
