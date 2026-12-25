# Area: assets

Crates: `aero-codec`, `aero-model`, `aero-font`.

**aero-codec** (bytes in, plain data out, nothing panics on hostile input, every decoder takes an output size limit)
- DEFLATE, zlib and gzip: decompress and compress (dynamic Huffman, lazy matching). Aim for 300 MB/s or more decompressing.
- An own fast LZ format for cooked assets and saves: over 1 GB/s decompressing. CRC-32, Adler-32, SHA-256, and a fast 64-bit content hash.
- PNG read (every colour type, bit depth, interlacing, palette, transparency) and write. JPEG read, baseline and progressive, all common subsampling. Radiance HDR read. TGA read.
- WAV read and write (8, 16, 24, 32-bit and float). Ogg Vorbis read, both whole and streaming.
- JSON: a compact parser with exact line and column errors, a depth limit, and a writer.
- BC1, BC3, BC4, BC5 and BC7 texture encoders (BC7: at least modes 1, 5 and 6, good quality), with decoders for tests. Mip chains, with correct sRGB and normal map handling. Parallel over blocks through `aero_jobs::Pool`.

**aero-model**
- glTF 2.0, `.gltf` and `.glb`: scenes, nodes, meshes, all accessor types including sparse, materials with the common extensions (transmission, clearcoat, emissive strength, texture transform, unlit), skins, morph targets, animations, cameras, lights. Embedded and external buffers through a loader callback. Paths can't leave the asset's folder. OBJ with MTL too.
- Mesh processing: weld, normals, MikkTSpace-compatible tangents, vertex cache and fetch ordering, quantized vertices.
- Simplification by quadric error that keeps borders, UV seams and skin weights sensible.
- Clusters ("meshlets") of up to 64 vertices and 124 triangles with bounding sphere, box and normal cone, then a hierarchy of cluster groups with rising error (as in Nanite: group, lock group borders, simplify, split), so a renderer can pick a cut by screen error with no cracks. Test that every cut is watertight.
- `cook`: a binary format of its own for models and textures, versioned, checked by hash, loaded without per-element parsing. The same input always gives the same bytes.

**aero-font**
- TrueType and OpenType: `cmap` 4, 6 and 12, `glyf` with composites, CFF and CFF2 outlines, `hmtx`, `kern`, variable fonts (`fvar`, `gvar`, `avar`).
- `GSUB` and `GPOS` well enough for Latin ligatures and kerning, and for right and complete Arabic: joining forms, required ligatures, mark placement. The Unicode bidirectional algorithm and line breaking, from tables you generate compactly.
- Multi-channel signed distance fields with sharp corners, and a plain coverage rasterizer.
- Test against fonts in `/usr/share/fonts`. If Python with fontTools or HarfBuzz tools is on the machine, compare with them.
