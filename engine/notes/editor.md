# Editor notes (`notes/editor.md`)

Desktop editor for Aero built in plain Rust with Rune (`fe9b5cfd5409a32d66958d3ecad4645197ae2c75`) in its own standalone Cargo workspace at `engine/editor` (excluded from `engine/Cargo.toml`).

## How to run

```sh
cd engine/editor
CARGO_TARGET_DIR=$PWD/../target/editor CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 cargo run -- ../fixtures/scenes/materials
# Connect to an already running game instead of launching aero-run:
cargo run -- ../fixtures/scenes/materials --connect
# Headless live screenshot connected to a running aero-run --hidden:
aero-editor FOLDER --connect --select paint --size 1920x1080 --scale 1 --settle --snap out.png
# Unit + live aero-run --hidden tests (10 tests incl. Viewer stream, pick, single-step drag undo):
cargo test -- --nocapture
```

## Round 2 measurements (real `aero-run --hidden`, `materials` scene & 5,000-entity scene)

| Metric | Before (round 1 `shot` + `ls *`) | After (round 2 `Viewer` + `changes`) |
|---|---|---|
| Viewport streaming | PNG `shot` ~1/s (16 acc frames + PNG decode) | `aero_live::view::Viewer`: **58.8 fps** (235 frames / 4 s at 960×540), **16.4 ms** median camera-to-picture latency |
| Editor pixel hand-off | Full PNG decode + `Pixels::set` copy | `Pixels::replace` buffer recycling: **1.0 us** mean (0 extra copies, 0 allocs/frame) |
| Live editor viewport FPS (captured offscreen) | ~1 fps | 756×498: **92 fps** · 1134×746 (150%): **51 fps** · 1396×858: **60 fps** · 2036×1218: **47 fps** |
| UI thread `poll()` cost per frame | N/A | **0.00–0.01 ms** EMA |
| Pixel picking | Projected center-dot guess (<26 px) | `Viewer::pick` exact to the pixel: **6.2 ms** (`hero` test) / **11.0 ms** (`floor` watch) |
| Idle world sync (5,000 entities) | `ls *` paged every 260 ms (11.0 ms first page; up to 33 pages / >100 ms) | `changes` every 1.8 s (**8.7 ms, 19 bytes** idle = **0.08 ms/frame avg**); targeted `ls NAME` **3.2 ms, 25 bytes** |
| Drag edits & `undo` | Multiple `set` entries or end-only preview | Coalesced 1 `set`/shown frame via atomic `undo; set ...` -> **1 undo step** for entire drag |
| World pollution | Added `editor-cam` entity to world | **Zero** editor entities added (`Eyes` lives only in `Viewer` wish) |

## What works

- **Dedicated `Viewer` thread (`src/viewer.rs`)**: streams `Frame` pixels straight into `rune::Pixels::replace`, resizes `wish.size` to panel size × display scale (rounded even, clamped to `[64, MOST]`), detects `!is_alive()` and requests a fresh `view`, tracks rolling FPS & latency. PNG `shot` stays solely for the **Shot** button.
- **Camera controls**: RMB look + WASD/QE smooth time-based flight (Shift 3×, wheel adjusts fly speed while looking), MMB pan, Alt+LMB orbit selection pivot, wheel dolly, `F` frame selected, `1/3/7` axis views (Shift for opposite), `5` flat/perspective toggle, `0` (or pill button) back to game camera.
- **Picking & selection**: exact pixel `Viewer::pick` (Ctrl/Cmd toggles/adds), marquee box-select drag projecting from `Frame::eyes`, `Escape` exits play/closes inline edits/selects nothing.
- **Gizmos (`src/ui/viewport_gizmo.rs`)**: drawn strictly from `Frame::eyes` (zero swim, works in both perspective and flat/orthographic). Move/Rotate/Scale with X/Y/Z axes and XY/YZ/XZ plane quads, exact 3D ray-line / ray-plane drag math, World/Local toggle (`X`), Snap toggle (`G`, Ctrl temporarily inverts), 1 `set` per shown frame, atomic `undo; set ...` single-step undo, Escape cancels & reverts.
- **Less talk (`src/link.rs` + `src/link_io.rs`)**: initial `ls *` handshake only; idle polling uses `changes` every 1.8 s and calls `ls NAME...` only for changed/added entities while removing deleted entities locally. Auto-discovers schemas for newly invented/merged components (e.g. `trail`, new `look` fields, `ui`).
- **Schema-driven UI & polish**: `Details` places `place` first and builds all remaining components purely from `help COMPONENT` (never hardcoded field lists). `Tuning` renders `sky` and `look` from live schema. Hover fills, focus rings, consistent spacing verified at 1280×720 (100% & 150%), 1920×1080, and 2560×1440.
- **Play mode**: viewport `Play` button forwards WASD/Shift/Space/drag-look as `play` command bursts (`Escape` exits).
- **10 passing tests** (`cargo test -- --nocapture`), including live `aero-run --hidden` edit/undo/shot/perf, `Viewer` stream + pick + single-step drag undo, flat/perspective `Eyes` projection & 3D axis ray math, incremental patch sync, and smooth camera stepping.

## Known weaknesses / patches needed elsewhere

- **Single-tick hitch in `aero-live` `changes` on 5,000 entities**: `diff::changes` in `crates/aero-live/src/diff.rs` clones the entire `World` and diffs every row (**8.7 ms** per call on 5,000 entities). Averaged over 1.8 s it is **0.08 ms/frame**, below 0.1 ms/frame, but still causes one 8.7 ms hitch on that tick. A lightweight dirty-generation counter in `aero-world` / `aero-live` (skipping `World::clone` when unchanged) would drop idle cost to ~0.01 ms.
- **No raw real-time player input command**: `play` is scripted (`play forward 0.2s`), rejects concurrent calls while running, and cannot drive continuous mouse look or arbitrary keys without latency. A live `input` command (e.g. `input keys=w,shift dx=2 dy=-1` or a shared-memory input ring like `Viewer`) is needed for responsive play-in-editor.
- **No per-agent edit journal or link `redo`**: `aero-live` still lacks `history`/`redo`, so external diffs show as `agent/sim`.
- **Module sizes**: `src/ui/mod.rs` (727 lines), `src/ui/viewport.rs` (564 lines), `src/link.rs` (539 lines), and `src/ui/controls.rs` (537 lines) are slightly over 500 lines and could be split further if they grow.
- **Rotation gizmo drag**: uses horizontal screen delta rather than tangent angle projection around the active ring.
- **UI `gpu 0.00 ms` in headless `perf`**: `aero-run --hidden` with `view` reported `tick 25 us` in `perf` without GPU pass times when tested.
