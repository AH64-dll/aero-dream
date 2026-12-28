# What a game is made of without files, and what leads through it

All of it is reached through components, so `help NAME` in the live link shows an agent the same words as here.
`games/showcase` has most of it in 20 lines, `games/tiles` a flat level.

| Component | What is new | Where |
|---|---|---|
| `model shape="box 2 1 3 bevel 0.1 \| minus cylinder 0.4 2"` | shapes from a description, `mat oak` colours a part | `aero-app/src/maker.rs`, `aero-shape` |
| `model shape="land 200 height=12 seed=4"` | hills, worn by rain. Also `hills= ridge= step= worn= flat= island= cell= colors=` | `maker.rs`, `aero-terrain` |
| `material image="old brick \| moss 0.4"` | painted pictures with bumps and roughness, 512 pixels, kept in `.aero/cache/made` | `maker.rs`, `aero-paint` |
| `tile_map2d rows="....\|####"` | levels from letters: solid, drawn from a sheet | `aero-script/src/tiles.rs` |
| `label font=` | real fonts, Arabic and all others. Missing letters come from the game's fonts, then the computer's | `aero-render/src/letters.rs` |
| `timeline keys="0 place.position=0,0,0; 1 place.position=0,2,0 out !up"` | values over time, and events | `aero-app/src/timeline.rs` |
| `button sends=start` | menus with keys, pad and mouse. The player's body stands still meanwhile | `aero-app/src/menu.rs` |
| `part file=cave.aero near=60` | a part of a level, there while somebody is near | `aero-app/src/parts.rs` |
| `music song=calm.ogg layer=drums.ogg tension=0.5` | songs that fade into each other | `aero-app/src/music.rs` |
| `cloth`, `rope`, `ragdoll` | they are drawn now, and a ragdoll moves the bones of its model | `aero-app/src/soft.rs`, `limp.rs` |
| `look motion_blur=` `shake=` `pace=`, `camera focus=` `lens=` | they do what they say | `shaders/render/lens.comp.glsl` |

## Good to know

- Flat built-in shapes lay their pictures out in metres, however large they are scaled. See `laid` in `frame.glsl`.
- Bodies with a described shape are solid as they look, and creatures walk on their triangles (`nav_solid.rs`).
- `Library::set_maker` is the place for more kinds of descriptions.
- `System::before` runs before the scripts, `System::troubles` writes to the log.
- Recordings hold the mouse's place, too (version 2). Older ones are refused.
- A font of the computer looks different on another one. A finished game should bring its own.

## Open

- Land is one piece of at most 256 by 256 squares, without levels of detail beyond those of `aero-cluster`.
- Songs change at once, not on the beat, though `aero-sound` could wait for it.
- What changed in a `part` is forgotten when it goes away.
- Creatures plan ways only within 100 metres of 0,0,0 on floors that are wider than 64 of their tiles (410 m).
