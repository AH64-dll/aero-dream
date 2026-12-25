# Assets, fifth round: big worlds in little memory

Read `COMMON4.md` first. You own `aero-codec`, `aero-model`, `aero-font`, `aero-assets`, `aero-cluster`. The renderer now uses them (`crates/aero-render/src/library.rs`, `draw.rs`, `detail.rs` and what they call). In `aero-render` you may edit `library.rs` and what is only about textures and loading; name each changed file in your report.

**A. Texture streaming that the GPU steers.** `TextureStreamer` exists and is tested, but nothing asks it for what the picture really needs. Each frame the GPU notes which texture and which mip each visible pixel wants (a small buffer, a few pixels in each 8x8 block, changing by frame), it is read back two frames later without waiting, and drives `request`. A budget in bytes, uploads spread over frames with no frame over 0.5 ms on the CPU, no visible jumps (a new mip fades in through the sampler's smallest level). 2 GB of textures in a 256 MB budget must look the same as all of it loaded, compared by picture.

**B. Memory.** Write down where the bytes are for a big scene, on CPU and GPU, then take out what isn't needed: source data kept after upload, whole files where slices would do, vertices that could be quantised (positions in 16 bits within a cluster's box, normals in 2 x 8), index data. A 10 million triangle scene under 250 MB on the GPU, with the same picture. Reading them back in the shaders must not cost more than 3 %.

**C. Loading and importing.** Drop any folder in and it works: glTF with external buffers and pictures, `KHR_texture_transform`, `KHR_materials_*` that the material can show, `EXT_meshopt_compression`, `KHR_mesh_quantization`, several UV sets, vertex colours, instancing. PNG in every form, JPEG progressive, HDR, KTX2/DDS with BC data. Errors say the file, the place and what to do. A file that changes while the game runs is swapped without a stall, also when it is half written. Fuzz every parser for a long time with your own mutation tests under Rust.

**D. Speed.** BC7 at least twice as fast at the same quality (measure PSNR against today). A cold start of a 200 MB folder uses all cores without freezing the running game (low priority, in slices). Warm start under 100 ms.

**E. Clusters.** Levels of detail that keep silhouettes and colour borders. Compare pictures of the five shapes at the distance where each level is used: nobody should be able to see the change. Foliage keeps its covered area. Speed: 1,000,000 triangles in under 1 s.

**F.** Fonts: `Font::builtin()` and `DynamicSdfFont` exist but the running game still uses `TestSdfFont`. Make them ready to take its place and write the patch for `aero-render`'s `flat.rs`: kerning, Arabic shaping and right-to-left lines, fallback fonts, sharp from 8 to 400 pixels.

Update `notes/assets.md`.
