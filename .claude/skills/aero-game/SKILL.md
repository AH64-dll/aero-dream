---
name: aero-game
description: Build, change, look at, test and play a game in the Aero engine while it runs, with one short text tool. Use for any game, level, scene or script made with this engine, not for work on the engine itself.
---
# Making games in Aero

One tool: MCP `aero` with `do="COMMANDS"`, or `engine/target/release/aero do GAME -- "COMMANDS"`. Commands are separated by `;`. A game is a folder: `start.aero` is the first world, `code/lib.rs` its Rust, `game.ui` its menus, the rest are assets. Metres, seconds, kilograms, Y up, -Z ahead, `rotation=LEFT,UP,ROLL` in degrees.

1. `new FOLDER; open`, once. It stays open, and each change shows in half a second: skill `aero-live`.
2. Change: `add crate place position=0,2,0 model shape=box body; set crate*.model.tint=1,0,0,1; crate.place.position.y+=1; copy crate 5 by 2,0,0; del crate-2; undo`.
3. Check with the cheapest: `get`, `look` (words), `shot 512`, `strip 2s` (movement), `explain X,Y` (why a pixel looks so), `expect player.position.z < -4 within 5s` (a test). `step 2s` lets time go on.
4. Rules: write `code/lib.rs`, then `code`. `help code` is the whole script API in 25 lines.
5. Play as a person: `play forward 2s, look left 30, jump, until see door`.
6. `keep` writes your edits into `start.aero`. `ship` makes the finished game.

**Ask, don't guess:** `help NAME` lists the fields of anything below, `find WORDS` searches. Errors say what would have been right.

## What there is
Most games need no script for these. Pages in `more/` have examples: read only the one you need.

| For | Words | Page |
|---|---|---|
| Characters, vehicles, props, acted moves | finished in Blender, then one command: skill `aero-blender` | |
| Models | `model shape="box 2 1 1 bevel 0.05 mat oak"`, `shape` and `looks` list what is ready, `plant spruce height 18`, `import FILE high=1.2`, `material` | building |
| Buildings | `build house\|tower\|wall\|fence\|bridge`: parts break and fall. `door ladder lift room`, `group file=gate.aero near=70` for repeated things and huge worlds | building |
| Movement without a script | `moving` (spin, rock, bob, path), `tween timeline states blend` | building, more |
| Player | `walker controls mover` (`view=0..3` eyes, behind, side, above), `camera`, `momentum` (hills, wind, water, ice, slides) | powers |
| Powers over things | `force does=pull\|push\|hold\|orbit\|lift\|freeze\|weight\|wind\|break\|mend` | powers |
| Physics | `body breakable blast rope cloth joint_link car wheel ragdoll` | people, powers |
| People, animals | `man woman`, `add me horse`, `locomotion animator reach agile seat sits` | people |
| Creatures that think | `eyes ears goal mind` (sees, hears, walks around things, chases) | people |
| Land, sky, weather | `terrain`, `ground raise\|road\|paint\|slope`, `earth`, `sky hour= clouds= rain= snow= fog= wind=` | places |
| Water, fire, particles | `water`, `effect kind=` with `life speed weight swirl around pull color`, `smoke trail mark` | places, powers |
| Picture | `light look camera`: blur, focus, cartoon, old pixels, shake | places |
| Player's settings | `graphics` (light mode for weak cards), `keys loudness lasting` | menus, powers |
| Menus, saves | `game.ui`, `screen panel label save tempo` | menus |
| Sound | `sound music noise`. Hits and steps sound by themselves | more |
| Playing together | `guests`, `host`, `join` | menus |
| Flat games | `flat_world sprite tile_map2d walker_2d joint_2d bones_2d one_way conveyor_2d filled` | more |

A whole game or a large part of one: skill `aero-production`. A person sees and edits the same game with `aero edit GAME`. Making a scene look like a film or photo: skill `aero-likeness`. Several agents, or models and pictures by Meshy: skill `aero-team`.

`engine/games/reality` shows powers, settings and momentum in one small game, `engine/games/valley` nearly everything else.
