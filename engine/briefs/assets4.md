# Assets round four: everything a renderer needs, ready on disk

Read `briefs/COMMON3.md`, `briefs/COMMON2.md`, `notes/assets.md` and `.claude/skills/rattle-rust/SKILL.md` first.
**Rattle works again**: `cargo aero rattle CRATE` runs in seconds (SDK in `.aero/sdk`). Run it after each step. Your round three
passes it already (aero-assets 67/67, also with `mmap` off). At the end both compilers must pass.

You own `aero-codec`, `aero-model`, `aero-font`, `aero-assets` and a new crate `aero-cluster`. The renderer belongs to the orchestrator,
who is going to replace `aero-render`'s `assets.rs`, `mesh.rs`, `levels.rs` and most of `rig.rs` by what you make. So the public interface matters
as much as the speed. Put a complete example of how a renderer uses it into the docs of `aero-assets`, and compile it.

## 1. `aero-cluster`
Take `crates/aero-render/src/mesh.rs` (cutting) and `levels.rs` (coarser levels) as they are now, with their tests, into the new crate. It must not
depend on `aero-gpu`. The bytes of `Vertex`, `Cluster` and the word arrays stay as they are, since shaders read them. Then make it better:
- Error metric that also counts normals, UV seams and vertex colours, so that far versions keep their shading. Volume is kept.
- Skinned meshes: joints and weights go through simplification, so that characters have levels too. Morph targets: keep level 0 only and say so.
- Many parts with their own materials in one model: a cluster has one material. Vertex colours are kept.
- Parallel with `aero_jobs::Pool`, deterministic. Aim: 1,000,000 triangles in under 1.5 s on 12 threads. Groups that share borders stay watertight:
  test this by checking that for any error threshold the chosen clusters form a closed surface wherever the source was closed.
- Tests against hostile input: zero-area triangles, duplicate vertices, one-triangle meshes, huge fans, NaN, non-manifold edges.
- Measure for five shapes (make some yourself: a rock from noise, a statue-like blob from an implicit surface, a building with many flat parts, a skinned
  tube, foliage cards): triangles per level, the greatest distance to the source per level, time. Foliage of separate cards must not vanish: merge or
  widen cards so that the covered area stays.

## 2. Cooked models
`aero-assets` stores *everything* that a model needs in the cache: clusters with levels, parts, nodes, bones, clips (use `aero-anim`'s compressed clips
if its interface allows it), morphs, skins, material tables with texture names. A warm start parses no source file at all, only checks that it hasn't changed.
Loading is one read plus checks, and gives slices that can be copied to the GPU without rebuilding. Report the time for a 200 MB folder, cold and warm.
Version numbers, damage tests (cut anywhere, flip any byte: an error, never a crash), and no more than 64 bytes per vertex and cluster overhead without reason.

## 3. Texture streaming
Textures are stored so that the small mips (up to 64x64) come first and are ready in the first frame, and larger ones on request:
`request(handle, wanted_mip)` with priorities, a byte budget, eviction of what wasn't asked for lately. The interface has to work with "the GPU told me which
mips it wants" (a list of texture numbers and mips per frame). Test with a simulated camera path over 500 textures and a budget of 256 MB: never over budget,
no thrashing when the view alternates between two places, and the report says how many frames each texture was too coarse.
Colour, normal, and packed `occlusion-roughness-metal` maps, with the right BC format and mips for each (roughness grows where normals vary: Toksvig or better).
Cut-out alpha keeps its coverage in small mips.

## 4. Fonts
`DynamicSdfFont` grows: pages that are added or evicted, 5,000 different glyphs (Arabic, CJK if a system font has it) without a stall over 1 ms on the frame's
thread, and a fallback chain of fonts. One built-in font for games that bring none: make it with our own tools from outlines you define yourself, well enough
drawn that you'd put it on a title screen (letters, digits, punctuation, Latin-1), and embedded as Rust data under 100 KB. Look at it large and small.

## 5. Small things
`tests_hard.rs` under 500 lines. Drop `examples` that nobody needs. Update `notes/assets.md` with numbers and the honest list of weak spots.
Finish with `cargo test --offline --workspace` and `cargo aero rattle` for your five crates. Report in under 400 words.
