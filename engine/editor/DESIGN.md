# Aero Editor — Design (`editor/DESIGN.md`)

A calm, dense, dark desktop companion to `aero-run`, built in plain Rust with Rune (`fe9b5cfd5409`). It drives the running game strictly over `FOLDER/.aero/live` on a background thread so the UI never blocks when the game stalls or restarts.

## 1. Visual System

Four luminance planes, hairline dividers (`1px`), zero glow, restrained semantic accents:

| Role | Hex | Use |
|---|---|---|
| Well / Canvas | `#0B0D11` | Viewport letterbox, perf chart background, recessed tracks |
| Panel | `#12151B` | Docks, tree, inspector background, bottom drawer |
| Surface | `#181C24` | Top bar, cards, inputs, floating viewport pills, buttons |
| Hover / Lift | `#202631` | Hovered rows, active chips, tab highlight |
| Border / Strong | `#242A36` / `#364052` | Hairline splits, card frames, focused inputs |
| Text Primary | `#E4E8F0` | Entity names, active values, headings, command input |
| Text Secondary | `#9BA4B5` | Field labels, inactive tabs, metadata |
| Text Muted | `#667085` | Hints, defaults, zeroed stats, shortcut keys |
| Accent | `#5E9BFF` (soft `#1B2C47`) | Selection, active gizmo/tool, focus ring, primary action |
| Axis X / Y / Z | `#E05D66` / `#5BC27E` / `#5A9AF5` | Gizmo handles and vector component labels |
| Live / Warn / Err | `#52B788` / `#E0A44A` / `#E06262` | Connection LED, warnings/modified, errors/delete |

**Typography**: Embedded Inter for UI, system monospace for numbers, paths, commands, logs, and timings.
Sizes: `10pt` SemiBold badges, `11pt` headers/metadata/status, `12pt` rows/fields/mono input, `12.5pt` entity title.
Spacing: `2px` hairline gaps, `4px` control padding, `6px` card padding/radii. Rows are `22px` (tree) and `24px` (details).

## 2. Layout (`1440×900` default, `1024×640` min)

```
+------------------------------------------------------------------------------+
| Top Bar 36px: [Aero] folder [Start/Connect] • live | Pause Step Slow Real    |
|               Save Load Rec Replay | Undo Redo | Snap Quality Cam            |
+----------------+--------------------------------------------+----------------+
| Left Dock 236  | Center Viewport (flex)                     | Right Dock 296 |
| [Things|Files| | [Q W E R | Snap | Frame | Shot]  [640x360] | [Details|Tune] |
|  Changes]      |                                            |                |
| Search (* pat) |        Live shot Pixels (fit)              | Entity / +Comp |
| + Copy Del Ren |     + Vector Gizmo / Pick Overlay          | Schema-driven  |
| Tree (parent)  |     + Asset Drag-Drop Target               |   controls     |
|                |     + Free-Cam WASD + Right-Drag           | (drag/color/   |
|                |                                            |  euler/entity) |
+----------------+--------------------------------------------+----------------+
| Bottom Dock 148px: [Console|Log|Perf]  tick · cpu us · gpu ms · warns        |
| Scrollable transcript / warnings / CPU+GPU sparkline + top cost bars         |
+------------------------------------------------------------------------------+
| Command Bar 30px: > [text input w/ completion chips + Up/Down history]       |
+------------------------------------------------------------------------------+
| Status Strip 22px: folder · selection · key hints · live toast               |
+------------------------------------------------------------------------------+
```

## 3. Why Each Panel Is Where It Is

- **Left dock (`Things | Files | Changes`)**: Discovery and creation live on the left, mirroring reading order. Sharing the slot keeps the viewport wide while keeping `Files` draggable right across into the viewport and `Changes` one click away for supervising agents over the last 60 seconds.
- **Center viewport**: Owns the largest area. Floating translucent pills keep gizmo mode (`Q/W/E/R`), snap, quality (`Fast`/`Sharp`), and camera (`Game`/`Free`) reachable without stealing vertical chrome. Vector overlays draw on top of the exact letterboxed `shot` rect for pixel-accurate clicking, axis dragging, and horizon grid cues.
- **Right dock (`Details | Tuning`)**: Editing lives opposite discovery. `Details` builds every control purely from the live schema returned by `help COMPONENT` so script-invented components work immediately with zero editor code changes. `Tuning` pairs `sky` and `look` sliders with a live preview thumbnail right above them for immediate look-dev feedback.
- **Bottom dock (`Console | Log | Perf`) + pinned Command Bar**: Operational feedback sits under the viewport without hiding entities. The command line is always visible at the bottom with live completion chips (verbs, entities, components, fields) and arrow-key history.

## 4. Controls & Threading

- **Worker thread (`link.rs`)**: Owns the Unix socket connection, automatic reconnect loop, optional `aero-run` child process, command queue, coalesced `shot` requests, background polling (`ls`, `help`, `log`, `perf`, `changes`), and PNG/image thumbnail decoding via `aero-codec`. Never blocks the UI thread.
- **Pure model (`model/`)**: Zero Rune dependency, fully unit-tested and integration-tested against a real `aero-run --hidden` process: protocol framing, reply parsers (`ls`, `help`, `perf`, `log`, `changes`, `shot`), entity tree construction from `place.parent`, wildcard pattern filtering, schema-driven edit command generation, redo/undo stack, change journal, camera projection & gizmo math, asset scanner, and command completion.
- **Dependencies**: `rune` (git pinned to `fe9b5cfd5409`, lean features without media/hunspell/svg), `aero-live` (path), and `aero-codec` (path, pure-Rust zero-external-dep image decoding for `shot` PNGs and `Files` asset thumbnails).
