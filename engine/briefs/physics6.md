# Physics, sixth round

Read `briefs/COMMON5.md`, `notes/physics.md`. You own what you owned in round five; all of it is merged.

**Somebody before you began this round and was stopped.** Look first at what is there (`git log --oneline -15`, your notes, the files you own) before you believe that a point is open.

1. Trees that are solid and can be felled: done.
2. **Impacts for others.** A list of this tick's hits that anybody can read: place, normal, impulse, both materials, sorted by strength and limited (64). Footsteps too. The sound system plays them by material (`aero-sound`: glass, wood, stone, metal, flesh; pitch and loudness by mass and speed), the effects make dust and sparks from them. `Mechanics::impacts()` exists already: say what is missing for sound and effects, and give the wiring in `aero-app` as an exact patch. Without a line of script a falling crate should be heard and seen.
3. Vehicles (car, motorbike, boat, hovercraft, plane): done. Drive each for a minute over rubble and stairs, and repair what feels wrong.
4. **Collapse.** `collapse 40 6`: worst tick 20 ms (aim 12), mean of the dense pile 14 ms (aim 8). Look at where the time goes with counters first. Then: contacts that stay between ticks, islands solved in parallel by colours, small pieces far from anybody's eye simplified to spheres or put to rest sooner.
5. **Structures that know their load.** Walls and houses made of `breakable` parts break where the load is too large, and not only where something hits: take away the pillars and the floor above comes down, slowly at first, with cracks that show before. A stress number per joint, updated only where something changed. Test: a house of 3 floors, a bridge, a tower that falls to the side on which its foot was blown away.
6. **Rest.** Ragdolls after a fall are still awake after 4 s. A car, a pile of planks and a rope have to sleep within 2 s as well.

Same results with 1, 2 and 6 threads, and after save and load in the middle, with both compilers.
