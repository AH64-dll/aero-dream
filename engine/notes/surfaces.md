# Surfaces: sheets on faces, chosen by a number in the corners' colours

Date: 2026-12-30. For games in the low-poly style: one model with one material has asphalt, plaster and denim side by side.

| What | Where |
|---|---|
| `surfaces/surfaces.txt`: `NUMBER NAME METRES BUMP SHINE`, `surfaces/NAME.png`, `NAME-h.png` | `aero-render/src/surfaces.rs` reads them, and again within half a second when one was saved |
| The number: `COLOR_0`'s fourth part times 255, 1 to 31. Place on the sheet in metres: `TEXCOORD_0` | `Vert::sheet`, `Known::sheet` in the painter, `tone[0].a` in `surface.comp.glsl` |
| Coarser versions never join corners with different numbers | `aero-cluster/src/simplify_math.rs` (`unlike`), so `CONVERTER_VERSION` is 8 and models are cooked again once |
| Painter: two sizes with a glide between, two looks along what is seen at a low angle | `Surface::look`, `Surface::eight` |
| Cards: two images a sheet, sampled with mips and anisotropy. Bumps and roughness only on levels 2 and 3 | `surfaces_card.rs`, `leaning` in `surface.comp.glsl` |
| Switch | `graphics.surfaces=0` |

**Multiplied as the screen shows it:** a byte `v` makes the shown colour `v/128` times as bright, so light is multiplied by its square.
Sizes are made smaller in light, so far away a sheet becomes its mean: a sheet whose mean isn't 128 makes its faces brighter or
darker everywhere. BUMP 1 is 4 cm from black to white in the height sheet. Pieces of `breakable` have their own looks and no sheet.

**Cost**, `games/surfaces` (make it with `make.py`), 640x360, two thirds of the picture with sheets, three runs in turns with and
without on a machine with other work: the median picture is 0.8 to 2.3 ms longer (10.5 against 9.0).

**Looked at:** plain, 1, 2 on the first stage of a large game and 1, 2, 3 on `games/surfaces`, all with lavapipe. **Not looked at:** level 5 on a
real card (`plain_frag.glsl` compiles), any real card.
