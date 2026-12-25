# Skeletal animation recovery

25 December 2026, AMD Ryzen 5 8645HS, Linux, rustc release build. Run
`cargo run --offline --release -p aero-anim --example bench` from engine/.
The benchmark warms up five batches and averages 100 batches with the same job list.
Each batch samples three clips for 1,000 characters with 60 joints each.

| Work | Measurement |
|---|---:|
| Cached sampling and blending, one thread | 0.647 ms |
| Cached sampling and blending, six threads | 0.110 ms |
| Skin matrices for 1,000 characters, one thread, one pass | 1.610 ms |
| Motion search, 10,000 frames, 12 dimensions, same query repeated | 20.527 µs/query |

These are local CPU timings. They exclude rendering and simulation. The dense cache
uses 61 × 64 × 10 × 4 = 156,160 bytes per benchmark clip for joint channels alone.

| Clip | Raw track bytes | Packed track bytes | Ratio | Sampled peak error |
|---|---:|---:|---:|---:|
| Idle | 65,880 | 15,212 | 4.33× | 1.138 mm |
| Walk | 65,880 | 15,281 | 4.31× | 0.974 mm |
| Run | 65,880 | 15,286 | 4.31× | 0.878 mm |
| Half moving | 131,760 | 12,434 | 10.60× | 0.660 mm |

Ratios exclude lookup tables, the constant pose and runtime cache. Error compares raw and
packed joint positions and three 10 cm probes at each joint. Sampling at 60 Hz can miss
peaks between samples. This metric does not cover additional uniform cache interpolation.

## Regression evidence

The debug and release crate runs each passed 35 unit tests and one doctest. The initial
recovered suite had four failures. We corrected the order of projected blend weights and
added 20-bit quaternion components for deep chains. Two fixture expectations changed in
tests_hard.rs. The unreachable FABRIK chain has three 10 cm segments, so we check every joint
against its straightened position. Reversing from 0.1 to −0.3 crosses the previous cycle's
0.8 event only. A second case starting at 0.3 checks both events in traversal order.
The original source remains in the internal incomplete/aero-anim rescue directory.

Four added regressions cover scratch capacity, cache reuse, malformed inputs and long root
motion jumps. Rattle and integrated character movement, IK and ragdoll remain unverified.
