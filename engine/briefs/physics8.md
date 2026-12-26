# Physics, eighth round: towers that fall, and piles that rest

Read `briefs/COMMON6.md`, `notes/physics.md`. You own what you owned in round seven; all of it is merged, and `target/release/aero-run` has it.

The lead tried a brick wall hit by a steel ball and a bomb behind a concrete wall: superb, the bricks sag and tear around the hole. Next:

1. **Towers don't fall.** In your pictures (from the old program) a tower with three floors loses a whole wall at the bottom and stands as if nothing had happened; a door wall keeps a lintel that hangs in the air on one side. Take new pictures with the new program first. Then: what stands on the missing part must bend, crack and come down; a tower tips to the side where its foot was taken away, breaks while it falls, and its floors break when they land. A lintel without support on one side breaks at its root. Check with statics: a cantilever of concrete with these sizes breaks at such a length, and your numbers should be within a factor of 2.
2. **The dense pile** is at 9 to 11 ms (aim: below 8, worst below 12). You left the best part: neighbours that lie still for 20 ticks become one body until something hits hard enough. Do that, with `stats` that say how many are joined. 5,000 boxes must sleep at least as early as before round seven (4,960 of them at 4 s, now 3,607: that is a step back).
3. **A hundred things at once**: 30 explosions within a second among 2,000 loose crates, 40 barrels, 20 limp people, 10 cars. Worst tick below 16 ms, mean below 8.
4. **Water, smoke and rubble together.** Rubble that falls into water splashes, sinks or floats by its density, and dams the water. A car that drives into water floats for a moment. Check, repair.
5. **Cloth, ropes, soft things**: a flag in the wind, a hanging bridge with people on it, a curtain that one walks through, a tyre on a rope. Try each in the real game, look at it, repair what is ugly.
6. **Fuzzing** with 10 seeds above 1000 on `street`, `shapes`, `tank`, `figures`, with both programs. The crash in `kept.rs:510` (`shapes`, seed 5) is the lead's.

Same results with 1, 2 and 6 threads, after save and load in the middle, with both compilers.
