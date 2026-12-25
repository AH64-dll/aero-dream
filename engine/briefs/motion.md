# Area: motion and sound

Crates: `aero-anim`, `aero-audio`, `aero-nav`.

**aero-anim**
- Skeletons (local, model and skinning matrices), clips with translation, rotation and scale tracks, compressed with an error bound in millimetres at the skin (measure and report ratio and error), sampled in structure-of-arrays batches of eight joints. Events on clips. Root motion extraction. Morph weights.
- Blending: crossfade, inertial blending, additive, masks per bone, 1D and 2D blend spaces, synced walk cycles.
- State graphs described by plain data: states, transitions with conditions on named parameters, layers, sub-graphs, any-state, interruption rules. Validated when built, with clear errors.
- Procedural: two-bone IK, FABRIK and CCD chains, foot placement from a ground callback, look-at with limits, hand targets, spring bones for hair and tails, active-ragdoll targets.
- Motion matching: a feature database, a fast search (wide, with bounds), inertial transitions, trajectory from a stick.
- 2D skeletons with mesh deformation, and sprite sheet animation.
- A timeline for cinematics and motion graphics: tracks of any property by name, keys with easing (all the usual curves, cubic Bézier, springs), nested timelines, markers, reverse, loop, speed, scrub. Exact at any frame rate.
- 1,000 characters of 60 bones, blended from 3 clips, in under 2 ms on 6 threads.

**aero-audio** (makes blocks of stereo or surround `f32` samples. No device code: the platform layer pulls blocks from it)
- The mixer runs on the audio thread: no locks, no allocation, no waiting, ever. Commands come through your own single-producer ring. Voices by generation id, limits and priorities, virtual voices for sounds too quiet to hear. No clicks on start, stop, seek or volume change.
- Resampling with a good windowed-sinc filter (wide), pitch, Doppler, looping with loop points, streams from a pull callback.
- Buses in a graph with volume, sends and effects: biquads and parametric EQ, compressor, limiter, delay, chorus, a high-quality feedback-delay-network reverb, convolution reverb by partitioned FFT (your own FFT), distortion. Ducking.
- 3D: distance curves, cones, spread, head-shadow stereo with time and level differences, optional measured-style HRTF built from a spherical head model, occlusion and obstruction filters, reverb zones that blend.
- Music: beats and bars, sample-exact transitions, layers that fade by a parameter, stingers.
- Synthesis: oscillators without aliasing, noise, envelopes, FM, filters, a small patch format, so games can have sound with no files. Presets for footsteps, impacts, whooshes, wind, rain, fire, engine, UI and magic.
- 256 voices with 3D and filters in under 10% of one core at 48 kHz. Tests by measurement: levels, frequency response, aliasing, silence stays silent, no NaN.

**aero-nav**
- Navigation meshes from triangle soup: voxelize, filter by height, slope and step, regions, contours, polygons, in tiles that are rebuilt alone and in parallel. Links for jumps, ladders and doors. Costs per area.
- Path queries: A* on polygons, string pulling, nearest point, raycast, random point, partial paths, sliced over several ticks. Flow fields for crowds. Local avoidance (ORCA) for 1,000 agents. 2D grids with jump point search, and hex grids.
- Decision tools as plain data: behaviour trees with memory, utility scoring, and a small goal planner. Senses: sight cones with a visibility callback, hearing, memory that fades.
- The same results whatever the thread count.
