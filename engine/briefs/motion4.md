# Motion, fourth round: hear it, walk on it

Read `COMMON4.md` first (not `COMMON3.md`). What is new since your last round: your four crates are committed. They pass under Rattle (55, 7, 40, 10). `engine/.aero/sdk` now exists, so check yourself: `cargo aero rattle aero-audio`. **`System::load` with empty bytes means "start again from nothing"** (used by `restart`). `open`, `keep`, `restart`, `play`, `shot` work: read `cargo aero help` and `crates/aero-game/src/commands.rs`, and use a hidden `aero-run` with a scratch folder to try things in the real game.

You own `aero-audio`, `aero-sound`, `aero-shape`, `aero-terrain`, and the new `aero-speaker`.

**A. `aero-speaker`: sound leaves the computer.** Today nothing opens a sound device.
- Open libraries at run time with `dlopen` (see how `aero-window` and `aero-gpu` do it; no `#[link]`, no crates). PipeWire if it is good without its header macros, otherwise ALSA's `libasound.so.2` (its `default` goes to PipeWire). The one interface: `Speaker::open(rate, fill: impl FnMut(&mut [f32]) + Send)`, with `latency()`, `lost()` and `is_alive()`.
- A thread of its own with raised priority where that is allowed (rtkit is not needed; try and go on). It never allocates, locks or logs. Under 20 ms from mixer to device. Counts and repairs underruns. A device that disappears or changes: goes quiet, tries again each second, never blocks the game. No device: a silent one that keeps the time.
- Test on this machine **at a very low volume (under 0.02) or with silence**, for a few seconds at most: a person may be listening. Record what the monitor source or your own counters say as proof.

**B. `aero-sound` in real use.**
- Sounds from files: WAV and Ogg through `aero-assets`/`aero-codec`, loaded on another thread, reloaded when the file changes; music and long sounds streamed in blocks. A missing file is said once in the log and is quiet.
- The position in a sound comes from the audio thread. Doppler from `Body`/`Walker`/differences of place. The muffling ray comes through `System::ray` or a closure the app gives. Rooms: a `room` component (box, size of the reverb, how much) that fades as the listener walks between rooms.
- Automatic sounds without scripts: hits from the physics events with the strength of the hit, footsteps from walkers by distance walked, each by the material's name. The synthesiser makes at least 30 good effects (steps on 6 grounds, impacts of 6 materials, doors, coins, jumps, shots, explosions, lasers, engines, water, wind, birds, interface) and 4 music pieces that react to `intensity`. Check them by numbers (loudness in LUFS, peaks, spectrum, no clicks), and render each to WAV under `target/` to compare.
- What an agent hears: `heard` lines are short and useful ("steps behind left, close"). At most the six that matter, no repeats.
- Over 25 tests.

**C. `aero-terrain` as a `System`.** A `terrain` component (size, height, seed, kind such as hills, mountains, islands, canyon, dunes) that makes ground in the running game: made in the background in tiles, changed live within one frame for a small change.
- Live link verbs through the hook that `aero-game` has for extra commands (if there is none, give the exact patch): `ground raise X,Z RADIUS AMOUNT`, `flatten`, `smooth`, `paint MATERIAL`, `road`, `river`, `at X,Z` (height, slope, material). Edits are saved, undone and replayed with the game.
- Quadtree LOD with morphing or skirts for 4 km × 4 km, tiles as `aero_render::Shape` plus splat weights. Give the arrays the renderer needs (positions, normals, 8 weights) and document them; the orchestrator writes the drawing.
- Heights for `aero-physics` (already has a height field) and walkable ground for `aero-nav`.
- Grass and scattered things: deterministic blue noise by tile, by slope, height, material and distance from roads; across tile borders without gaps or overlaps. As compact instances (position, turn, size, kind: 16 bytes). Two million blades in view must be possible; the renderer thins them by distance.
- Caves and overhangs: an optional second layer from a signed distance field with surface nets, only where asked.

**D. `aero-shape`.** Curved booleans fast: 5k against 5k triangles under 30 ms (BVH, only cut what touches). The words for shapes are complete: every primitive, transforms, mirror, repeat (line, ring, grid), bevel, lathe, sweep, booleans, named parts and materials for parts. `shape("…")` never panics, errors say what is wrong and where, and results are cached by text. 60 examples that make useful things (chair, table, barrel, crate, door, window, stairs, arch, column, bridge, fence, lamp, sword, tree, rock, house, wheel, bottle, …), each closed and with good normals. Render a sheet of them with `aero-render`'s `Picture` (see `apps/render-check`) and look at it yourself.

Keep functions small and files under 500 lines. Everything passes under Rust and Rattle. Update `notes/motion.md`. In the report: what works, what is weak, numbers, patches.
