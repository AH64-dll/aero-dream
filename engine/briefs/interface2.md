# Interface, second round: `aero-shader`, `aero-ui`, `aero-fx`, new crate `aero-draw`

**A. `aero-shader` must compile everything that a modern renderer writes.** The engine now depends on it alone.
- `shaders/*.glsl` in the engine have to compile in the tests, with `shaders/aero.glsl` as the include.
- Write at least 150 small shaders as tests, one for each feature as people really write it: every type and every image, sampler and texture kind (float, int, uint), every builtin function with each overload, every operator on vectors and matrices, swizzles on the left side, arrays of arrays, structs in structs, `const` arrays, `switch`, nested loops with `break` and `continue`, early `return`, `inout` of array elements and swizzles, function overloading, `#define` functions, buffer references to structs that hold buffer references, pointer arithmetic on references, `nonuniformEXT` in each place, unsized array `.length()`, 16-bit and 8-bit and 64-bit storage, packing functions, subgroup functions, task shaders with payloads, mesh shaders with per-primitive outputs, `gl_Layer`, ray queries, fragment depth and discard, derivatives, `textureGather` with offsets, `textureGrad`, atomics on images and on buffer references, shared arrays, specialization constants.
- Where a result can be computed, run it with the CPU interpreter and on the GPUs with `shader-check` style code, and compare. Write a generator of random valid compute programs (integers and floats, loops, functions, arrays) and compare interpreter, optimised and unoptimised code on the GPU for at least 2,000 programs.
- Errors never panic: damage the sources at random 20,000 times.
- Ray queries need acceleration structures by address: support `accelerationStructureEXT(uint64_t)` or `uvec2` conversion from `GL_EXT_ray_query`.
- Optimiser: inline functions with several blocks, common subexpressions across blocks, dead branch removal, vector constants. Measure the size before and after.

**B. `aero-draw`: draws 2D on the GPU with `aero-gpu`.** Read `crates/aero-gpu` and `apps/gpu-check` first. One pass, one pipeline, bindless, one mesh-shader or vertex-pulling draw for thousands of things in order.
- Shapes: rounded boxes with borders, soft shadows, gradients, circles, arcs, thick lines, triangles and paths, images, nine-slices, clip boxes, transforms. All antialiased by distance.
- Text from an atlas of distance fields through a trait, so that `aero-font` can plug in. Use the test font until then. Outline, glow and shadow.
- Sprites for 2D games: 100,000 in under 1 ms of GPU time on the RTX 4050, with sheets, layers, tints and rotation.
- Labels and sprites in the 3D world: takes a view-projection matrix and an optional depth image.
- Draws the display list of `aero-ui`. Compare its pictures with the software rasteriser's: the mean difference stays under 1 of 255.
- `examples/` that write PNGs of a full game interface. Look at your own pictures and fix what looks poor. Defaults should look like a finished modern game, not like a debug menu.

**C. `aero-fx` on the GPU.** Everything that the CPU `step` can do, except the collision callback, which becomes collision with a depth image given as an input. Draw soft, lit, sorted particles with flipbooks made by your own code, plus ribbons and beams. Presets must look good: write PNGs of each at three moments and improve them. 1,000,000 particles in under 2 ms on the RTX 4050.

**D. `aero-ui`.** At least 40 tests: layout against hand-made results, focus by pad, text editing with Unicode, scroll, drag and drop, right-to-left. Fix what the software rasteriser skips.

Update `notes/interface.md`.
