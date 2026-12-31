# Powers over things, a player with weight, light graphics

## `force`: whoever holds it rules what is loose
It moves bodies, pieces of broken walls and walkers around its place. `does`: pull, push, hold (a ball in the air), orbit, lift, freeze, weight (`way` is the gravity in there), wind, break (all that is `breakable`), mend (broken things fly together again, others go back to where they began).

```
add eye place parent=hero position=0,0.7,0 camera
add hand place parent=eye position=0,0,-6 force does=hold reach=7 on=0 most=350 spares=hero
```
- `hand.force.on=1` while a button is held. `hand.force.throw=0,3,-30` throws all of it ahead and lets go.
- `takes=1` only pieces, `takes=2` only whole things. `heaviest=500` leaves cars alone. `walkers=0` leaves people alone.
- One hit that knocks a hole: `does=break reach=1.8 way=0,0,-7`. A whole street rewound: `does=mend reach=200 strength=8`.
- The gravity of the world is `sky.gravity` (9.81; 3 is the moon, 0 floats, -1.5 falls up). Slow motion is `tempo speed=0.25`.
- `held` says how many it moves. Many broken walls throw up dust: `look dust=0.25` keeps the view clear.

## `momentum`: a walker with weight
`add hero place position=0,1,0 walker controls mover momentum`. It gets faster downhill, slower uphill, flies off ramps and keeps its speed in a jump. Crouch slides. `body friction=0.05` is ice, `water flow=1.6,0,0` a current, `sky wind=30,0,0` a storm that moves whoever stands, less behind walls. Turn each down on its own: `slope wind water air grip most`.

## Particles of your own
Take the nearest `effect kind=`, then change `life speed weight swirl around pull color size amount`. `kind=magic around=5 pull=14` streams into a point, `pull=-40` bursts out of it, `weight=-1` falls up. `burst` goes up by 1 for one puff.

## `graphics`: the player chooses
`add graphics graphics lasting`, and buttons in `game.ui`:
```
button "Auto" does="graphics.graphics.level=0"
button "Light" does="graphics.graphics.level=1"
slider bind=graphics.graphics.scale min=0.4 max=1
column if=graphics.graphics.level==4
  toggle "Motion blur" bind=graphics.graphics.blur
```
Levels: 0 by the card, 1 light, 2 middle, 3 all, 4 by its own fields (`rays shadows corners blur`), 5 painted by the processor, for computers without a graphics card, which 0 chooses there by itself. Look at every game on 5 too: `set graphics.graphics.level=5; shot 640`. Not on 5: terrain, plants, water, cloth, ropes. `grass` and `scale` count with each level. In a window the picture's inner size goes down by itself to hold `rate` or `look.rate` (60). Copy the whole screen from `engine/games/reality/ui.ui`. Try a game on level 1 before you add much: `perf` tells the time.
