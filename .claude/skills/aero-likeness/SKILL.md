---
name: aero-likeness
description: Make an Aero scene look and move like a reference - a film, a photo, a drawing or another version of it. Use when somebody asks to rebuild, match, improve or compare a scene, or says that it looks flat, dead, fake or like a toy.
---
# Come close to a reference

Read `aero-live` first: everything here is done in the open game.

## 1. Look before you build
Take the reference apart in still pictures, one or two for each shot. Write a list of what is in each: large shapes, what is light and dark, what moves, what it is made of. Large things come first. A wrong path of a stair is seen before a missing flower.

## 2. Work in this order
Each step hides mistakes of the next, so don't polish the last one first.

1. **Camera:** the same place, direction, lens and drift. Nothing can be compared before that.
2. **Large shapes:** where they are and how high, in parts of the picture.
3. **Light:** direction of the sun, what lies in shade, colour of the sky. `shot part=sun` shows it alone.
4. **Movement:** plants, water, cloth, animals. What stands still looks dead, however good it is.
5. **Surfaces:** textures and small detail.
6. **Small things:** props, sparkles, birds.

## 3. Models and surfaces
Shapes made of words or by scripts are quick and suit buildings, paths, posts and rails. Trees, animals, faces, cloth and food that are close to the camera look like toys that way.

- Use what is there first: `shape`, `plant`, `looks`, and the recipes in `guide/ENVIRONMENTS.md`.
- For things close to the camera use a real model with its own textures: `import FILE high=1.2`. Ask the person for files, or whether you may download some, and name the source, the size and the licence. CC0 needs no credit. Keep a list of what came from where.
- Give one near thing real detail before ten far ones. Far things need fewer triangles.
- The same leaf, stone or flower must not be seen twice side by side: change size, turn and colour a little.

## 4. Movement
| What | How |
|---|---|
| Grass, flowers, leaves | `model.profile` 1 and 8 with their length in UV.y, and `sky.wind`. Without that they stand still |
| Far meadows | profile 2 brightens where a gust passes |
| Water | `wave_amp wave_freq net glints`. A calm mirror needs `mirror`, bright lines on the ground `net` |
| Falling water, light on walls | profiles 9 and 10 |
| Cloth | `curtain`, `flag`, `sail`, or profile 8 on a sheet |
| Things that swing, float or circle | `moving` |

`strip 2s` shows whether it moves at all.

## 5. Measure, then believe your eyes
```
aero do GAME -- "pace step; restart; film 18s 1080x1080 format=mp4 fps=30"
aero compare reference.mp4 GAME/.aero/TAKE/movie.mp4 NEW_FOLDER --cuts=4.5,9,13.5
```
It prints `too_still`, the places that miss most movement. `part` 0.3 means a third of the reference's. `report.json` has brightness, colour, detail and movement for each ninth of the picture, and `contact.jpg` both side by side. Fix the worst number that a person would notice, live, and film again only when several are done.

Numbers don't say that it is beautiful. Say what still looks worse than the reference, and let the person judge.

## 6. Keep it fast on weak cards
Compare the speed with the version before, in turn, on each card, with nothing else running. If something new costs more than half a millisecond on the weak one, make it cheaper or leave it out there.
