# Interface and effects, fifth round

Read `briefs/COMMON5.md`, `notes/interface.md`. You own what you owned in round four. All of it is merged. The lead looked at your pictures; this is what isn't good yet:

1. **Size.** At 1.5× only the text grew: boxes, gaps, bars, the toggle and the slider's knob stayed. Everything is in units that follow the scale: the picture at 1.5× must be the one at 1× enlarged, and sharp. The scale follows the window's height by default (1 at 1080 lines) and players can change it.
2. **Letters.** "PAUSED", "Music" and "BRIDGE" are cut at the last letter: the glyph's box is too small. Kerning, baseline and centring must be right for Latin and Arabic, at 10 to 80 px. Text in `Auto`-wide panels can be centred. Right-to-left interfaces mirror their layout, not only their text.
3. **Looks good without work.** A default style that a designer would accept: distances from one scale, a clear order of importance, hover, press, focus and disabled states with short easing, panels that open and close. Pictures, nine-slice frames and icons (a small own set, drawn as shapes). Add screens in the world (`ui` on a quad of an entity), floating names over things and damage numbers.
4. **Input for real.** Mouse, keyboard and pad in a window: the mouse is freed when something can be pressed and caught again after, focus moves by direction, sliders and lists work with a pad, the game doesn't get what the interface used. Test through `aero-live` as the player: `play press Resume`.
5. **Fire and smoke look like cotton balls.** Compare with photographs you know. Sprites need shapes that change over their life (own flipbooks computed from noise or a small fluid solver at build time, kept in the cache), motion vectors between frames, light from one side with self-shadow (six-way light maps), heat that glows by temperature, and size that grows with age. Rows to improve: explosion, fire, smoke, dust. Then lamps for particles (`scene.lights` into the light buffer), all particles at half size with sprites in between, and rain that splashes where it lands.
6. **Dust where something lands.** Physics now can tell impacts (read its notes): dust by the material and the force, limited in number.

Look at every picture yourself at full size, and be a strict judge.
