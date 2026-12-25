---
name: aero-animation
description: Change or verify Aero skeletal animation, pose caching, IK and compressed clip benchmarks. Use when working across aero-anim and the GLB playback path.
---
# Aero animation

Run commands from engine/ with the checkout environment loaded. Select the package explicitly
because several crates name their example bench.

```sh
cargo test --offline -p aero-anim
cargo test --release --offline -p aero-anim
cargo run --release --offline -p aero-anim --example bench
```

- Compare a raw clip, packed sample and UniformSoa at endpoints, off-grid times and reverse
  wraps. Poison a reused destination pose first. UniformSoa caches only joint transforms.
  Restore constant and untracked morphs before writing animated channels.
- Allocate three scratch poses and one destination per BlendJob3. Check the returned Result.
  Validate indices and buffer sizes before workers take raw pointers. Compare one and six workers.
- In IK tests derive maximum reach from the actual model-space segment lengths. Verify the
  pose after recomputing model transforms. For skinning under nonuniform scale compare full
  matrix products because decomposed transforms can lose shear.
- Report packed payload bytes separately from dense cache memory. Check skin error on a
  deep chain with correlated rotations. A small angular error can accumulate at the tip.
  Record the machine, worker count and scope of each timing in engine/notes/animation.md.
- Check the live Animator separately with scripts/check-animation.sh fast and integrated
  after building the app and live client. Simulation owns clip time. Verify headless replay
  and two independent entities sharing one model before claiming renderer integration.
- For transition regressions pause clip speed, switch between distinct cursors, then step
  the simulation. Compare PNG bytes at identical scene times. Across different ticks
  compare joint positions or silhouettes because time-dependent shading can change pixels.
  Exercise a draw after the edit and before the next tick to catch single-frame flashes.
- During an interruption, animator.clip is the request and animator.active is the sampled
  destination. Keep sampling active at its own duration until a third request takes over.
  For a reversal swap both times and complement the weight. Compare the pre-tick frames,
  then verify the direction of the first tick and replay through the queued switch.
