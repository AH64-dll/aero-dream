# Files: `aero-font`, `aero-model`, `aero-codec`, new `aero-assets`

You wrote the first versions. The drive took some files with it. `aero-codec` and `aero-model` are whole again (`process.rs` was written anew by somebody else: check it against what you remember, and make it better). `aero-font` was rescued without `raster.rs`, `ucd_join.rs` and `ucd_lb_a.rs`: `/home/amrhares/engine-work/incomplete/aero-font` (read only).

**A. `aero-font`.** Copy it into `crates/`, write the missing modules again, and test hard: Arabic joining, marks and mixed directions against HarfBuzz tools or Python's fontTools if the machine has them, line breaking against the rules' own examples, 40 tests or more, damaged fonts.

**B. `aero-model`.** The renderer (`crates/aero-render/src`: read how it imports) takes one mesh with one material. Give it what it lacks: one draw part per primitive with its own material and textures, external buffers and images next to a `.gltf`, vertex colours, all names of nodes and clips. Every sample model you can make in tests: skins, morphs, sparse accessors, negative scales, many primitives.

**C. `aero-assets`: drop in a file and it works.** `Assets::new(folder, cache)`, `get(name) -> Handle`, never blocking the frame: files load and convert on the job pool, and a stand-in is there until then. Whatever is asked for by name is found with or without its ending, in any subfolder, with a clear message and near names if not.
- Every type: glb, gltf, obj, png, jpg, hdr, tga, wav, ogg, ttf, otf, json, and text levels. Recognised by content, not by ending. A file that can't be read gives a message that says what is wrong and what to do.
- Converted results are kept in the cache by a hash of the content and the converter's version: meshes, textures in BC7, BC5 and BC4 with mips (make BC7 several times faster: measure quality and speed), sounds, font atlases. The second start reads only the cache.
- A changed, replaced or removed file is noticed within 300 ms and swapped in while the game runs. A broken new version keeps the old one.
- A budget in bytes: what isn't used is let go first.
- Atlases for sprites and for glyphs in distance fields, filled while running. This implements the `SdfFont` trait of `crates/aero-draw` with real fonts and Arabic shaping.
- Textures and materials made by a formula, with a small text form that an agent can write: noise, bricks, planks, stone, metal scratches, moss, rust; colour, normal, roughness and height together, repeating without seams.
- `pack`: a whole game's assets in one file for shipping, read by mapping it, checked by hash.
- A report for each import, short enough for an agent: `robot.glb: 12 parts, 48,200 triangles, 3 clips (idle walk run), 41 bones, 2 textures missing: skin.png`.

**D. Tests.** 60 or more in `aero-assets`, with damaged files, files that change while they are read, name clashes, a full cache disk, and 1,000 files. Numbers for cold and warm start of a folder with 200 mixed files.

Notes: `notes/assets.md`.
