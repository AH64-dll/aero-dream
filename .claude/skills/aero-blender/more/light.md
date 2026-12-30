# Light: what comes from Blender and what Aero does

Blender works out light for seconds per picture, a game has a few thousandths. So the picture comes close and never equals it.

**Bring the lamps over:**
```
python3 blend2aero.py night.blend GAME/assets/night.glb --scene night.aero     (with - for the GLB: only the light)
```
`night.aero` holds the sun, lamps, spots, sky light and camera as lines for `start.aero`. Take the lines you need. Strengths are measured: a sun of 4 in Blender is `power=100`, a lamp's watts divided by 0.126 are its `power`.

- The camera gets `metered=0 exposure=2`, which is as bright as Blender's Standard view. For a game whose player walks from sun into a house, take `metered=1 exposure=0`: the eye adapts.
- Set the light **once for a whole stage**, never for one model. If one model looks wrong in it, its colours are wrong: back to Blender.
- Never bake the sun into textures of a game where things move or break. The shadow would stay when the house is gone. Contact shadow in corners is fine, the command bakes only that.

**Order in a stage:** sun direction and colour, then `sky light=` until the shade shows colour (1.3 to 2), then lamps, then `look` (contrast, saturation, bloom) a little. Look at it on level 5 and on level 3.

**On level 5 (no graphics card), as of 31 Dec 2026:** shadow edges are stepped (5 cm), lamps shine through things, each thing takes its four strongest lamps. Work on that is on the branch `sarsaga/light`: read `engine/notes/plain.md` for how it stands.
