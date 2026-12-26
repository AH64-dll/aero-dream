# Sixth round: read first. It replaces the older COMMON files

**The place.** The USB drive failed twice, so work goes on inside the computer: `/home/amrhares/engine-work/now-agents/engine` (branch `agents`), and nowhere else. Never write below `/run/media`. There are only 11 GB free for four of you: keep one target folder, only `--release` builds, `CARGO_INCREMENTAL=0`, and delete what you no longer need. The engine's programs are built in `target/release`; the lead builds there, you don't.

1. Read `.claude/skills/rattle-rust/SKILL.md`, `.claude/skills/engine-crate/SKILL.md`, your notes in `engine/notes/` and your brief. Read code only where you need it.
2. In `engine/`: `export CARGO_TARGET_DIR=$PWD/target/AREA AERO_OUT=$PWD/.aero/AREA AERO_SDK=$PWD/.aero/sdk CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=4 CARGO_NET_OFFLINE=true CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_RELEASE_DEBUG=0`, with your area's name. Stay under 2.2 GB (`du -sh`).
3. The Rattle compiler works here: `cargo aero check CRATE` tests with both. Both must pass at the end. Look at the numbers of passed tests, not only for "ok".
4. Up to four agents work here at once. Edit only the crates and notes that your brief names. To need a change elsewhere, put the exact patch in `engine/notes/patch-AREA.diff` and test it in your own copy. Never commit, stash, switch branches or reset: the orchestrator commits.
5. Never loosen a test to make it pass. No stubs, no faked results. If something doesn't work, say so in the report.
6. Try your work in the real game, not only in tests: `scripts/try.sh FOLDER fast|integrated builder "step 5t; shot 640"`. Small scenes are in `fixtures/scenes`; copy one to your own `target/AREA/`. Look at every picture you make, with your image tool. Don't build demo games or other content beyond the smallest scene that shows the feature.
7. The integrated GPU also drives the screen of a person who is working. A shader that hangs it takes their desktop down. Try new shaders on `fast` first, always with validation (`try.sh` does that).
8. Work long and in depth. When a part is done, measure it, look for what is weakest and improve that. Stop when the brief is done well, not when it first works. Keep your reading small, and don't print long files or logs.
9. Report in under 400 words: what works, what is weak, numbers before and after, patches.

## New since your last round
- Everything from the last round is merged, except where your brief says otherwise. Two crates now meet inside `aero-render` and `aero-app`: edit only the files there that your brief names, and keep each edit in a shared file (`draw.rs`, `data.rs`, `frame.glsl`, `lib.rs`) as small as it can be. Another helper may edit the same file at the same time: read it again right before each edit, and never write back an old copy.
- `scripts/live-times.sh FOLDER "command"...` starts a game without a window and says how long each command takes and how many bytes it answers. Write `pace step` first when you need the same tick in each run. `perf` tells what each system costs, `perf gpu` what each pass costs.
- The ground: `terrain` component, `ground at|raise|lower|flat|road|undo`, scene `fixtures/scenes/hills`. Crates `aero-terrain`, `aero-render/src/ground.rs`, `aero-app/src/ground.rs`, `shaders/render/ground.glsl`.
- All pipelines compile on all cores (`book.rs`). A large function that a shader calls in several places is written out each time, and one of them took the driver 2 s: call it in one place.
- `Around::ray` gives the closest hit over all systems, and a `System` can have commands of its own: `System::command`.
- `scripts/check-all.sh` compares pictures with `fixtures/pictures` at its end (`aero pictures FOLDER`). If your work changes how a scene looks on purpose, name the scene in your report; the lead keeps the new picture.
- Shaders: no `fract(sin(x) * 43758.5)` for chance and no remainder through a float division. Both differ from one graphics chip to another. Count in whole numbers (`stir`, `chance`, `%` of `uvec`).
- Rattle panics when a number overflows, `rustc --release` doesn't: hashes and seeds need `wrapping_mul`.

## New since round five
- Rays: read "Passes that trace rays" in the skill `engine-crate` before you touch a shader that traces. Glass has its own mask, `is_blocked` ignores it. `--spare` runs with half of the rays, as slow GPUs do by themselves: your passes should cost less then too, if they can (`f.flags & SPARE`, `Renderer::spares`).
- The sky has real clouds; `sky.shade` is the depth of their shadows, `cloud_shade(f, at)` the sunlight that is left at a place, `sky_look` the sky in a direction.
- Weather: `sky.rain`, `snow`, `wet`, `white`. `weather.comp` changes the surfaces of everything that is in the picture before light falls on it, so your crate needs nothing for it. `weather.glsl` has `exposed_at` (under a roof or not).
- Water has a body: `waters_between` tells what water on a ray takes and adds.
- `picked.glsl`: how to list pixels first and trace only for those. `air_busy.comp` does the same for blocks of smoke.
- Scenes: `fixtures/scenes/tank` and `weather` are new. A shader file that is included twice counts once.
- Unsure whether a change made something slower? `perf` after `play wait 2s` as player, twice, on a quiet machine. Others measure at the same time as you: repeat before you believe a number.

## New since round six
- Hits: `aero_game::Hits` lists what hit what in this tick with materials (`STUFF`, `body made=metal`). Sound and effects already use it.
- `scripts/fuzz_live.py GAME fast SEED ROUNDS` throws random commands at a game. Folder of a run: `/tmp/aero-fuzz/GAME-SEED`. Use seeds above 1000, so that nobody overwrites the runs of others.
- When the card is full, allocations fall back to slower memory. `build` of ray structures works in groups of 64 MB.
- The shared tree must build all the time: if your change spans several crates, make it in one go. Others wait for you.
- Pictures lie if they come from an old program. Before you take the last ones, say in the notes which commit and which files they show.
