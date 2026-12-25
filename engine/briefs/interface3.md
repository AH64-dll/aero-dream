# Interface, third round: materials from nothing, one particle system, a HUD in the game

Read `COMMON4.md` first (not `COMMON3.md`).md` too). New since your last round: `aero-render` draws `effects` through your `GpuEmitter` (`crates/aero-render/src/effects.rs`), sprites and labels through `flat.rs`, and `aero_shader::AERO_GLSL` is the shared include. `engine/.aero/sdk` exists: `cargo aero rattle CRATE` checks a crate with Rattle, and all yours pass today. Shaders in `.aero/spirv` are compiled by your own compiler. `cargo aero help` lists the tools; a hidden `aero-run` on a scratch folder shows the real game.

You own `aero-shader`, `aero-ui`, `aero-fx`, `aero-draw` and the new `aero-paint`.

**A. `aero-paint`: materials that need no files.** Games must look rich before anybody imports a texture.
- From a name and a few numbers it makes tiling base colour, normal, roughness, metalness, height and occlusion, as pixels plus mips ready for the GPU (BC7/BC5 through `aero-codec`/`aero-assets`). 512² in under 30 ms on 8 threads, 1024² under 100 ms. Without the GPU, the same bits each time and with any number of threads.
- At least 40: oak, pine, planks, parquet, bark, granite, marble, sandstone, slate, cobbles, pebbles, gravel, sand, mud, dirt, grass, moss, snow, ice, clay brick, old brick, concrete, plaster, painted wall, roof tiles, floor tiles, hexagon tiles, brushed steel, rusty iron, copper, gold, painted metal with chips, sheet metal with rivets, plastic, rubber, leather, linen, wool, carpet, cardboard, lava.
- A small text language to change and combine them: `oak planks=6 wear=0.4 | wet 0.3`, `mix brick moss by height`. Errors that explain themselves. Never panics.
- Physically sensible values (measured albedo ranges, metal or not). No visible repetition at 4×4 tiles, true height-based detail (bricks have edges, wood has pores), normals that match the heights.
- Render each on a sphere and a wall with `aero-render`'s `Picture` in sun and in shade (see `apps/render-check`), look at them yourself, compare with what the real material looks like, and improve at least three rounds. This is the most important part of your work: aim at what a good material artist would sign.

**B. One particle system for the whole scene.** Today each emitter has its own buffers and its own dispatches, so fifty torches cost fifty times. Make one pool on the GPU for all emitters: one simulation dispatch, one sort, one or two draws. Emitters are rows in a table.
- 200 emitters with 200,000 particles together under 1 ms on the RTX 4050, 1 M under 2 ms. Adding or removing an emitter costs nothing for the others. A pool that is full drops the least visible first.
- The app still needs an order between sprites, words and particles by layer and depth: keep a way to draw ranges (for example 32 depth slices, or per layer).
- Give `aero-render` the exact new `effects.rs` as a patch file in `notes/`, tested in your own copy.
- Better looks: fire with real shape (tongues, sparks, light on smoke), smoke lit through six-way or normal-based light with self-shadow, dust in sunbeams, water splashes with refraction-like highlights, magic, lightning beams, trails and ribbons on moving things. No hard edges against geometry, no popping, good at 5 cm and at 100 m. Look at each at five moments, by day, at night and against a bright sky.

**C. The game's own interface.** `aero-ui` as a `System` with a `ui` text file in the game's folder and live edits:
- A compact text format for screens (`column`, `row`, `text`, `bar value=player.health.now max=…`, `button "Play" does=start`, `image`, `list`), with values bound to `entity.component.field`. It reloads when the file changes and shows errors on screen and in the log.
- Buttons send named events that scripts can read. Focus works by mouse, pad and keys. Screens fade and slide; bars and numbers move smoothly.
- For agents: a text of what is on screen (`see` can say `button Play (focused), health 60/100`), and pressing by name.
- Six complete examples that look like finished games of different kinds: main menu, action HUD, inventory, dialogue, settings, results. Look at the pictures at 1280×720, 1920×1080 and 2560×1080 and with text one and a half times as large.

**D. The shader compiler.** Whatever the above and the renderer's shaders need. Also measure on the GPU: our compiled renderer shaders against `glslang -Os` ones in `.aero/borrowed` (time of each pass), and close any gap above 3%.

Keep files under 500 lines. Everything passes under Rust and Rattle. Update `notes/interface.md`. In the report: what works, what is weak, numbers, patches.
