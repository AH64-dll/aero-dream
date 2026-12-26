---
name: aero-game
description: Build, change, look at, test and play a game in the Aero engine while it runs, with one short text tool. Use for any game, level, scene or script made with this engine, not for work on the engine itself.
---
# Making games in Aero

One tool does everything: MCP `aero` with `do="COMMANDS"`, or from a shell `engine/target/release/aero do GAME -- "COMMANDS"` (`aero do GAME player -- ..` to play honestly). Commands are separated by `;`. A game is a folder: `start.aero` builds the first world, `code/lib.rs` is its Rust, other files are assets.

1. `new FOLDER; open`. Add `window` to `open` if a person should see it.
2. Edit the running world. An address is `ENTITY.COMPONENT.FIELD`, names may hold `*`, and `.x` picks one number (`crate.place.position.y+=1`). `crate.position` is enough if only one component has such a field, and `set crate.place position=0,1,0 scale=2,2,2` names it once:
   `add crate place position=0,2,0 model shape=box body; set crate*.model.tint=1,0,0,1; copy crate 5 by 2,0,0; undo`
3. Check with the cheapest thing that answers the question: `get`, then `look` (words), then `shot 512` (a picture costs as much as a page of text). `step 2s` lets time go on by exactly that much, and a game without a window then waits for the next step (`pace real` lets it run again). `expect player.position.z < -4 and no crate-1 within 5s` answers `yes` or what is different, stops there, and makes the shell command fail: put a few after your steps and a whole test is one call.
4. Behaviour: write `code/lib.rs` with your own file tools, then `code`. `help code` shows the whole script API in 25 lines. Mistakes come back with line numbers, and the running game keeps its old code.
5. Models: `shape` lists what is ready to use (`model shape=chair`), and words make new ones: `model shape="box 2 1 1 bevel 0.05 mat oak | minus cylinder 0.3 3"`, or the same words in a file `tower.shape`. `help shape` has the whole language. `import FILE`: glTF, OBJ, PNG, JPEG, WAV, fonts and more. Files that are saved again load again by themselves.
6. Play it as a person: `play forward 2s, look left 30, jump, until see door`. It answers what is seen and heard.
7. `keep` writes your edits into `start.aero`. Without it they end with the game.

Ask for details only when you need them: `help water` lists one component's fields, `help` all commands and components, `find WORDS` searches both. An error says what would have been right.

Say it once: things that belong together go into a file such as `gate.aero`, written like `start.aero` with places around 0,0,0 (or `pack gate.aero post-* lamp` makes it from things that are there). `add gate-2 place position=5,0,0 rotation=90 group file=gate.aero` brings it in, and its `door` is `gate-2-door`. Saving the file changes every one of them while the game runs. `near=70` has it there only while the player is that close and remembers what was changed: a world of thousands of houses costs as much as the few around you. `on=0` takes a whole level away.

What the engine does by itself, as components: `mover` lets a player walk, look and jump without a script (`add player place position=0,1,0 walker controls mover; add eye place parent=player position=0,0.7,0 camera`; `view=1` from behind, 2 side, 3 above), `model shape=humanoid locomotion walker` is a person who walks, runs, stops, sidesteps and takes stairs as `walker.wish` says, from recordings of a real one (add `agile` and it vaults, climbs up to 2.2 m, leaps over gaps, ducks and rolls by itself; `ragdoll rises=1` is knocked over by blasts and heavy things and gets up again; `locomotion.jolt=4,0,0` is a blow; `locomotion.crouching=1` sneaks; `style=old` moves like the `motions/old_*.bvh` that you put into the game's folder; `add sword place parent=man joint=hand_r model shape=box body kind=1` is in the hand and hits things), `body walker joint_link rope door lift` move and collide, `car` drives (`kind=1` motorbike, 2 boat, 3 hovercraft, 4 plane; it needs a `body` and looks along -Z), `breakable blast` break walls and explode, `water smoke effect` flow, `terrain` with `ground raise|road|paint` makes endless land whose trees stop things and are felled by blasts and fast cars, `sound` plays (hits and steps sound by themselves, by what things look made of: `body made=metal` says it), `sky light look` set the picture, `eyes ears goal mind` make creatures that notice, chase and find their way.

Menus and on-screen numbers are a `game.ui` in the game's folder, read again when it is saved, and need no script:
```
screen title pause=1 bg=#0b1020
  column anchor=center gap=12
    text "The crate" size=48
    button "New game" does="go play"
    button "Go on" does=slot-1.save.read if=slot-1.save.is_there
    slider bind=prefs.loudness.music min=0 max=1
screen play
  key escape does="go title"
  text bind=player.health.now prefix="HP " anchor=top_left pad=16
```
`does` takes `go SCREEN`, `back`, `quit`, `NAME.COMPONENT.FIELD=VALUE` (without a value it adds 1), several with `;`, and anything else is an event for scripts. `pause=1` stops time while it is shown, `if=`/`if=!` shows something only when a value isn't/is 0, `as=time` writes seconds as 1:05. `add hud screen show=title` lets scripts switch screens. As a player: `play press New game`. Saved games are entities: `add slot-1 save title="Cave"`; what an entity with `lasting` holds (settings, best times) outlives restarts and loading. `add prefs loudness lasting` with sliders is a settings menu for sound. `tempo speed=0.2` is slow motion. `ship` makes the finished game: a folder with a program that players start.

Playing together: put `guests` on the player's entity, then `host` on one computer (or `aero-run GAME --host 6464`) and `join ADDRESS` on the others (`join` alone looks in the same network). Whoever comes gets a copy of the player with its children and camera, called `hero-p1`, `hero-p2`... Only button presses are sent, since the same presses give the same game, so a thousand flying bricks cost nothing. That needs scripts that treat every row with `controls` alike and never ask for the entity called `hero`; `g.each2::<Hero, Controls>()` does it by itself. Events `joined` and `left` tell who came, and menu events have the player's figure as `source`. In menus: `does="together host"`, `"together join"`, `"together leave"`; bindings to `hero.health.now` show each player their own. Menus don't stop time while others play. Agents edit at the host, and everybody has the change half a second later. Guests see their own figure move at once if `mover` steers it; one that a script steers answers a round trip later. `--lag 60` at both shows how a line across a continent feels. `players` says who is there.

Settings: `add prefs keys loudness lasting guests`. `keys` holds what each action is on: `button "Jump: space" bind=prefs.keys.jump prefix="Jump: " does="listen prefs.keys.jump"` waits for the next key, mouse button or pad button (`help keys` lists the usual ones), and `slider bind=prefs.keys.mouse min=0.2 max=3` sets the mouse.

Looks worth knowing: `sky hour=18 clouds=0.6 shade=0.5` gives sun, colours of the day, real clouds that drift with `wind`, and their shadows on the land; a hand-made sun is `light kind=2 power=100` (100 is daylight); `sky rain=0.7` or `snow=0.7` bring their own clouds, wet ground and puddles or white ground within half a minute, and roofs keep both off (only where rays are traced); `wet=1` and `white=1` are there at once and stay; `mark kind=crack|splat|puddle|hole|scratch|dirt|soot size=2` or `mark image=arrow.png` lies on floors and walls by itself (put it on the surface, no turning needed; `parent=NAME` sticks it to one thing), `blast` leaves soot, `material clear=1` is glass (`roughness` frosts it, `color` tints it), `coat=1` is varnish, car paint or a wet layer, `fuzz=1` velvet and cloth, `waxy=0.5` lets light into leaves, skin, wax and marble so that thin parts glow against the sun (in shapes: `mat car_paint|velvet|leaf|skin|wax|marble|jade` or `mat #c33 coat 1`), `sky fog=150 fog_height=20` (metres to half sight, metres up) is fog that lies low and shows light rays, `camera focus=5` keeps only what is five metres away sharp (`soft=2` blurs the rest more), `look motion_blur=0.5` smears what is fast as film does, `look bands=3 line=2` is a cartoon with drawn lines, `look pixels=180` an old game with large pixels, `look shake=0.6` shakes the camera once, `trail` leaves a band behind what moves (`across=0,1.2,0` for a blade 1.2 m long), `sprite lit=1` lets lamps and the sun light a flat picture.

Several agents at once: `claim NAME..` keeps others off, `undo` takes back only your own edits, `changes` says what is new.
Units are metres, seconds, kilograms and radians in fields, degrees where you write a rotation as numbers: `rotation=30,-10` turns 30 to the left and tilts 10 down (a third rolls). Y is up, -Z is forward.
