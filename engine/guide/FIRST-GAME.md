# Your first game

From an empty folder to a finished game that you can give to somebody. It takes about a quarter of an hour.

## 1. What you need

- A 64-bit computer with Windows 10 or 11, or Linux, whose processor knows AVX2 (nearly all since 2015).
- A driver for Vulkan 1.3. A graphics card brings one. Without a card, the processor draws games in a plain look. On Linux
  that takes the package `mesa-vulkan-drivers`, which `install.sh` offers. Windows has no such driver of its own, so there a
  card, or the graphics part of the processor, is needed.
- For games with code of their own: Rust. The setup for Windows and `install.sh` for Linux fetch it if you have none that works.
  If you only unpacked the archive, get it from https://rustup.rs. On Windows choose *Customize installation* there and write
  `x86_64-pc-windows-gnu` as the host: that one needs nothing else.

The installer puts the command `aero` into your PATH, so open a new terminal after it. Without the installer, write the whole
path to `bin/aero` instead.

## 2. Begin

```
aero new my-game
aero play my-game
```

The first line of `start.aero`, `add prefs graphics lasting`, lets each computer choose how rich the picture is. Without it every
computer gets the full look, which takes seconds for a picture where there is no graphics card.

The first start compiles the engine's script library, once, for about half a minute. Then a window opens: a floor, a wall, a
crate that falls, and a gold ball. Click into it, walk with W A S D, look with the mouse, jump with space. Walk into the ball, and the text in
the corner counts it. Escape gives the mouse back.

Two files made that:

| File | What it is |
|---|---|
| `start.aero` | the world as it begins, one thing in each line |
| `code/lib.rs` | the rules, in Rust |

### Preview a frame with the final shaders

Run `aero preview my-game 90 720x720` for a PNG at tick 90. Aero builds the game code, starts a hidden
game, restarts the simulation, advances it at fixed steps, saves the picture, prints the path and exits.
Omit the size for 720 by 720 or omit both numbers for tick 1. Agents can use `aero do my-game -- "preview 90 720x720"`.
If the game is already running, use `shot 720x720` in that session to keep its state.

Use **aero review my-game --json** for named views and **aero studio my-game** for repeated changes to a paused frame.
Use **aero shader-info my-game --init** to pin the engine shaders. Place changed files under **shader-overrides**.
Complete game shader trees also work. See [Building environments](ENVIRONMENTS.md) for the recipe format, profiles, preflight checks, recording and export.

## 3. Change it while it runs

Leave the window open, and say this in the terminal:

```
aero do my-game -- "add lamp place position=0,3,-3 light power=200 color=1,0.6,0.3"
aero do my-game -- "set crate.model.tint=1,0.3,0.2,1"
aero do my-game -- "copy crate 5 by 1.2,0,0"
```

It happens at once. `undo` takes the last one back, and `keep` writes everything into `start.aero`, so that it is there next
time. In PowerShell and in Linux shells alike, quote the commands as above.

With the mouse instead: `aero edit my-game` opens the editor.

Names and words explain themselves: `aero do my-game -- "help light"` lists what a light has. [COMPONENTS.md](COMPONENTS.md) has
all of them, and [COMMANDS.md](COMMANDS.md) all commands.

## 4. Change the rules

Open `my-game/code/lib.rs`. `take_coins` runs 60 times a second. Find the line

```rust
purse.coins += coin.worth;
```

and put this one below it, which makes the player jump for joy (5 metres a second, upwards):

```rust
if let Some(mut walker) = g.get::<Walker>(player) { walker.jump = 5.0; }
```

Then:

```
aero do my-game -- code
```

The running game has the new rules, and everything in it stays where it was. If there is a mistake, you get its line, and the
old rules go on.

To have more balls to take:

```
aero do my-game -- "copy coin 6 by 1,0,0; keep"
```

## 5. A menu

Write this into a new file, `my-game/game.ui`:

```
screen title pause=1 bg=#0b1020
  column anchor=center gap=12
    text "My game" size=48
    button "Play" does="go play"
    button "Leave" does=quit variant=secondary
screen play
  key escape does="go title"
```

It is there as soon as you save it.

## 6. Give it to somebody

```
aero ship my-game
```

This makes the folder `my-game-finished` beside it. It holds one program and everything that it needs: no engine, no Rust, no
installation. The game has been started once from there, so nothing is missing. Pack the folder as a zip file, and that's it.

Players' saves are in `%LOCALAPPDATA%\my-game` on Windows and in `~/.local/share/my-game` on Linux. If the game ever crashes,
it goes on from a moment before, and `crash.txt` in that folder says what happened. Ask your players for that file.

## What next

- Play the small games in `games/`: `aero play games/platformer`, `embers`, `chase`, `tiles`, `showcase` and `valley`, a village
  with nearly everything at once. Copy them first if you want to change them.
- [FOR-AGENTS.md](FOR-AGENTS.md) is a dense page about everything the engine can do, written for AI agents. It's worth reading
  for people, too. An agent that speaks MCP gets the whole engine with the command `aero mcp`.

## If something doesn't work

| What you see | What helps |
|---|---|
| `no cargo` or `no rustc` | Install Rust (step 1) and open a new terminal. |
| `linker ... not found` on Windows | Rust was installed for Visual Studio, which isn't there. `rustup default stable-x86_64-pc-windows-gnu` |
| No window, and words about Vulkan | A newer driver for the graphics card. |
| It is slow on a laptop | `aero-run my-game --gpu fast` uses the stronger of two graphics chips; `--no-rays` leaves out traced light. |
| A game with code doesn't start with `aero-run` | `aero play` builds the code first. |
