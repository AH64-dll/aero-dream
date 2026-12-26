# Physics, sixth round

Read `briefs/COMMON5.md`, `notes/physics.md`. You own what you owned in round five; all of it is merged.

1. **Trees and boulders are solid.** `notes/patch-land.diff` removes and adds all of them in every tick: don't take it. `TerrainSystem::tree_colliders` tells where they are. Keep them by square and stamp as the ground does, only near what moves, and let a strong blast or a car fell a tree (its body then falls and breaks, and `Library` hides the standing one: agree on the call with `notes/land.md`).
2. **Impacts for others.** A list of this tick's hits that anybody can read: place, normal, impulse, both materials, sorted by strength and limited (64). Footsteps too. The sound system plays them by material (`aero-sound`: glass, wood, stone, metal, flesh; pitch and loudness by mass and speed), the effects make dust and sparks from them. Without a line of script a falling crate should be heard and seen.
3. **Vehicles.** `car` exists: find out how good it is by driving. Then rays or cylinders for wheels, springs with dampers, grip with slip from a real curve, engine with gears, brakes, steering that depends on speed, on ground, stairs and rubble; also a motorbike that balances, a boat, a hovercraft and a simple plane, all from one component with few fields. Playable through `play forward 3s, look left 30`.
4. **Collapse.** `collapse 40 6`: worst tick 20 ms (aim 12), mean of the dense pile 14 ms (aim 8). Look at where the time goes with counters first. Then: contacts that stay between ticks, islands solved in parallel by colours, small pieces far from anybody's eye simplified to spheres or put to rest sooner.
5. **Structures that know their load.** Walls and houses made of `breakable` parts break where the load is too large, and not only where something hits: take away the pillars and the floor above comes down, slowly at first, with cracks that show before. A stress number per joint, updated only where something changed. Test: a house of 3 floors, a bridge, a tower that falls to the side on which its foot was blown away.
6. **Rest.** Ragdolls after a fall are still awake after 4 s. A car, a pile of planks and a rope have to sleep within 2 s as well.

Same results with 1, 2 and 6 threads, and after save and load in the middle, with both compilers.
