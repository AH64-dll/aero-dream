---
name: aero-team
description: Several agents on one Aero game at the same time, and making 3D models or pictures with Meshy. Use when work is shared between agents (world, code, models, pictures), or when a game needs a model or picture that words can't build.
---
# Several agents, one open game

The game runs once, without a window. All talk to it, and each sees what the others do at once. That is much lighter than
a game for each agent.

- **Say who you are,** always the same: `aero do GAME --who=modeler -- "..."`, in MCP `who="modeler"`, or set `AERO_WHO`. Then `undo` and `changes` are your own.
- **Take what you work on:** `claim tower*`, later `unclaim tower*`. `claims` shows who has what. Others can't change it meanwhile.
- **Look over and take back:** `edits` says who changed what since the last `keep`, `edits modeler` lists it, `undo of=modeler all` takes only that back, without a restart.
- **One writes `code/lib.rs`, one writes `start.aero`.** The others change the running world. `keep` saves everybody's edits, so say so first.
- **Your own screen:** `screen at=tower`, `screen behind=player back=8`, `screen from=0,20,0 at=tower`, then `screen turn=30` or `move=0,0,2`. From then on `shot`, `look`, `strip`, `film` and `explain` show your screen. Nobody else notices. `shot main` is what the player sees, and `screen off` ends yours.
- **Time is shared.** Who steps, restarts, plays or tests says `open own` first: a copy of the game only for you, open in 0.1 s. Your commands go there until `close`. It takes the same `start.aero` and code, so `keep` what others should find there.
- **The window belongs to the person.** They open it with `aero play GAME`, and close it again, while you work on. While they play, time is theirs: `step`, `restart`, `play` and `close` are refused, and `open own` works. In the same way `restart`, `load` and `close` are refused while another agent has used the game within two minutes. Your screen they see with F8 or `aero watch GAME NAME`, if they want to.
- **Another version of the code** needs another folder, such as a git worktree: all copies of one folder share `code/lib.rs`.

| Role | Does | Hands over |
|---|---|---|
| `builder` | places, light, land | names such as `shop-door` |
| `coder` | `code/lib.rs`, `game.ui` | fields and events that others may set |
| `modeler` | `.shape` words, `import`, `make model` | `chair.glb`, real size, looks along -Z |
| `painter` | `make image`, textures, signs, sprites | `poster.png` |

A file saved again under the same name shows at once. So builders put a box there first with the final name: `model shape=chair.glb` is empty until the file comes.

## Models and pictures by Meshy
```
make model chair "an old oak chair, plain" pay=yes triangles=6000 high=0.95
make image poster "a faded circus poster" pay=yes shape=3:4
make model robot from=robot.png pay=yes high=1.8
```
- **They cost credits of the person** (about 30 a model, 4 a picture). Ask before each batch. Only then write `pay=yes`.
- Both return at once and come into the running game after minutes. Go on with other work. `make` tells how far they are.
- The best way to a model of a certain look: make an image, look at it, then `from=` that image.
- Name one thing, its material and style. No scenes, no people in the background.
- Triangles: 3000 for small props, 8000 for furniture, 25000 for something big that is seen up close.
- The key comes from `MESHY_API_KEY` in the environment. Never ask for it, print it or write it into a file.
- First look whether `shape` or `looks` has it already: that is free and takes no time.
