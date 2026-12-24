# Live editing

Play the game while people and AI agents edit it. Linux only, and it needs the Rattle toolchain (see below).

```sh
live/aero_live.py                  # build, start the game and watch the gameplay code
live/aero_live.py --size 1280x720  # any `adventure` option, except those that write saved progress
```

| Change | How | When it shows |
|---|---|---|
| Rule numbers, positions of valves, memories, toys and beacons | `edit` tool | the next frame, no build |
| Gameplay code in `source/rattle-port/simulation/src` | save the file | about half a second |
| Graphics, sound, on-screen text, new saved fields | restart `aero_live.py` | after a rebuild |

**Agents** connect through the MCP server `live/aero_mcp.py`, which `.mcp.json` registers for this folder. Its tools are `look`, `screenshot`, `edit`, `undo`, `simulate` and `code_result`.

## How it works

- The game owns its state and passes it to a rules module on each tick, so a module can be swapped between any two ticks (`hot_rules`, `hot_module`, `hot_host`).
- A Rattle panic ends its process, so each new module first plays the recorded route and a snapshot of the live game in `hot_trial`. A module that crashes, hangs or returns an impossible state never reaches the game.
- That finds crashes, not bad design. Nothing here is proved: these programs are built with `proved = False`.
- Every edit names the revision that it was based on. If someone else edited first, it is refused.
- Requests are files in `.rattle/live/hot`. The game opens no network port.
- Edits to rules and positions last until the game closes. Code edits are in the source files.
- Only `aero_app_live` can do any of this. `aero_app` doesn't contain it.

## Toolchain

`rattle.py` looks in `../runs/3237c149/A/fresh`, or in `$AERO_RATTLE_TOOLS`. The first build takes some minutes, and everything generated goes in `.rattle/`.

`python3 live/tests/test_live.py` checks the whole link against a real window.
