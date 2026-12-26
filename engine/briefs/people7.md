# People, seventh round: faces and clothes

Read `briefs/COMMON6.md`, `notes/animation.md`. You own what you owned in round six; all of it and your patch are merged.

The lead looked at your pictures at full size. Very good: bodies without seams, feet that don't slide, horse and dog, 200 people for a millisecond. Not good, worst first:

1. **Faces.** At 2 m a face is a brown egg with two dark lines (`woman_2m`). It needs eyes with white, iris, pupil, a glint and lids that open; brows, nose with wings, lips in their own colour, ears, cheekbones, chin. Colour in detail comes from a texture that the engine paints for each person (512 or 1024 pixels for the head, with normals and roughness: pores, wet eyes, lips), not from colours of vertices. Different people must be told apart: at least 8 good faces for women and men, young and old, several skins. Show a row of 12 heads.
2. **Borders of clothes are blurred** over 10 cm, because colours lie on vertices. Cut the mesh at the border, or paint clothes into the texture of the body. Clothes are thicker than skin: a collar, cuffs, a hem, a belt, buttons, folds at elbows and knees. A knight wears plates with edges that shine like metal, and not a grey pullover.
3. **Hair** is a cap. Make strands in groups (cards from `aero-paint` with holes, or shells), a hairline, a parting; short, long, tail, curly, beard. Long hair hangs and swings a little.
4. **Shapes.** Shoulders are too wide and round, hips spread like trousers for riding, arms are sausages. Compare with an anatomy drawing: collar bones, elbow, wrist, calf, knee cap. Hands need knuckles and nails at 1 m.
5. **Moves for games**, made by the engine as the walk is: idle in 3 ways, talk with hands, wave, point, sit, crouch, climb a ladder, pick up, push, swim, two sword blows, block, shoot with two hands, hit from four sides, die in two ways, dance. `animator play=wave` or whatever fits what exists. They blend, and feet stay where they stand.
6. **Costs.** First use of a new person builds for 194 ms: not in the frame. Build on the workers and show a simpler one until then, except in hidden runs, which wait.

A game changes everything with words (`model shape="humanoid female age=60 hair=grey coat=brown"`); list them all in `help shape` in one short paragraph.
