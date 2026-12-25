# Sound, shapes, terrain: `aero-audio`, `aero-shape`, new `aero-sound`, new `aero-terrain`

You wrote the first versions. The drive took some files with it. What was rescued is in `/home/amrhares/engine-work/incomplete/aero-audio` and `.../aero-shape` (read only). Copy it into `crates/`, write the missing modules again, as they were as far as you remember, and make it better where you can.

**A. `aero-audio`.** Missing: `bus_fx`, `dsp`, `effects`, `mixer_voice`, `music`, `reverb`, `ring`, `tests_edge`, `tests_hard`, `examples/bench.rs`. The first brief (`motion.md`) still says what it must do. At least 50 tests by measurement, and the benchmark: 256 voices with 3D and filters in under 10% of one core.

**B. `aero-sound`: sound for the world.** A `System` that reads `Sound` and `Place` components and the camera, and sends commands to the mixer. Built-in names (step, impact, wind, rain, fire, engine, magic) come from the synthesizer. Files come through a trait object `SoundSource`. `play` going up plays again. Walls muffle, through a ray callback. Music that follows a parameter. Speech ducks the rest. Sounds of a loaded save go on where they were. In a simulated copy of the world, or without a device, nothing sounds, and the world's bits stay the same. `crates/aero-window/src/audio.rs` has the device: give a function that fills its buffer. Also a list of what a player at the camera could hear in this tick (name, direction, loudness), for agents that play: `heard: footsteps behind`.

**C. `aero-shape`.** Finish: beveled boxes, spheres, capsules, cylinders, cones, tori, tubes, stairs, arches, extrusion of outlines with holes, lathe, sweep along splines, subdivision, booleans that give closed results, smooth normals with a crease angle, uvs, and a small text form that a level or agent can write: `box 2 1 3 bevel 0.1 | minus cylinder 0.4 2 at 0 0 1`. At least 40 tests; booleans on random shapes must be closed with the right volume.

**D. `aero-terrain`.** Height fields from noise, erosion (water and heat), and edits (raise, flatten, smooth, paint). Tiles with levels of detail that meet without cracks, as triangles for `aero_render::Shape` and heights for physics. Weights for up to 8 ground materials by slope, height and paint. Scatter of plants and rocks by rules, evenly spread, the same for the same seed. Rivers and roads along splines. A tile of 257×257 points in under 2 ms.

Notes: `notes/motion.md`.
