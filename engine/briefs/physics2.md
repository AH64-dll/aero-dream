# Physics, second round: `aero-physics`, `aero-physics2d`, new crate `aero-mech`

**A. Speed.** Goal: 5,000 boxes in one touching, awake pile in under 6 ms per tick on 6 threads (now 10 to 14 ms), and 5,000 falling in under 5 ms.
- Measure each phase first and print the table in the bench: broad phase, pair cache, narrow phase, colouring, solver, tree update, sleeping.
- Make the serial phases parallel, with results merged in a fixed order. Any thread count gives the same bits.
- Keep the graph colouring from tick to tick instead of redoing it. Don't collide pairs again that haven't moved relative to each other.
- 10,000 batched rays in under 1.5 ms on 6 threads.

**B. Rest.** A pile must fall asleep although one box at the top still trembles: find out why it trembles and fix that first. Then allow parts of an island to sleep where that is sound. Humanoid ragdolls dropped from 2 m must lie still and sleep within 4 s, with no joint jitter.

**C. Tests.** At least 60 in 3D and 35 in 2D. Every shape against every shape: contact normals, depths and symmetry against a slow reference such as dense sampling or a plain GJK. Rays against sampled shapes. Mass ratio 1:100 stacks. Restitution heights. Conveyor belts. Doors with motors. Each joint limit. Remove and add bodies at random for 10,000 ticks. Snapshot in the middle, restore, and get the same bits after 1,000 more ticks. NaN and infinite input from a script must be refused, never spread.

**D. `aero-mech`: physics for the world's components.** A script writes `Body`, `Walker` and `Place` (`crates/aero-script/src/components.rs`), and this crate makes them happen.
- `Mechanics::new()`, `step(&mut World, &Pool, dt)`, `ray(&World, &RayAsk) -> Option<RayHit>` (`aero_script::abi`), `save() -> Vec<u8>`, `load(&[u8])`.
- Find new, changed and removed components cheaply. A script that sets `velocity` or `position` must be obeyed. Writing back must not look like a script's change. Work with rows and words of `aero_world::Table`, not with values by name, and look field offsets up once from the schema.
- `Place` can have a parent. A body with a parent leaves it when it is dynamic. Scale applies to shapes.
- `Body.shape` 0, 5 and 6 need a mesh: take a trait object that gives bounds and triangles for a model's name, and use a unit box when it has none.
- `Walker` uses the character controller. Moving platforms carry it.
- Events: `hit` (source, target, strength, point), `enter` and `leave` for sensors.
- Gravity comes from `Sky.gravity`, or 9.81.
- After `save`, `load` and 500 ticks, `World::hash()` equals that of a run without them.
- 10,000 bodies at rest cost under 0.2 ms per tick, including the comparison with the world.

**E.** Split the files that are over 500 lines. Update `notes/physics.md`.
