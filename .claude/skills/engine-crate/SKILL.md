---
name: engine-crate
description: How engine/ is laid out, built, tested and measured, and what a finished engine crate looks like. Use when adding or changing a crate, app, test or benchmark there.
---
# Working on an engine crate

The design is `docs/ENGINE-PLAN.md`. Code rules are in the `rattle-rust` skill: read it first.

```
engine/crates/NAME   libraries, compiled by rustc and Rattle
engine/apps/NAME     programs, compiled by both
engine/tools/NAME    developer tools, rustc only
engine/editor        the Rune editor, a workspace of its own
```

A new crate's `Cargo.toml`: `name`, `version.workspace = true`, `edition.workspace = true`, `[features] rattle = []`, and only `path` dependencies. C libraries go in `[package.metadata.aero] link = ["vulkan"]`.

| Command, from `engine/` | Does |
|---|---|
| `cargo aero check [CRATE..]` | tests under rustc, then under Rattle |
| `cargo aero build APP [--release]` | a native Rattle program in `.aero/bin` |
| `scripts/hidden-desktop.sh [--scale 1.5] COMMAND` | a desktop that nobody sees, for anything that opens a window. In it, `scripts/hands.py "at 960 540, click, key w 1"` plays and `scripts/see.py FILE.png` looks. Never open test windows on the person's screen |
| `scripts/check-all.sh [quick]` | everything: both compilers, shaders, games on both GPUs. Before each commit |
| `scripts/try.sh FOLDER fast builder "step 5t"` | one scene, hidden and validated. Small ones lie in `fixtures/scenes` |
| `scripts/live-times.sh FOLDER` | how long each live command takes |
| `scripts/check-view.sh FOLDER fast` | the moving pictures that an editor shows |
| `python3 scripts/agent-test.py new FOLDER`, later `check FOLDER` | 20 tasks for an agent that has never seen the engine |
| `python3 scripts/closer.py OUT IN X Y [SIZE]` | a part of a picture, 4 times larger. `sheet.py` puts many side by side |
| `cargo aero module CRATE` | a hot-swappable `.so` |
| `cargo run --release --example bench -p CRATE` | that crate's benchmark |

When several agents work at once, each first runs `export CARGO_TARGET_DIR=$PWD/target/AREA AERO_OUT=$PWD/.aero/AREA AERO_SDK=$PWD/.aero/sdk CARGO_BUILD_JOBS=3`.

## Conventions
Metres, seconds, radians, kilograms. Y is up, -Z is forward, right-handed. Colours are linear. Time comes in as `dt` or a tick, never from a clock. Use `aero_math` types in every public interface.

## A system with its own commands
A `System` (in `aero-game`) may give `commands()` (name, help: the first line is shown in the list, the rest by `help NAME`) and `command()`. It answers `Said::Words`, or `Said::Edit("add ..")` when it changes something, so that `undo`, `keep` and saves know it. `troubles()` tells agents, right behind their edit, what no field can know: a model that isn't there. Each once.

## Work only for what changed
A scene may hold 10,000 things of which three move. `Table::version` is another number whenever any row may be different, `Table::who` whenever other entities have it: compare them first. The renderer follows the notes in `things.rs` (moved, born, gone, restyled, retinted) and keeps its lists on the GPU (`kept.rs`, `shelf.rs`). Whoever adds something that is drawn there writes such notes too. Tests for this kind of code make thousands of random changes and compare with one that starts from nothing.

## Passes that trace rays
Rays that only ask how much light comes from everywhere say `#define SOLID 4u` before `render/trace.glsl`: they meet leaves as small solid triangles, which takes a third of the time. What rays meet must be cut into the same triangles as what is drawn, or black patches appear.

Shaders are read from `shaders/` at run time: change, run, measure, without a build. `play wait 2s` as player and then `perf` as builder gives milliseconds for each pass. Measure on both GPUs, at the size you will name, while nothing compiles (that alone turned a tick of 5 ms into 71). To find which shader made a pass slower, put the committed version of one file back (`git show HEAD:./shaders/...`) and measure again, then narrow it with stubs (`if (true) return ...`). The code every ray runs (`trace.glsl`, `ground_far`) has a cliff: a few more live values or a bit more code can double the whole pass, also in scenes that never take that branch. The last line of `perf` is the worst turn of the main loop in ten seconds and what it was busy with: means hide stumbles. Where the processor's time goes: `scripts/prof.py target/release/aero do GAME -- "open; step 10s; close"` (functions, or `-l` for lines; also for a test program). Use it before changing anything for speed: twice the culprit was something nobody suspected. `scripts/stumble.sh GAME fast "COMMANDS"` says what a live change costs. Whatever takes over 2 ms and isn't part of a tick goes to `aero-render/src/beside.rs` (a thread, once) or gets a budget for each picture, unless `renderer.waits`.
- A group of lanes is as slow as its slowest one. Let whole groups rest instead of every second lane, give each lane a ray by listing pixels first (`picked.glsl`) or by a narrower dispatch (`spare_of`).
- Neighbours trace together only at the same place in the program. One `if` with the ray behind it, whose start and way were chosen before, took half as long as two ifs with a ray each, and as a loop over both.
- Glass has its own mask (2). A shadow ray stops at solid things (1) at once, and asks for glass only where someone would see it (`gets_through`, else `is_blocked`).
- Where many results are averaged, choose one light by how much it matters and divide by its chance.
- `Pixels` lowers the size of the picture first, then halves the rays (`SPARE`, `--spare`), then goes on with the size.

## Finished means
1. `cargo aero check` passes, with tests of behaviour that could really break, including bad input.
2. Every file is at most 500 lines, every line at most 110 characters, one job per file. `lib.rs` is a short map of the crate with one usage example.
3. Public items have a one-line comment that says what the reader can't see from the name. Comments explain why, not what.
4. `examples/bench.rs` prints timings for realistic sizes, and `engine/notes/AREA.md` records them with the machine and date.
5. Nothing is stubbed, faked or silently ignored. What isn't supported returns an error and is listed in the notes.
- When you create a crate, write `src/lib.rs` before `Cargo.toml`. A manifest without a source file breaks everybody's build.

## State that is saved
Whoever joins a network game goes on from a snapshot, so everything that the next tick reads must be in it, or be worked out the same way: caches, what sleeps, what was found last tick. Test it like `a_restored_pile_goes_on_the_same`: restore at many ticks, step both, compare bytes. `record r`, `step 200t`, `record stop`, `replay r` does the same in a game.

## World or script changes

Run `bash scripts/check-scripts.sh` from engine/ for live migration and delayed crash recovery.
The intentional child failures are expected. Check the final exit status and restored tick.
Keep the guarded Game::tick distribution alongside the script-only measurement, including
snapshot ticks. See engine/notes/supervisor.md for scope. Publish only committed worlds
to the supervisor. The live link also uses Game::play on temporary copies.

A new component goes in `aero-script/src/components/` and into the `Needed::of` list in its `mod.rs`.
Pictures of the same moment differ by light noise: compare them with `scripts/picture.py`, never byte by byte.

## What is seen but isn't the world
Rubble at a wall's foot, dust films, crumbs, sparks: these belong to the picture (`aero-app/src/ruins.rs`, `aero-render/src/library.rs`), never to entities. A thing made by a tick must be in the snapshot, or a restored game and a network guest go different ways (`scripts/check-together.sh`, `bin/restore.sh`-style same-end test). Vertex colours with alpha 0 are the whole colour (`RAW`): the inside of a broken wall; alpha 1 multiplies the material.
