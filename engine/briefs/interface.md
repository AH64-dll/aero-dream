# Area: interface and shaders

Crates: `aero-shader`, `aero-ui`, `aero-fx`.

**aero-shader**: our own compiler from GLSL to SPIR-V. Do this first, since the renderer waits for it.
- Input is Vulkan GLSL 4.60 as a modern renderer writes it: vertex, fragment, compute, task and mesh stages; `layout` for sets, bindings, push constants, specialization constants and workgroup sizes; uniform and storage buffers with `std430`, `std140` and `scalar` layouts, `readonly`, `coherent`; buffer references (`GL_EXT_buffer_reference`); nonuniform indexing of unsized descriptor arrays; combined and separate samplers, every texture and image built-in incl. gather, `texelFetch`, `textureLod`, `textureGrad`, sizes; shared memory, barriers, atomics on buffers and images (32 and 64 bit); 8, 16 and 64-bit integers, 16-bit floats; subgroup operations; ray queries; `GL_EXT_mesh_shader`; structs, arrays, matrices, swizzles, functions with `in/out/inout`, all control flow, `const` and constant folding, all built-in functions; `#include` through a callback, `#define` with arguments, `#if`, `#extension`, `#line`.
- Output is valid SPIR-V 1.6 for Vulkan 1.3, with structured control flow, right decorations, only the needed capabilities, and names for debugging. Then an optimizer: variables to SSA, constants, dead code, common expressions, inlining. The drivers do the rest.
- Reflection: entry points, stages, bindings, push constant and buffer layouts by field, so the engine can check them against its Rust structs.
- Errors have file, line, column, the source line and what was expected, for several errors at once. It never panics or hangs on any input.
- Fast: a 500-line shader in under 5 ms.
- Check it: write your own SPIR-V validator for structure, types, layout and dominance, as a test helper. If `spirv-val`, `spirv-dis` or `glslangValidator` can be found on the machine, use them too. Also write an interpreter for the SPIR-V that you emit, enough to run compute shaders on the CPU, and compare results with hand-written Rust on many random inputs. This is the strongest test that you have. Add a small test app, `engine/apps/shader-check`, that compiles to a real `VkShaderModule` and compute pipeline through `libvulkan.so.1` and runs it on both GPUs, comparing outputs (link name `:libvulkan.so.1`).

**aero-ui**: draws nothing itself. It turns a tree into a list of quads, glyphs and paths for the renderer.
- Text through a trait that `aero-font` will meet (that crate is being written by another agent: define the trait, with a simple built-in test font).
- Layout: rows, columns, wrap, grid, stack, absolute, percent, min, max, aspect, padding, gap, scroll, clip, anchors for HUDs, safe areas, scale by screen, right-to-left mirroring. Incremental: an unchanged tree costs nothing.
- Style: fills, gradients, borders, per-corner radius, shadows, blur request, images, nine-slice, transforms, opacity, blend. Themes by named tokens.
- Widgets: text with rich spans, button, toggle, slider, list with thousands of rows, tabs, text field with selection and undo, dropdown, dialog, tooltip, progress, key prompt, radial menu, minimap frame, damage numbers, subtitles, health bars.
- Input: mouse, touch, keyboard and pad. Focus moves by direction and always finds something. Capture, bubbling, drag and drop.
- Motion: springs and curves on any property, enter and leave transitions, layout animation, staggering, typed-out and per-letter text effects. Shapes: vector paths with fill, stroke, trim and morph, for motion graphics.
- In-world panels: the same tree on a plane in 3D. An accessibility tree with roles and labels: the live link reads that to tell an agent what is on screen.
- A software rasterizer in tests, to compare pictures.

**aero-fx**: particles and effects as data.
- Emitters with rates, bursts, shapes (point, cone, box, sphere, mesh surface, line), curves and random ranges over life, forces, drag, noise turbulence, attractors, collisions through a callback, sub-emitters, ribbons and trails, beams, flipbooks, lights, sorting.
- One description runs on the CPU here and can be packed for a GPU compute shader (define the packed layout, and write that shader in GLSL for your compiler, with a test that both agree). 100,000 particles on the CPU in under 1.5 ms on 6 threads.
- Presets: fire, smoke, sparks, explosion, dust, rain, snow, magic, blood-free hit, water splash, portal, leaves.
- Screen effects as data: shake by trauma, hit pause, flash, chromatic pulse, slow motion.
