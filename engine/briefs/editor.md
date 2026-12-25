# The editor for people: `engine/editor`

Agents change the running game through the live link. A person needs the same powers with a mouse: this is a desktop program beside the game, made with Rune (https://github.com/anomalyco/rune, revision `fe9b5cfd5409a32d66958d3ecad4645197ae2c75`), the Rust GUI framework.

You are new to this project. Read `docs/ENGINE-PLAN.md` sections 5 and 6, `crates/aero-live/src` (the protocol: `server.rs` has `ask`), `crates/aero-world/src/schema.rs`, `crates/aero-game/src/commands.rs`, and `apps/aero-run`. Then read Rune's own examples and source before you design: don't guess its interface.

**Rules that differ from the common ones.** This is plain Rust in its own Cargo workspace at `engine/editor` (add it to `exclude` in `engine/Cargo.toml`: that one line is yours to change). It may use Rune and what Rune needs, and `aero-live` by path, and nothing else unless it saves a lot of work. For this one brief you may download those crates. The disk is small: stay under 3 GB, build without debug information, and delete the target folder at the end. If Rune can't be built or can't do what is needed, say so early in your report with evidence, and build the same thing on the smallest Rust GUI library that works.

**What it does**
- Starts a game folder (`aero-run FOLDER`), or connects to one that runs, and reconnects by itself after a crash or restart. It never freezes when the game is slow: the link has a thread of its own.
- **Things**: a tree of entities with parents, search with the link's patterns, many selected at once, rename, copy, delete.
- **Details**: every component of what is selected, with a fitting control for each kind of field, made from the schema: numbers that can be dragged with their limits, colours, angles in degrees, names of entities with completion, texts. A component that a script has just invented shows up without any change to the editor.
- **View**: pictures from `shot` or something faster if you find a clean way (propose it, with the patch), a camera that flies, click to select, handles to move, turn and scale with snapping.
- **Files**: the game's assets with small pictures; drag one into the view to place it.
- **Time**: pause, step, slow, real, save, load, record, replay.
- **Tuning**: sliders for `sky` and `look`, with the picture beside them.
- **Log, costs and changes**: warnings, `perf` as a small graph over time, and what agents changed in the last minute, with who did it and undo for each.
- A command line at the bottom with the link's own words, history and completion.
- Undo and redo through the link, so that a person's and an agent's steps don't undo each other.
- Keyboard for everything that is done often. Dark, calm, dense, readable at every scale, nothing that looks like a template.

**Design it first.** Write `editor/DESIGN.md` (one page: layout, colours, sizes, what is where and why), then build. Make screenshots, look at them and improve them, at least three rounds.

**Tests.** The model behind the interface is separate from drawing and has tests: parsing of link replies, the tree, edits that become commands, reconnecting. One test runs a real `aero-run --hidden` with a small world and does ten edits through the model.

Notes: `notes/editor.md`, with how to run it and what is weak.
