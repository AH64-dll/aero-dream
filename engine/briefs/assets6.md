# Assets, sixth round

You own: `aero-codec`, `aero-model`, `aero-font`, `aero-cluster`, `aero-assets`, `aero-paint`, and in `aero-render`: `textures.rs`, `flat.rs`, `mesh.rs`. In `data.rs`, `draw.rs`, `frame.glsl`, `surface.comp.glsl` and `ground.glsl` you make small edits. Your fifth round is merged, except `notes/patch-assets.diff`: I read it and found faults. Fix them while you apply it.

1. **Texture streaming that is right.**
   - The shader works out its level from `textureSize` of the image that is loaded now, not of the whole picture. So a feedback of 0 always means "one more", and everything loads one level more than needed. Send a signed level (add 16), and add `current_mip` when you read it.
   - `textureLod` instead of `textureGrad` loses anisotropic filtering on floors. Keep `textureGrad`, and make its gradients longer where the lowest level has to be higher.
   - Only `m.image` was reported, never `surface` and `bumps`, so these would stay blurred. Report a different one of a material's pictures in each frame. The ground (`ground.glsl`) has up to three looks with three pictures each, tiled at two sizes: report those too.
   - The feedback buffer is never cleared, so what was seen once stays wanted. Rays and mirrors read pictures too: decide what level they need.
   - `rebuild_image` reads the lower levels from disk on the render thread in each step. Copy them on the GPU from the old image instead (add it to `aero-gpu` if it can't yet: you may edit `aero-gpu/src/frame.rs` for that).
   - Prove it: a scene with 60 pictures of 2048² in a 64 MB budget, with a camera that flies through. Report the hitches (worst frame), the memory, and pictures at three places against everything loaded.
2. **Letters.** `DynamicSdfFont` in `flat.rs`, from your patch. No fixed paths of one Linux system: a font file of the game first, then the built-in one, then what fontconfig folders offer. Arabic, Latin and mixed lines have to look right at 12 px and at 60 px.
3. **Painted materials in the world.** `aero-paint` makes 42 seamless materials, but no component can use them. Let `material look=NAME` (or a recipe) make colour, normal and surface pictures on a worker thread, packed as BC7/BC5, kept in the cache folder. Then give the eight looks of the ground (`ground grass`, `rock`, `sand`, `snow`, … see `looks_of_ground` in `scene.rs`) such pictures by default. The ground is what people see most: compare pictures near, at 20 m and at 200 m until no pattern repeats visibly and nothing shimmers.
4. **Compact clusters**: finish the switch in the shaders from your patch if it makes the whole frame faster or saves at least a third of the memory. Measure first with a scene of several million triangles. If it doesn't, remove the code.
