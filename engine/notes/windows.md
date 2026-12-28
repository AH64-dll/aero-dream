# Windows

Date: 2026-12-25. Machine: Ryzen 5 8645HS, RTX 4050 Laptop and Radeon 760M, Windows 11,
`x86_64-pc-windows-gnullvm` with LLVM-MinGW. MSVC wasn't tried.

    cargo build --release -p aero -p aero-run
    target/release/aero.exe do games/embers -- open window

Scripts run in Git Bash. `SDL2.dll` (the official 2.30.11) is found beside the program or in a folder above it.

## What differs from Linux

| Part | Linux | Windows |
|---|---|---|
| Trials of new code | `fork` | the program starts itself again and gets the world through a pipe, about 11 ms |
| Supervised game | `fork`, memfd | starts itself again, inherits a file mapping |
| Children end with the parent | death signal | job object |
| Live link | Unix socket | TCP on this computer only, address and secret in `.aero/live` |
| Sound | ALSA, PipeWire | WASAPI, 13 to 15 ms |
| Script modules | `.so` | `.dll` |

Modules that are linked into the program don't take part in trials on Windows. Those from files do.
A checkout without symbolic links needs `core.symlinks=false`.

## Checks

| Command, from `engine/` | What it shows |
|---|---|
| `python scripts/test.py` | all tests, 30 s. Doc tests: `cargo test --release --workspace --doc` |
| `bash scripts/check-scripts.sh` | broken modules never reach the game, 100,000 movers |
| `python scripts/check-game.py fast` | code swaps, three kinds of crash and a crash loop in a real game |
| `python scripts/check-play.py` | a player finishes the three small games |
| `bash scripts/check-lamp.sh fast`, `check-animation.sh fast` | models, pictures and clips, live |

Each takes `integrated` for the other GPU, and `check-play.py` takes `AERO_GPU=integrated`. The two last ones use Vulkan's
validation layer. It isn't installed here, so they ran with `AERO_VALIDATE=` and **validation is still open on Windows**.

## Open

- The Rune editor (`editor/`) uses `aero_live::connect` now, but nobody has built it on Windows. It asks Rune for `x11`.
- `aero rattle` and `aero sdk` need Linux.
