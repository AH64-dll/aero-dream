---
name: aero-live
description: Change an Aero game while it runs, and see each change in half a second. Use before the first change to any game, scene, model, light, water or shader made with this engine, and whenever you are about to rebuild, close, open or film a game only to see what a change did.
---
# Work on the open game

Open it once and leave it open. **It opens no window, and you need none:** `shot` and `look` show you everything. The
window is the person's, who opens it with `aero play GAME` at any time, also while you work. Use `open window` only if they
ask you to. A hidden game costs nearly nothing: it sleeps when nobody calls, and has the graphics card only for pictures.

```
aero do GAME -- "open; pace step; step 116t; shot 900x900"
aero do GAME -- "set lagoon.water.net=4 lagoon.water.glints=1; shot 900x900"
```
With `pace step` time stands still, so two pictures differ only by your change. `pace real` lets it run.

| Changed | Do this | Seconds |
|---|---|---|
| A value or a thing | `set add del undo`, then `shot` | 0.5 |
| Many of one kind | save their group file, such as `lamp.aero` | 0.4 |
| `.glb`, `.shape`, picture, `game.ui` | save it under the same name | 0.5 |
| All of `start.aero` | `restart; step 116t; shot` | 0.7 |
| `code/lib.rs` | `code` | 0.9 |
| `engine/shaders` | save, `step 2t; shot; log 3` | 1.5 |
| The game's `shader-overrides` | `close; open` | 3 |
| The engine's own Rust | `cargo build --release`, `close; open` | 40 |

1. **Never `open; ..; close` to see a change.** That is for a final film or a test.
2. **Try a value live before you write a script.** `help water` lists the fields.
3. **A script makes only the part that changed,** and `restart` takes it. Making all again for one colour is the most common waste.
4. **One question, one picture.** `get` and `look` cost less than `shot`, `strip 2s` shows movement, `explain X,Y` a pixel.
5. **Several guesses in one call:** `set a.water.net=2; shot 512; set a.water.net=4; shot 512`.
6. **`keep` when it is right.** If a script makes `start.aero`, put the values into the script instead.
7. **Film, speed and tests come last.** Measure speed with nothing else running, old and new in turn. `perf new` forgets the slow start.

Nothing shows? `log 5`, then `get` the value. "start.aero was saved since" means `restart`.
