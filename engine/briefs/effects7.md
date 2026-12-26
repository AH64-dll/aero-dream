# Effects, seventh round: an explosion that convinces

Read `briefs/COMMON6.md`, `notes/effects.md`. You own `aero-fx` and `aero-render/src/effects.rs`; all of round six is merged. The program builds in the lead's copy; if the shared tree doesn't build because of another helper, wait for them or take shots through `aero-render` as before.

The lead looked at your pictures at full size. Good: the fireball of `r6_boom30_t24`, the smoke columns, soft ground. Not good yet, worst first:

1. **Discs.** The trails behind flying debris and the small puffs around the column (`r6_boom1_t30`, `r6_boom1_t65`) are round grey stickers with hard edges, sometimes pinkish. In `fixtures/scenes/street` with several blasts they are the first thing one sees. A trail has to be a ribbon that is thick and dark at the stone, widens, thins and tears; small puffs need the same eroded edge, light and shadow as the big ones, and must fade to nothing before they are lone circles.
2. **Order in time.** At 0.12 s there is dust and no fire (`r6_boom1_t12`). A real one: white flash for 1 or 2 pictures, fire at its full brightness from 0.03 s and growing quickly until 0.25 s, then slower, darkening from outside in, with the last glow in cracks until 0.8 s; the dust ring starts after the fire and runs outward along the ground; the column rises and rolls inward like a mushroom; light on the surroundings follows the fire's brightness.
3. **The dust ring is a pancake** with a flat top and one colour. It needs height, lobes, holes, a lit and a shaded side, and shadow from the column. It takes the colour of the ground that it is on.
4. **The flash** is a round gradient. Give it an uneven shape and a glow over the lens that belongs to `bloom`, not to a sprite.
5. **Fire that burns** (`effect kind=fire`): flames of a camp fire, a burning car, a burning wall. Compare with photographs: thin tongues that detach, bluish at the foot, smoke that begins above, sparks that dance. Light flickers with the same noise.
6. **What hits, shows.** The lead calls you for each strong hit in the world, with place, normal, impulse and the two materials. Offer one function for this in `aero-fx` (`Effects::hit(..)` or whatever fits your code) that needs at most a few particles each and holds with 64 hits in one tick: sparks for metal, chips and dust for stone and brick, splinters for wood, glitter for glass, drops for water, a small puff for steps on earth.
7. **Slow GPUs.** With `--spare` and on `integrated`: quarter size for big clouds, no detail lookups, fewer particles. Measure there, once it runs without fault on `fast`: ten explosions at 1280x720 below 4 ms.

Take pictures at 0.03, 0.1, 0.25, 0.5, 1, 2 and 4 s of one explosion of size 1, 5 and 30, from the side with the sun behind you, against the sun, and at night. Look at each at full size and compare it in your mind with film of a real one, not with your last picture.
