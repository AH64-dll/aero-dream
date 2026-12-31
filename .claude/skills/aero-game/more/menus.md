# Menus, saves, settings, playing together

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

Playing together: put `guests` on the player's entity, then `host` on one computer (or `aero-run GAME --host 6464`) and `join ADDRESS` on the others (`join` alone looks in the same network). Whoever comes gets a copy of the player with its children and camera, called `hero-p1`, `hero-p2`... Only button presses are sent, since the same presses give the same game, so a thousand flying bricks cost nothing. That needs scripts that treat every row with `controls` alike and never ask for the entity called `hero`; `g.each2::<Hero, Controls>()` does it by itself. Events `joined` and `left` tell who came, and menu events have the player's figure as `source`. In menus: `does="together host"`, `"together join"`, `"together leave"`; bindings to `hero.health.now` show each player their own. Menus don't stop time while others play. Agents edit at the host, and everybody has the change half a second later. Guests see their own figure move at once, whether `mover` steers it or a script (that is learned within a few steps; not in flat worlds). `--lag 60` at both shows how a line across a continent feels. `players` says who is there.

Settings: `add prefs keys loudness lasting guests`. `keys` holds what each action is on: `button "Jump: space" bind=prefs.keys.jump prefix="Jump: " does="listen prefs.keys.jump"` waits for the next key, mouse button or pad button (`help keys` lists the usual ones), and `slider bind=prefs.keys.mouse min=0.2 max=3` sets the mouse.

Keys in a menu: arrows or W A S D go from button to button, Tab to the next, Enter or Space presses it, on a pad the cross and the lower button. Escape does nothing by itself: say `key escape does=back`. An action such as `Controls::USE` is what a script asks for, and `prefs.keys` says which keys it is on: `help keys` lists the actions with their usual keys.

Finished game: `aero ship GAME`. Which files stay out says `ship.json` in the game's folder: `{"version": 1, "without": ["docs", "tools", "tests"]}`. With `"models": ["assets/hero.glb"]` only these models go in. Code, notes (`.md`) and folders that begin with a dot never do.
