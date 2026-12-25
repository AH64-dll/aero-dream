# Physics, third round, and minds: `aero-physics`, `aero-physics2d`, `aero-mech`, `aero-nav`, new `aero-mech2d`, new `aero-minds`

**A. What round two left open.**
- Ragdolls dropped from 2 m must lie still and sleep within 4 s. They tremble at 0.2 to 0.3 rad/s. Find out why (joint against contact, warm starting, limits, inertia ratios) and fix the cause. Raising the sleep threshold isn't a fix.
- 2D: sleeping of parts of a pile, and pinning, as in 3D. 5,000 boxes in a pile under 3 ms on 6 threads.
- 3D rays: 10,000 in under 1.5 ms on 6 threads.
- A dense, interlocked pile of 5,000 boxes in the benchmark, not only columns. Under 6 ms.
- `aero-mech` with 10,000 bodies at rest and 100 edited places a tick: under 0.2 ms.

**B. `aero-mech`: more of the engine for games.** Components of its own (`component!`) and tests in a small world for each: joints between two entities (fixed, hinge with motor and limits, slider, ball, rope, spring), doors and lifts made from them, vehicles, water that things float in, ragdolls that start from an animated pose and speed, and cloth and ropes with their points readable for drawing. Hit shapes for fights: a sweep of a shape along a movement that reports each thing once, with place and direction, as a script call through events. Breakable things.

**C. `aero-mech2d`.** The same `Body` and `Walker` for flat worlds: used when an entity called `sky` or the world says that it is flat (choose a clean way and write it down). One-way platforms, tile maps as chains, ladders, jump buffering and coyote time.

**D. `aero-minds`: navigation and decisions for the world.** On `aero-nav`, which exists and works. A component for who walks where: `Goal { target, position, speed, .. }` that steers a `Walker` along a path around others, with doors and jump links. The walkable map builds itself from bodies that never move, in the background, tile by tile, and only where something changed. Senses: `Eyes` and `Ears` components that find entities by sight cone, by rays and by sounds, and remember for a while. Events `sees`, `loses`, `hears`, `arrived`, `stuck`. Behaviour trees as short text on a component that a script or an agent can write and change while the game runs. 1,000 walkers under 2 ms on 6 threads.

**E. Tests.** 25 or more for each new crate. Every system: save, load and 500 ticks give the same `World::hash()`. Any number of threads gives the same bits.

Notes: `notes/physics.md`, `notes/minds.md`.
