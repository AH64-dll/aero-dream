# Land, third round: mountains that one wants to walk in

Read `briefs/COMMON6.md`, `notes/land.md`. You own what you owned in round two. It is all merged, and `hills` keeps your new picture.

The lead looked at your pictures at full size. Good: the forest from 100 m and 500 m, loading, the end of the wallpaper in the snow. Not good, worst first:

1. **Mountains** (`r4-mtn-noon`, `r3-mtn-evening`, `hills`). Rock is a grey smear with soft edges, as if somebody had painted with a sponge. There are no ridges, no valleys, only round lumps. Do it like nature: make a height field of a few kilometres (1024 or 2048 samples, once for each seed, on the workers, cached), and let water and time work on it: uplift along ridges, hydraulic erosion (stream power with drainage area, or droplets), thermal erosion that gives scree at the angle of rest. Rivers then lie where the drainage area is large. Finer detail comes from noise that depends on slope and flow, so that gullies run downhill. The endless land beyond repeats nothing: blend neighbouring tiles of that field, or erode each tile with a margin.
2. **Where rock, snow, grass and scree meet.** Decide by slope, height, flow and curvature **from the height field**, and then break the border with the height of the materials themselves (height blending: snow fills the gaps between stones first, grass grows in cracks). Borders of a few centimetres to a metre, never tens of metres of mush. Rock needs large forms in its normal and colour: layers, cracks, ledges. Measure by eye at 2 m, 50 m, 1 km.
3. **Dark cracks and steps**: hairlines in creases of the snow (`r4-mtn-noon`), saw teeth on canyon ridges (`r3-can`, middle). Those are seams between levels or squares, or triangles that flip. Find out which, prove it with a picture of the triangles, repair the cause.
4. **The canyon** has grey boulders lying around at even distances, and striped bands that look like a rib cage. Stones have the colour of their rock, lie below cliffs, in groups and in all sizes, half buried. Bands follow the height exactly and erode unevenly.
5. **Ground near the eye** is flat and blurred (`r3-forest-2m`): grass is thin, and between the blades is a green carpet. Denser blades near the eye that lean and vary in colour, leaf litter and twigs below trees, small stones, bare earth on paths, and real relief from the height of the material (parallax or displaced triangles within 10 m).
6. **Light in the woods**: tree shadows end somewhere, far trees float without any. Far trees need a shadow or at least darker ground below.
7. `briefs/todo-land.md` lists faults that random commands brought up: many lands at once, a land 1e30 m away. Repair them.
8. The camera of `fixtures/scenes/hills` now looks at an empty slope: place it, the ball and the man again so that one sees mountains, a valley and the forest.

Costs at 1920x1080 on `fast`: land and plants together below 3 ms, `integrated` at half size below 8 ms. `aero live FOLDER me player -- "play wait 2s"` and then `perf gpu` as builder gives the milliseconds of each pass.
