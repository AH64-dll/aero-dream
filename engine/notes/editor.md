# Editor notes (`notes/editor.md`)

Desktop editor for Aero built in plain Rust with Rune (`fe9b5cfd5409a32d66958d3ecad4645197ae2c75`) in its own standalone Cargo workspace at `engine/editor` (excluded from `engine/Cargo.toml`).

## How to run

```sh
cd engine/editor
CARGO_TARGET_DIR=$PWD/target CARGO_PROFILE_DEV_DEBUG=0 cargo run -- ../fixtures/lamp
# Connect to an already running game instead of launching aero-run:
cargo run -- ../fixtures/lamp --connect
# Headless screenshot verification (no display server required):
./target/debug/aero-editor --scene overview --size 1440x900 --scale 1 --snap overview.png
./target/debug/aero-editor --scene files --size 1440x900 --scale 1 --snap files.png
./target/debug/aero-editor --scene tuning --size 1440x900 --scale 1 --snap tuning.png
# Unit tests + live aero-run --hidden integration test (10 edits + undo + shot + perf):
cargo test
```

## Dependencies

- `rune` (git pinned to `fe9b5cfd5409a32d66958d3ecad4645197ae2c75`, lean features: no media, hunspell, svg, dbus, or pdf-preview). Requires Rust `1.99.1` (pinned in `editor/rust-toolchain.toml`).
- `aero-live` by path (`../crates/aero-live`).
- `aero-codec` by path (`../crates/aero-codec`) for pure-Rust PNG/JPEG/TGA/HDR decoding of `shot` pictures and `Files` asset thumbnails (avoids pulling in `image`).

## What works

- Dedicated background link thread (`src/link.rs`) with socket read/write timeouts, exponential-backoff reconnect, optional `aero-run` child launch/restart, `more` pagination, coalesced `shot` requests, and live schema discovery for newly invented script components.
- `Things` hierarchy built from `place.parent` with natural sorting, parent-cycle resilience, `*` wildcard search keeping matched ancestors visible, multi-select (`Click`, `Ctrl/Cmd+Click`, `Shift+Click`), add/copy/delete/inline rename.
- `Details` inspector dynamically generated from `help COMPONENT` (`bool` switch, draggable numeric scrubbers with range bars and inline edit, `vec2`/`vec3`/`vec4` axis scrubbers, sRGB color swatch + RGB(A) sliders for `color`/`colour`/`tint`, `quat` yaw/pitch/roll in degrees, `camera`/`light` `angle` in degrees, `entity` dropdown picker, text fields, reset-to-default, `+ Comp` picker, multi-select batch `set`).
- `Viewport` showing `shot` PNGs letterboxed with pixel-aligned vector overlay, entity pick dots, Move/Rotate/Scale gizmos with arrowheads & snapping, Alt/Shift-drag orbit, wheel dolly, Arrow/Shift-Arrow camera flight, `Frame`, `Files` drag-and-drop placement, and OS file drop.
- `Files` asset scanner with decoded image thumbnails, filter box, drag-to-viewport (or click) placement.
- `Time` transport (`Pause`/`Step`, `Step 1t`, `0.25x`, `1x`, `Save`, `Load`, `Record`/`Stop`, `Replay`), `Undo`/`Redo` over the `editor` client, `Tuning` panel (`sky` and `look` sliders with live preview thumbnail and Dawn/Noon/Dusk/Night presets), `Console` with completion chips and history, `Log` with warn/error filter, `Perf` sparkline vs `16.6ms` budget + top cost bars, and `Changes` feed (last 60s with per-entry Undo).
- 7 passing tests (`cargo test`), including a mock-server auto-reconnect test and a real `aero-run --hidden` integration test running 10 edits, pagination, parent check, link `undo`, `shot`, and `perf`.

## Known weaknesses

- **No true per-agent edit journal or link `redo` yet**: `aero-live` has no `history` or `redo` command, so external diffs from `changes` are labelled `agent/sim` rather than the exact agent name, and `redo` replays commands from the editor's stack.
- **Slow `shot` previews**: `Picture::take` in `aero-app` renders 16 accumulation frames and writes a PNG file per shot; live orbiting/dragging feels sluggish until `aero-app` adds a single-sample or raw RGBA preview path.
- **Interactive viewport gaps**: right-button / middle-button drag isn't bound separately from Rune's primary `on_drag` (Alt/Shift+primary drag orbits instead); gizmo axis drag uses screen-delta scaling rather than exact 3D axis ray projection; no drag-out-to-reparent in `Things`; no `asset` picker dropdown on `shape`/`image`/`source` text fields yet; `editor-cam` lives in the game world when flying.
- **File lengths**: `src/link.rs` (576 lines), `src/ui/mod.rs` (597 lines), and `src/ui/right_dock.rs` (749 lines) exceed the 500-line guideline and should be split (`link_io.rs`, `ui/demo.rs`, `ui/controls.rs`).
- **Headless `--snap` scenes**: `overview`, `files`, and `tuning` use synthetic seeded viewport pixels because `--snap` captures frame 1 before an async socket poll completes.
