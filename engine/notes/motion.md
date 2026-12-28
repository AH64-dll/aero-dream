# Motion Area Notes (Round 3: Sound, Shapes, Terrain)

Date: 2026-12-25. Repo copy on internal drive; `aero-anim` and `aero-nav` left untouched per brief.
Rattle compiler missing in this environment: all checks ran via `rustc` / `cargo test --offline`.
Nothing below has been checked by Rattle yet; all crates keep `#[features] rattle = []`, avoid
`HashMap`, avoid `mul_add`, use `aero_math` trig/exp/ln, and avoid hot-loop heap allocation.

## `aero-audio`
Restored `ring`, `dsp`, `effects`, `reverb`, `music`, `bus_fx`, `mixer_voice`, `tests_edge`,
`tests_hard`, and `examples/bench.rs`. Upgraded `dot16` to zero-copy `dot16_slice` in the stereo
interior loop (eliminated two 64-byte stack copies per sample per voice).
- **Tests:** 55 unit + 1 doc-test passed (DFT comparison, all 8 biquad modes, sinc passband/alias,
  default master limiter ceiling, live FX swap click-free + GC, sidechain ducking, meters,
  multichannel sinc, live HRTF toggle, `MusicDirector` + stinger, `SynthStream`, 100k multi-thread
  SPSC ring, `ConvReverb` vs direct FIR, FDN decay, delay/chorus/distortion, Doppler, ADSR, SVF,
  2000-block stress, extreme/NaN/zero inputs).
- **Benchmarks (release, 48 kHz, 256-frame blocks, 1.00 s rendered):**
  - 256 active 3D voices + occlusion/cone LPF + default master limiter + meters:
    **69.49 ms / 1000 ms (6.95% of 1 core)** (target <10%).
  - FDN reverb (8-line Hadamard): **2.30 ms / 1000 ms (0.23% of 1 core)**.
  - Partitioned FFT `ConvReverb` (4096-tap IR): **11.16 ms / 1000 ms (1.12% of 1 core)**.
- **Weak spots:** `ConvReverb` and `Mixer::render` run single-threaded; stereo `ConvReverb` uses
  two mono instances rather than shared input FFT; multichannel sources bypass per-voice LPF/pan.

## `aero-sound`
New `aero_game::System` bridging `aero_script::components::{Sound, Place, Camera}` (plus optional
`SoundMeta` defined with `aero_script::component!`) to `aero_audio::Mixer`.
- 6-bus default graph: `master` (default limiter), `music`, `sfx`, `ambience`, `speech`, `ui`.
  Sidechain compressors on `music`/`sfx`/`ambience` duck automatically when `speech` plays.
- Built-in synth resolver (`step`, `impact`, `whoosh`, `wind`, `rain`, `fire`, `engine`, `magic`,
  `magic_shimmer`, `ui_click`, `ui_confirm`, `ui_error`) + `SoundSource` trait for external files.
- Rising `play` edge retriggers; `WallRay` callback applies occlusion muffling; `set_music_param`
  drives `MusicDirector` intensity; `save`/`load` restores active cursors and music timeline.
- `SoundSystem::headless()` sends no audio and never mutates `World` bytes (bit-identical).
- `audio_fill_callback(mixer)` matches `aero_window::audio::AudioOut::open(fill)`.
- `heard_events()` / `heard_labels()` report audible `(entity, name, direction, loudness, occluded)`.
- **Tests:** 7 unit tests passed.
- **Weak spots:** `step` builds a small `Vec<Entity>` snapshot each tick instead of reusing a
  scratch field; Doppler source velocity is not yet read from `Body`/`Walker`; `save`/`load` tracks
  cursor deterministically by `dt * pitch` rather than pulling exact sample offset back from audio
  thread; only 7 tests (could expand hostile save/camera/multi-entity edge cases).

## `aero-shape`
Finished `primitives`, `primitives_ext`, `subdiv`, `boolean`, `boolean_heal`, `dsl`, `mesh`
crease-angle normals, `tests.rs`, and `examples/bench.rs`.
- Closed primitives: beveled box (exact Minkowski volume), icosphere, capsule, cylinder, cone,
  torus (Euler 0), stairs, arch, rounded panel, extrude with holes, lathe, spline tube/sweep.
- `boolean_op` uses an iterative-safe `f64` CSG BSP tree with AABB untouched-face fast path
  (avoids self-splitting curved bevel corners far from the cutter), zero-area sliver removal,
  ordered T-junction centroid-fan healing, and `f32`-grid re-weld matching `is_closed_manifold`.
- Text CSG DSL (`box 2 1 3 bevel 0.1 | minus cylinder 0.4 2 at 0 0 1`, transforms `at`/`rot`/`scale`).
- **Tests:** 40 unit + 1 doc-test passed (Euler, closed manifold, exact volumes, crease normals,
  metre UVs, orthogonal tangents, Loop subdiv, randomized box & box/prism inclusion-exclusion,
  prompt DSL expression, hostile syntax errors).
- **Benchmarks (release):**
  - `beveled_box(segs=4)`: **0.58 ms** (972 tris)
  - `icosphere(subdiv=3)`: **0.11 ms** (1,280 tris)
  - `loop_subdivide(box, 2)`: **0.05 ms** (192 tris)
  - `boolean box - cylinder(16)`: **0.60 ms** (326 tris, closed=true, vol=7.0203)
- **Weak spots:** Booleans on very high-poly curved meshes (>2k tris) are slow and can hit
  quantization edges around `1e-4`; `boolean_heal` T-junction scan is O(V×E) over overlapping rings;
  `triangulate_with_holes` assumes simple non-self-intersecting contours.

## `aero-terrain`
New crate exporting `aero_render::Shape` meshes and physics `HeightFieldExport` grids.
- Fast 2D gradient noise (4 corners, mix hash) parallelized via `aero_jobs::Pool` with bit-identical
  results across 1, 2, and 6 threads and shared tile borders.
- Double-buffered thermal erosion (mass-conserving, thread-invariant) and chunked hydraulic droplet
  erosion (fixed-order delta reduction, thread-invariant, populates wetness).
- Editing brushes (`Raise`, `Flatten`, `Smooth`, `Paint`), 8-material rule-based splat weights
  (normalized sum = 1.0), spline river/road carving (`aero_shape::Spline`).
- LOD tile meshing with boundary edge snapping to coarser neighbor LODs (crack-free) + optional skirts.
- Stratified blue-noise prop scatter using O(1) 3×3 spatial hash grid (deterministic, order-independent).
- **Tests:** 10 unit + 1 doc-test passed.
- **Benchmarks (release, 12 threads, 257×257 tile):**
  - `generate 257x257` (4 octaves, best of 10): **1.641 ms** (target <2 ms)
  - `generate 257x257` (6 octaves, best of 10): **2.411 ms**
  - `thermal_erosion(5 iters)`: **6.28 ms**
  - `hydraulic_erosion(2048 drops)`: **3.79 ms**
  - `compute_splat_weights(4 layers)`: **2.58 ms**
  - `build_lod_shape(LOD0+skirt)`: **2.51 ms** (133,120 tris)
  - `scatter_tile(257x257)`: **0.76 ms** (2,943 props)
- **Weak spots:** No optional SDF/cave overhang meshing yet; `hydraulic_erosion` runs chunks
  independently from the initial snapshot (parallel determinism) rather than serial erosion coupling;
  `scatter_tile` checks only within tile bounds (no cross-tile clearance check at exact seam);
  `build_lod_shape` only snaps boundaries cleanly for coarser neighbor edges, not arbitrary jumps.

## 2026-12-28: blends, states and guessed steps

- `blend` (`aero-app/src/anim_blend.rs`) uses `BlendSpace1D` and `BlendSpace2D`. All it remembers is in the component, so it is saved.
- `states` (`aero-app/src/states.rs`) only writes `animator`. A state without `clip=` leaves the body to `blend` or `locomotion`.
- A guest's figure that a script steers is shown ahead, too: `aero-app/src/habits.rs` learns how the script turns the stick into
  `walker.wish`, whether that turns with the look, and which key jumps. Figures in flat worlds aren't shown ahead.
