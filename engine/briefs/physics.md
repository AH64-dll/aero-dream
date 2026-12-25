# Area: physics

Crates: `aero-physics` (3D) and `aero-physics2d`.

Aim: the speed class of Box3D and Jolt, with bit-identical results for the same inputs, whatever the thread count and whichever compiler. Read about soft-step (TGS soft) solvers, graph colouring and wide contact solving in Erin Catto's articles, and about speculative contacts, GJK/EPA, SAT and dynamic trees.

**World.** `World::new(settings)`, `step(&Pool, dt)`, bodies by generation-checked ids. Static, kinematic and dynamic bodies. Structure-of-arrays state. Layers and masks, sensors, and events for begin, end and hit (with point, normal and speed), in a fixed order. `snapshot` and `restore` as bytes, exact, that never panic on bad bytes. `hash()` of all state, for replays. No allocation in a settled step.

**Shapes.** Sphere, capsule, box, cylinder, convex hull (with your own quickhull), triangle mesh with a BVH and no catching on inner edges, height field, compound. Mass and inertia from density. Friction, bounce, rolling resistance, surface speed for conveyor belts.

**Collision.** A dynamic AABB tree with fat boxes, refitted and rebuilt in parts, in parallel. Pair cache. Stable manifolds of up to four points with warm starting. Continuous collision for fast bodies against everything static and against marked bodies: a 200 m/s bullet can't pass a 1 cm wall.

**Solver.** Sub-stepped soft contacts, relax pass, restitution, graph-coloured constraints in wide groups of eight with `F32x8`, over all cores. Islands with sleeping and waking. Joints: fixed, ball with cone and twist limits, hinge and slider with limits, motors and springs, distance and rope, wheel, gear, mouse. Breaking force for each.

**Queries.** Ray, shape cast, overlap, closest point, with filters. Batched and safe to run from many threads between steps.

**On top.** A character controller: slides, steps up stairs, slopes, ground snap, moving platforms, pushes, crouching, swimming hook, never stuck. Vehicles with suspension, tyres, engine and gears. Ragdoll builder from a list of bones. Ropes and cloth (position-based, with collision, wind, tearing, pinning). Buoyancy and drag in a water volume with a height function. Explosions. Fracture of convex pieces into precomputed or Voronoi chunks. Soft bodies if everything else is finished.

**2D.** Own compact solver of the same kind, not 3D with locked axes: circles, capsules, polygons, chains without ghost bumps, one-way platforms, all queries, joints, a platformer character controller with slopes, coyote time hooks and moving platforms.

**Prove it.** Tests of physical truth: a box slides at the right angle, energy never grows, momentum is kept, a pyramid of 20 rows and a stack of 15 boxes stand for 60 s, a card house, 1,000 random scenes with no NaN and no sinking, joints under load. The same hash after 1,000 steps with 1, 2 and 6 threads, and a fixed hash that both compilers must give. Benchmarks: 5,000 falling boxes (goal: under 6 ms a tick at 60 Hz on 6 threads once piled), 10,000 raycasts, 1,000 ragdolls asleep.
