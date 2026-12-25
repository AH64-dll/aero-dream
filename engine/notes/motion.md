# Motion and Sound (`aero-anim`, `aero-audio`, `aero-nav`)

Date: 2026-12-25
Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (6 cores / 12 threads), 22 GiB RAM, x86-64-v3 (AVX2+FMA)

## Design Choices

### `aero-anim`
- **Layout & SIMD:** Local poses live in separate `Vec<f32>` arrays (`px/py/pz`, `rx/ry/rz/rw`, `sx/sy/sz`) padded to multiples of 8 joints (`pad8`) so `crossfade`, `blend_masked`, `blend_three`, `blend_additive`, `UniformSoa`, and `InertialBlender` process 8 joints per loop via `aero_math::F32x8`.
- **Compression (`compress.rs` + `compress_soa.rs`):** Adaptive Ramer-Douglas-Peucker keyframe reduction with constant-channel collapsing, `u16` per-track quantized translations/scales/morphs, and smallest-three 47-bit quaternions using even bucket range `0..=32766` so exact `0.0` lands on `16383` with zero bias. Quaternion error uses chord length (`2 * asin(||a - b|| / 2)`) because `2 * acos(|a.b|)` collapses to `0` in `f32` below `~1e-3 rad`. Compression measures actual worst probe-point skin displacement (mm, 0.1 m probes around every joint) and tightens tolerances until within `max_error_mm`. `build_fast_soa(hz)` materializes a uniform-rate 8-joint SoA cache for hot playback.
- **Inertialization (`inertial.rs`):** Critically damped spring dead-blending in SoA arrays using one scalar `exp(-y * dt)` per update for unconditional stability at any `dt` and zero overshoot across chained transitions.
- **State graphs (`graph.rs`):** Plain-data descriptors validated on compile (parameter types, duplicate names, clip/state refs, mask roots, sub-graph depth limit 8). `GraphInstance::update` reuses pre-allocated `Pose` scratch slots (zero allocation per tick, including inertial transitions).
- **Motion matching (`motion_match.rs`):** Feature vectors packed in 8-frame SoA blocks with per-block min/max box bounds for fast `F32x8` lower-bound pruning, verified against a brute-force reference loop.
- **Timelines (`timeline.rs`):** Stateless evaluation at any timestamp (exact scrub, reverse, loop/ping-pong, speed, nested sub-timelines), cubic Bézier solved via safeguarded Newton-bisection, analytical damped spring easing.

### `aero-audio`
- **Real-time safety (`ring.rs`, `mixer.rs`, `music.rs`):** Audio-thread `Mixer::render` never locks, allocates, or waits. Commands enter via a bounded power-of-two `SpscProducer<Command>` / `SpscConsumer<Command>`. Replaced `Arc<SoundBuffer>`, finished `Box<dyn AudioStream>`, and finished stinger buffers are shipped back on retired queues so `free()` happens on the control thread via `collect_garbage()`.
- **Resampling & DSP (`dsp.rs`):** 16-tap Kaiser-windowed (`beta = 7.0`) polyphase sinc table with 4 anti-aliasing cutoff bands (`0.92, 0.50, 0.25, 0.125`) and balanced tree-sum `dot16` over two `F32x8` loads. Steady-state stereo interior frames run a fixed-point `Q32.32` cursor loop with hoisted RBJ biquad state (reconfigured only when cutoff changes by `> 2 Hz`), precomputed Woodworth ITD integer/fractional delay taps, and per-ear 1-pole head shadow.
- **3D & effects (`spatial.rs`, `effects.rs`, `reverb.rs`):** Linear/inverse/inverse-clamped/exponential/custom distance curves, source cones with outer LPF, angular spread, stereo/quad/5.1/7.1 panning, clamped Doppler, occlusion & obstruction filters, reverb zone crossfading, analytic spherical-head HRTF IR generation. Effects include 4-band parametric EQ, soft-knee sidechain compressor/ducker, lookahead limiter, damped stereo delay, quadrature chorus, 4-mode distortion, 8-line Hadamard FDN reverb, and uniformly partitioned overlap-save FFT convolution reverb (own radix-2 Cooley-Tukey FFT).
- **Synthesis (`synth.rs`):** PolyBLEP saw/square/pulse/triangle oscillators, white/pink (Paul Kellet)/brown noise, click-free ADSR, Cytomic SVF, 2-op FM, plain-data `SynthPatch`, and 12 built-in presets (`Footstep`, `Impact`, `Whoosh`, `Wind`, `Rain`, `Fire`, `Engine`, `UiClick`, `UiConfirm`, `UiError`, `MagicCast`, `MagicShimmer`).

### `aero-nav`
- **Determinism across thread counts:** Tiles are built independently from padded triangle-soup bounds, sorted deterministically by `(tx, tz)`, and linked in sorted index order. `OrcaSim` sorts neighbor candidates by `(dist_sq, id)` and writes each agent's velocity strictly to its own slot. All lookups/blackboards avoid `HashMap` (uses sorted `Vec` or `BTreeMap`).
- **Voxelization & polygon extraction (`voxel.rs`, `build.rs`):** Heightfield rasterization with slope, ceiling-clearance, and agent-radius erosion filtering. Polygons are extracted as maximal axis-aligned convex quads (strictly convex, deterministic portal alignment across tile borders) rather than watershed/Douglas-Peucker contours.
- **JPS (`grid.rs`):** Uses strict no-corner-cutting forced-neighbor rules (90° turn detection when a trailing diagonal cell is blocked), verified against reference 8-direction A* on 50 random 20x20 obstacle grids.

## Benchmarks (Release, `--target-cpu=x86-64-v3`)

| Workload | Result | Target |
|---|---|---|
| `aero-anim`: 60-bone clip compression (61 frames, 2.0 mm bound) | 3.81x–3.83x ratio, 1.374–1.582 mm max skin error | report ratio & mm error |
| `aero-anim`: 1,000 chars × 60 bones × 3 clips (1 thread) | 1.416 ms | — |
| `aero-anim`: 1,000 chars × 60 bones × 3 clips (6 threads) | **0.218 ms** | < 2.0 ms |
| `aero-anim`: skinning matrices, 1,000 chars (1 thread) | 1.325 ms | — |
| `aero-anim`: motion matching 10k frames × 12 dims | 21.993 µs/query | — |
| `aero-audio`: 256 3D voices + occlusion/cone LPFs @ 48 kHz | **78.31 ms / 1.00 s (7.85% of 1 core)** | < 10% of 1 core |
| `aero-audio`: FDN reverb, 1 s stereo @ 48 kHz | 0.83 ms (0.08% of 1 core) | — |
| `aero-audio`: partitioned FFT conv reverb (4096-tap IR), 1 s mono | 5.28 ms (0.53% of 1 core) | — |
| `aero-nav`: 64×64 m navmesh build (1 thread / 6 threads) | 0.843 ms / **0.359 ms** (25 tiles, 82 polys) | — |
| `aero-nav`: polygon A* + funnel path query | 0.869 µs/query | — |
| `aero-nav`: ORCA 1,000 agents (1 thread / 6 threads) | 0.331 ms / **0.091 ms/tick** | 1,000 agents |
| `aero-nav`: 128×128 grid JPS vs A* (same cost `149.42`) | 0.139 ms vs 0.538 ms (3.9x faster) | — |

Audio mixer optimization history: 24.96% (initial) -> 15.13% (cached biquad cutoff + branchless stereo interior loop) -> 10.69% (Q32.32 fixed-point cursor + hoisted biquad state + precomputed ITD taps) -> **7.85%** (balanced tree-sum `dot16`).

## Known Limitations / Gaps
- **`aero-audio` bus effects & `SphericalHrtf`:** Implemented as tested standalone DSP processors rather than auto-inserted effect slots inside `Mixer::render_block`. Callers pull or route bus outputs through them, or a future `BusEffect` slot can embed them directly. Also `Mixer::render_block` downmixes multichannel (`>1 ch`) source buffers by taking channel 0 instead of multi-channel sinc resampling.
- **`aero-nav` heightfield & polygons:** `extract_open_cells` retains the single highest valid walkable span per column (single-level + ramps/stairs; overlapping multi-story bridges over walkable tunnels in the exact same `(x, z)` column keep only the upper layer). Polygon generation uses greedy maximal convex quads rather than watershed region contours. `voxel.rs` ledge filtering relies on radius erosion rather than per-edge cliff flags.
- **`aero-nav` links & tile updates:** `set_tile` currently relinks portals across all loaded tiles and rebinds off-mesh links linearly. Large open worlds should switch to local neighborhood relinking.
- **`aero-anim` `SpringBoneChain`:** Supports sphere colliders; capsule colliders are not implemented yet. `BlendSpace2D` does not yet handle strictly collinear input sets with zero-area Bowyer-Watson triangles (falls back to closest segment, which is safe and continuous).

## Rattle Notes
- Closure capturing raw pointer field directly (`out_ptr.0`) fails borrow/Sync checks in Rust 2021; wrap in `struct Ptr<T>(*mut T)` with `fn get(&self) -> *mut T { self.0 }` (same pattern as `aero-jobs`).
- Explicit `Vec<T>` annotations (`let mut bind_model: Vec<Affine> = Vec::with_capacity(n);`) keep both compilers happy when indexing before pushing.
- All three crates avoid `HashMap`, `mul_add`, and `f32` transcendentals (every `sin/cos/tan/atan2/asin/acos/exp/ln/log2/powf` comes from `aero_math`).
