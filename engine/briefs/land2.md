# Land, second round: like a place, not like a toy

Read `briefs/COMMON6.md` and `notes/land.md`. You own what you owned in round one; all of it is merged. The lead looked at your pictures at full size. Good: dunes, canyon, grass near the eye. Not good yet:

**Somebody before you began this round and was stopped.** Look first at what is there (`git log --oneline -15`, your notes, the files you own) before you believe that a point is open.

Trees have leaves now, are solid and can be felled. Begin with a picture of a forest at 2 m, 30 m, 100 m and 500 m, and judge which of these points is weakest.

1. **Trees and bushes are green balloons.** They need leaves. Trunks with bark, two or three orders of branches, and leaf clusters as cards whose pictures the engine makes itself (draw real leaves and twigs with `aero-paint`/`aero-shape` into an atlas with holes, normals and thickness; `waxy` lets light through). Normals of the leaves follow the crown, so that it is lit as a whole and has depth; darker inside. At least oak, birch, pine, spruce, palm, dead tree and four bushes, each with several seeds and ages. A crown must look right against the sky, against the sun and from 2 m away. A game that wants the simple look asks for it: `terrain style=simple`.
2. **They end after 60 m.** A forest has to go on to the horizon: whole models, then fewer cards, then crossed pictures made by the engine from its own models (8 directions, with normals and depth), then a colour of the ground. No visible border, no pop: fade with dither over several frames. 50,000 trees in view at 1080p on `fast` below 1.5 ms, on `integrated` below 6 ms.
3. **Snow, rock and mud have borders like torn paper** (`hills-1080p.png`), thin dark cracks run over the snow, and far ones show steps. The mix has to come from slope, height, curvature and noise at several sizes, measured on the smooth land and not on the triangles of the level, so that it doesn't change with distance. Snow is smooth and bluish in the shade, rock has layers.
4. **Mountains look like crumpled foil.** Compare with photographs of the Alps, of rolling hills in Tuscany, of Iceland: long ridges that branch, valleys with flat floors, scree below cliffs, water in the lowest places. One good `kind` is worth more than six poor ones, but in the end all six have to be good. Show each in the morning, at noon and in the evening, with fog of the sky's default.
5. **Loading.** The first tick of `hills` takes 61 ms. Make it below 10 ms: what stands under the player first, the rest over the next pictures on the workers, without anything falling through.
6. **Things you left**: `booms_now()` lasts one tick (keep a list that fades), files over 500 lines, `perf gpu` in hidden games works if you ask after at least 30 pictures (`--hidden` draws only for `shot`: take several shots, or see `examples/bench.rs` in `aero-render`).

Measure the picture's cost before and after with a camera inside a forest, at its border, and high above. Look at every picture at full size, and compare it in your mind with a photograph, not with your last picture.

**Seen by the lead since:** the snow of `fixtures/scenes/hills` shows the same small wave again and again, like wallpaper, when you look down a slope (camera of the scene, 900 pixels wide). Break the repetition. In a hidden run `set world.sky.wet=1` or `white=1` shows how your ground looks in rain and snow: look at both.
