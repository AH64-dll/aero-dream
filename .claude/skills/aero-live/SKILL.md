---
name: aero-live
description: Change an Aero game while it runs, and see each change in half a second. Use before the first change to any game, scene, model, light, water or shader made with this engine, and whenever you are about to rebuild, close, open or film a game only to see what a change did.
---
# Work on the open game

Open the game once, leave it open, and look after every change. `aero do GAME -- "COMMANDS"` or the MCP tool `aero` talks to it.

```
aero do GAME -- "open window; pace step; restart; step 116t; shot 900x900"
aero do GAME -- "set lagoon.water.net=4 lagoon.water.glints=1; shot 900x900"
```

`window` lets the person watch and say "more" or "less". Leave it out if nobody looks. With `pace step` time stands still, so two pictures differ only by your change. `pace real` lets it run for the person.

## What you changed, and what shows it

| Changed | Do this | Takes about |
|---|---|---|
| A value, a new or removed thing | `set`, `add`, `del`, `undo`, then `shot` | 0.5 s |
| Many places of one thing | put it into a group file such as `lamp.aero` and save that | 0.4 s |
| A `.glb`, `.shape`, picture or `game.ui` | save it under the same name | 0.5 s |
| All of `start.aero`, by a script | `restart; step 116t; shot` | 0.7 s |
| `code/lib.rs` | `code`. The world stays as it is | 0.9 s |
| A shader in `engine/shaders` | save it, `step 2t; shot`, and `log 3` says that it was swapped | 1.5 s |
| A file in the game's `shader-overrides` | `close; open`: these are only read at the start | 3 s |
| The engine's own Rust | `cargo build --release`, `close; open` | 40 s |

These were measured in a game with 1016 entities and 4.5 million triangles. Opening one for the first time took 23 s.

## Rules

1. **Never write `open; ...; close` to see a change.** That is for a final film or a test. If you are about to do it, use the table.
2. **Look for a value before you write a script.** `help water` or `help sky` lists the fields. Try the value live, and only then write it down.
3. **A script that makes a scene does only the part you changed,** and the game takes it with `restart`. Making everything again for one colour is the most common waste.
4. **One question, one picture.** `get` and `look` are cheaper than `shot`. Use `shot 512` for most things and a large one only for detail. `strip 2s` shows movement in one picture, `explain X,Y` tells why a pixel looks as it does.
5. **Several guesses in one call:** `set a.water.net=2; shot 512; set a.water.net=4; shot 512; set a.water.net=6; shot 512`.
6. **`keep` when it is right.** It writes your edits into `start.aero`. If a script makes that file, put the values into the script instead, or the next run loses them.
7. **Film, speed and tests come at the end,** or when only they can answer. Measure speed with nothing else running, and compare with the old version in turn.

If something doesn't show: `log 5`, then `get` the value. "start.aero was saved since" means `restart`.
