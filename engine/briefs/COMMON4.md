# Fourth round: read first. It replaces COMMON.md, COMMON2.md and COMMON3.md

**The place has changed.** The engine is back on its own drive. You work in `/run/media/amrhares/DATA/engine/aero-dream-agents/engine` (branch `agents`), and nowhere else. Everything under `/home/amrhares/engine-work` is old: don't read or change it. The orchestrator works in `../../aero-dream` and merges.

1. Read `.claude/skills/rattle-rust/SKILL.md`, `.claude/skills/engine-crate/SKILL.md`, your notes in `engine/notes/` and your brief. Read code only where you need it.
2. In `engine/`: `export CARGO_TARGET_DIR=$PWD/target/AREA AERO_OUT=$PWD/.aero/AREA AERO_SDK=$PWD/.aero/sdk CARGO_BUILD_JOBS=4 CARGO_NET_OFFLINE=true CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_RELEASE_DEBUG=0`, with your area's name. Stay under 6 GB.
3. The Rattle compiler works here: `cargo aero check CRATE` tests with both. Both must pass at the end. Look at the numbers of passed tests, not only for "ok".
4. Up to four agents work here at once. Edit only the crates and notes that your brief names. To need a change elsewhere, put the exact patch in `engine/notes/patch-AREA.diff` and test it in your own copy. Never commit, stash, switch branches or reset: the orchestrator commits.
5. Never loosen a test to make it pass. No stubs, no faked results. If something doesn't work, say so in the report.
6. Try your work in the real game, not only in tests: `scripts/try.sh FOLDER fast|integrated builder "step 5t; shot 640"`. Small scenes are in `fixtures/scenes`; copy one to your own `target/AREA/`. Look at every picture you make, with your image tool. Don't build demo games or other content beyond the smallest scene that shows the feature.
7. The integrated GPU also drives the screen of a person who is working. A shader that hangs it takes their desktop down. Try new shaders on `fast` first, always with validation (`try.sh` does that).
8. Work long and in depth. When a part is done, measure it, look for what is weakest and improve that. Stop when the brief is done well, not when it first works. Keep your reading small, and don't print long files or logs.
9. Report in under 400 words: what works, what is weak, numbers before and after, patches.

## New since your last round
- Components for the world live in `crates/aero-script/src/components/`. A new one also goes into the `Needed::of` list in its `mod.rs`. Name in your report which lines you added there.
- `System::step(&mut self, world, around: &Around)`: `Around` holds the pool, `dt`, rays (`around.ray`), blasts and the other things that systems share. `wall_ray` is gone. Read `crates/aero-game/src/game.rs`.
- New components: `breakable`, `blast`, `smoke`, `water`. Walls break into pieces, blasts travel as shock waves, smoke is moved by walkers and bodies, water carries things. See `crates/aero-mech/src/rubble.rs`, `crates/aero-physics/src/water.rs`, `crates/aero-render/src/air.rs`.
- `aero_render::Library` finds models: `Library::put(name, shape)` instead of `add_shape`.
- Shader data: never tuples, never `mat4 at[]` in a scalar buffer block, and `X at[]` where `X` is itself a `buffer_reference` is an array of pointers. See the skill.
- Pictures of the same moment differ by light noise. Compare with `scripts/picture.py same|differ A B`.
