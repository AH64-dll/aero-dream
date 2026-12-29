---
name: aero-likeness
description: Make an Aero scene look and move like a reference - a film, a photo, a drawing or another version of it. Use when somebody asks to rebuild, match, improve or compare a scene, or says that it looks flat, dead, fake or like a toy.
---
# Come close to a reference

Work in the open game (`aero-live`). First list what is in each shot of the reference: large shapes, light and dark, what moves, what it is made of. Then in this order, as each step hides mistakes of the next:

1. **Camera:** place, direction, lens, drift.
2. **Large shapes:** where and how high, in parts of the picture. A wrong stair is seen before a missing flower.
3. **Light:** direction of the sun, what lies in shade. `shot part=sun` shows it alone.
4. **Movement:** what stands still looks dead, however good it is.
5. **Surfaces,** then **small things.**

**Models:** words and scripts suit buildings, paths, posts. Trees, animals, faces, cloth and food close to the camera look like toys that way: use a real model there (`import FILE high=1.2`, or `make model`, skill `aero-team`). Ask before you download or pay, and note source and licence. One near thing in detail beats ten far ones. Never the same leaf or stone twice side by side: change size, turn, colour.

| Moves | How |
|---|---|
| Grass, flowers, leaves | `model.profile` 1 and 8 with their length in UV.y, and `sky.wind` |
| Far meadows | profile 2 brightens where a gust passes |
| Water | `wave_amp wave_freq net glints`, `mirror` for a calm one |
| Falling water, light on walls | profiles 9 and 10 |
| Cloth | `curtain`, `flag`, `sail`, or profile 8 on a sheet |
| What swings, floats, circles | `moving` |

**Measure, then believe your eyes:**
```
aero do GAME -- "pace step; restart; film 18s 1080x1080 format=mp4 fps=30"
aero compare reference.mp4 GAME/.aero/TAKE/movie.mp4 NEW_FOLDER --cuts=4.5,9,13.5
```
`too_still` names the places that miss most movement (`part` 0.3 is a third of the reference's), `contact.jpg` has both side by side. Fix live what a person would notice first, and film again when several are done.

Say what still looks worse, and let the person judge. What costs a weak card over half a millisecond gets cheaper or stays out there.
