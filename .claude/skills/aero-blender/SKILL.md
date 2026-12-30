---
name: aero-blender
description: Make characters, creatures, vehicles, props and their animations in Blender and bring them into an Aero game with colours, movement, bones, faces and light intact. Use for any model or clip that isn't a plain wall, floor or block, and when an imported model looks white, flat, dark or worse than in Blender.
---
# Models and animations from Blender

**The rule:** finish the model and its clips in Blender, then import once. In the game a plain box of the right size stands in for it until then. Nothing about colour or movement gets repaired in Aero: go back to the `.blend` and run the command again.

| Make in Blender | Make in Aero |
|---|---|
| Characters, creatures, bosses, vehicles, weapons, props | Ground, walls, houses, blocks (words of `model shape=`, surface sheets) |
| Acted moves: attacks, tricks, falls, dances, faces | What depends on the moment: blending, feet on slopes, looking at things, ragdolls, breaking |
| Colours, wear, painted folds, soft contact shadow | Sun, lamps, sky, live shadows, the look of the picture |

## The way
1. **Build by script** with Blender as a Python module (`pip install bpy`, Blender 5, no window needed). Copy `example.py`: bevels, painted materials with worn edges, a moving part, sun, sky, camera.
   ```
   python3 example.py speaker.blend picture.png
   ```
2. **Look at the picture** before you go on. Three rounds at least: shape first, then colour, then small things. From the front, the side, and as near as the player will stand. Never type triangles in by hand: use modifiers (bevel, subdivision, solidify, mirror, boolean) and painted materials.
3. **Animate in Blender** and watch a small film of each clip there. See `more/movement.md`.
4. **One command** makes it ready:
   ```
   python3 blend2aero.py speaker.blend GAME/assets/speaker.glb --size 1024
   ```
   It applies modifiers, unwraps, and bakes colour, glow and contact shadow into one image. It keeps names, parents, origins, bones, clips and shape keys. The `.blend` isn't changed.
5. **In the game,** at the lowest graphics level first:
   ```
   add prefs graphics level=5; add speaker place position=1.2,0,-1 model shape=assets/speaker.glb animator clip=wiggle; keep; step 12t; shot 640x640
   ```
   `keep` before `close`, or the edits are gone. Put the shot beside Blender's picture.

## Measures and names
- 1 unit is 1 metre, Z is up in Blender. **What shall look ahead in Aero (-Z) faces +Y in Blender,** which is Blender's back view.
- The origin of an object is where it turns: hips of a leg, hinge of a door, ground between the feet of the whole.
- Names of objects, bones and actions are the names in the game. An object with the custom property `aero_skip` stays out (ground, backdrop, helpers).
- Low poly by choice: 1,000 to 3,000 triangles for a prop, about 25,000 for a giant that fills the picture. A strong outline first, bevelled edges that catch light, details in three sizes.

## Options
`--size` 512 for small props, 1024 usual, 2048 for a boss. `--ao` 0 to 1, how strong the contact shadow is (0.65). `--lift 1.1` brightens the colours. `--only COLLECTION`. `--render PICTURE.png` also takes Blender's picture. `--scene` brings the light: `more/light.md`.

It takes 2 s for one small object and about 70 s for 18 objects with worn edges. Use `--size 256` while you only check movement.

## When it looks wrong
| In Aero | Why |
|---|---|
| Plain white | Exported without the command. Painted (procedural) materials exist only inside Blender |
| Dark side nearly black | Shade in Aero is darker than in Blender: `set sky.sky.light 2`, or `--scene` |
| Colour of one part at the edge of another | Image too small for so many parts: a larger `--size` |
| Inside out or holes | Normals: recalculate outside in Blender |
| Clip is one still pose | The action has keys at one frame only: key both ends |
| `WARNING ... shape keys` | A face can't keep other modifiers. Apply them in Blender, then make the keys |

**Not carried over:** glass and other see-through materials, metal (its colour comes, its mirror look doesn't: set `material metal=` in Aero), glow as light (the colour is baked: put a `light` there), hair, simulations, and instances of collections (make them real first).
