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

## Since 28 December 2026

- Pads: `pads_windows.rs` reads them through SDL, with shaking.
- The editor builds with Rust 1.99.1 and starts with `aero edit GAME`.
- `aero ship` makes Windows games: the program shows no console, and `SDL2.dll` lies beside it.
- `python scripts/package.py` makes a zip archive and an installer (`tools/aero-setup`), which asks for no administrator.
- A finished game that ends with an error says so in a window, and `crash.txt` beside its saves tells more.
- `scripts/system.sh` holds what differs for the other scripts.

- From Linux: `apt install gcc-mingw-w64-x86-64`, `rustup target add x86_64-pc-windows-gnu`, then
  `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc cargo build --release --target x86_64-pc-windows-gnu -p aero-run`
  makes `aero-run.exe`, which needs only what Windows has (30 December 2026). It was not started on Windows.

## Open

- `aero ship GAME FOLDER windows` makes the Windows game on Linux, beside the one for Linux. It is never started there.
- **Without `vulkan-1.dll` a game doesn't start**, also where the processor paints everything, since the driver shows the
  picture. Windows has that file only with the driver of a graphics card (Intel, AMD, NVIDIA since about 2016). Needed for all
  others: a way to show the picture without Vulkan (GDI), or Mesa's lavapipe beside the game.
- Scripts are compiled for processors with AVX2 (Intel since 2013, AMD since 2015).
- On Linux a player needs `libvulkan.so.1`, a driver (Mesa has one for computers without a card), and a C library as new as
  that of the computer that built the engine: 2.39 for one built here (`readelf -V`). The engine's own Linux download is compiled
  on an older system for that reason.

- `aero rattle` and `aero sdk` need Linux.
- Vulkan's validation layer isn't installed here.
