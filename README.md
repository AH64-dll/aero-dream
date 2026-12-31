# Aero Engine

A small, fast engine for 3D, 2.5D and 2D games that are built and changed **while they run**: by hand in the editor, in Rust, or
by AI agents that get the whole engine as one short text tool.

```
aero new my-game
aero play my-game
aero ship my-game
```

- **Everything is live.** Change the world, the code, a shader or a picture, and the running game has it within a second. A
  mistake never stops it: new code is tried on a copy first.
- **Light that is traced**, on cards that can, with land, forests, water, weather, fog and glass. Cards without ray tracing or
  mesh shaders draw the same games in a simpler way.
- **Houses that break.** Walls carry what is on them and fall when they can't any more. Powers lift, throw, freeze and rewind the
  pieces, and players feel hills, wind, water and ice.
- **People and animals that move by themselves**, from recordings: they walk, climb, swim, sit, ride and drive.
- **Things from words.** `model shape="box 2 1 1 bevel 0.05 mat oak | minus cylinder 0.3 3"` or `shape=chair`, `horse`, `plant live_oak`.
- **Playing together**, menus, sound, saved games, and `ship`, which makes a folder that players just start.
- Written from the bottom up, without other people's libraries. Only windows on Windows and X11 go through SDL2, and only the
  editor's surface is built with Rune.

## Begin

**Windows:** run [AeroEngine-setup.exe](https://github.com/AH64-dll/aero-dream/releases/latest/download/AeroEngine-setup.exe).
It installs the engine without an administrator, and downloads what the computer lacks: Rust for the code of games, Python for the
environment tools, FFmpeg for films. They stay in the engine's folder and go with it. Windows may warn, since the program isn't
signed: *More info*, *Run anyway*.

**Linux:**

```
curl -fsSLO https://github.com/AH64-dll/aero-dream/releases/latest/download/install.sh && bash install.sh
```

Then follow [the guide to your first game](engine/guide/FIRST-GAME.md) (in the download: `docs/FIRST-GAME.md`).
To see what it can do, play `reality` in its folder `games`: a street that you smash, lift, throw, freeze and rewind.

| Needs | |
|---|---|
| System | Windows 10 or 11, or Linux, 64 bits |
| Processor | AVX2 |
| Graphics | Vulkan 1.3. Traced light: from RTX 20, RX 6000 or Radeon 680M on. On Linux games also run without a card, in a plain look that the processor draws |

## Build it yourself

With Rust, in the folder `engine`:

```
cargo build --release -p aero -p aero-run
target/release/aero play games/embers
```

`python scripts/package.py` makes the downloads. `python scripts/test.py` runs all tests.
On Windows it was built with the `gnullvm` toolchain, and `SDL2.dll` lies in the folder. On Linux it links to Vulkan and opens
windows with SDL2: `sudo apt-get install gcc libvulkan-dev libsdl2-2.0-0`, or Fedora's `gcc vulkan-loader-devel SDL2`.

| Folder | |
|---|---|
| `engine/crates` | the engine in 35 parts |
| `engine/editor` | the editor |
| `engine/games` | seven small games and scenes to learn from |
| `engine/guide` | the documents for people who make games |
| `engine/notes` | how each part works, and what is still weak |
| `docs/ENGINE-PLAN.md` | why it is as it is, and where it stands |

Everything outside of `engine` and `docs` is Aero Dream, the older project that the engine came from. See
[START-HERE.md](START-HERE.md) and [SOURCE-AND-CREDITS.md](SOURCE-AND-CREDITS.md).

## Known limits

- It hasn't been tried on real cards without mesh shaders (GTX 10, RX 5000). That way of drawing was tried on newer ones only.
- The plain look for computers without a graphics card leaves out terrain, water, plants of a terrain, cloth and ropes. `reality`
  has no ground there. It needs a Vulkan driver to show its picture. Linux has one (Mesa), Windows has none of its own.
- `aero ship GAME FOLDER windows`, which makes the Windows game on Linux, needs the engine built from source.
- Mac, phones and consoles aren't supported.
- On a small graphics chip, forests and other rich places are drawn with fewer pixels to stay smooth.

## Licence

**There is none yet, so for now nobody else may use, change or pass it on.** Its owner still has to choose one.
The recordings that people move by have their own terms: [engine/motions/NOTICE.md](engine/motions/NOTICE.md). Whoever ships a
game keeps that note with it, which `aero ship` does by itself.
