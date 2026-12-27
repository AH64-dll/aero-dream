---
name: vulkan-assets
description: Trace GLB and PNG data from a live Aero world to a validated Vulkan capture, and make a render pass faster by measuring it while the game runs.
---
# Verify a live asset change

Start in engine/. For the internal recovery copy, source ../../env.sh first to locate the validation
layer and its libraries. Give concurrent builds separate target directories.

```bash
export CARGO_TARGET_DIR="$PWD/target/core"
cargo test --offline -p aero-model -p aero-render
cargo build --offline --release -p aero -p aero-run
scripts/check-lamp.sh fast
scripts/check-lamp.sh integrated
```

Each run prints its scratch directory. Inspect .aero/shot-1.png for the teal lamp in front of a
four-tile texture. The player must see the lamp on the first action. After switching the wall
material the frame must change. A missing model and a GLB supplied as a PNG must report errors.
The same process must draw again after the live references are corrected. Check the validation
log after shutdown. These checks cover headless rendering only.

## Where to look when it fails

- Start with the game folder's start.aero. Use shape=signal-lamp.glb on a model and
  image=garden-stack.png on a material. Paths resolve below the game folder.
- In aero-model, bound the full strided range within its buffer view before allocating.
  Check both integer and float sparse accessors. Invalid counts must fail before allocation.
- In aero-render, traverse only the selected scene. Compose matrices in parent-to-child order,
  transform normals with the inverse transpose and reverse winding under reflection.
- Text handles belong to one world. Use resolved names as cache keys across loads. Only resolve
  active shapes so a failed old path cannot block a corrected scene.
- Release picture targets on failure too. Ensure texture uploads become visible to compute
  shaders before sampling. Cache successful images across frames.
- Record the compiler and device selection. A rustc pass does not establish Rattle parity.

## Check animated models and exposure

Run the following after rebuilding the release tools. The animation check uses Python with
Pillow to measure the rendered silhouettes. The external validator must support Vulkan 1.4.

```bash
"$CARGO_TARGET_DIR/release/aero" shaders --validate
cargo run --offline --release -p gpu-check -- --validate
scripts/check-animation.sh fast
scripts/check-animation.sh integrated
```

- Expect 19 stages in the December 25 tree. The command scans nested shader folders and
  validates cached binaries too. A count of four indicates an older tool that missed render/.
- Drive animation from the fixed tick and save the cursor in the world. Drawing a shot runs
  sixteen rendering passes and must advance the cursor zero times.
- Use the fixture's pulse channel as an independent oracle. At 0.5 seconds, vertices 12 through
  23 rise 0.19 metres while the lower twelve keep their positions. Apply joint world matrices
  times inverse binds. Applying the mesh node again would transform the skinned model twice.
- Interpolate cubic tangents as derivatives scaled by the key interval. Only normalize the
  resulting quaternion. Keep each instance's vertex and cluster data separate in the frame arena.
- Compare captured PNGs within one device after load and replay. An exact world match can still
  hide rendering races. Exposure gets its own dispatch and a compute barrier before tone mapping.
  Cross-device rounding differences are expected.

## Make a pass faster

Shaders reload while a game runs, so measure by cutting things out, not by guessing. Start `aero-run GAME --hidden --no-guard
--gpu integrated --size 960x540`, then `aero live GAME try player -- "play wait 2s"` and `aero live GAME try builder -- perf`.
Change one line of a shader (`if (false)` around a part), measure, put it back, and do the next. Both GPUs, always: what helps
one can hurt the other. A struct in frame.glsl or a push constant belongs to Rust too: rebuild before you start a game again,
or an old program reads new shaders and hangs the GPU.

What this showed, on an RTX 4050 and a Radeon 760M:

- **One kind of ray in a program.** Gathering light took 2.8 ms with a second ray to the sun in it and 0.6 without. What needs
  another ray goes on a list (`known.glsl`), and a second program works the list off (`asked.comp.glsl`): 0.2 ms.
- **One place that follows rays.** Five inlined loops in `lamps.comp` became one loop with a reason for each turn: 3.3 to 2.0 ms on
  the Radeon. Code that nobody runs costs as well, since it takes registers.
- **Remember what the last frames found.** Four of five gathering rays only look up what light arrives where they landed.
- **Share what hardly changes.** Water asks for the light from all sides once for 8x8 pixels, with a probe for each worker.
- **Random numbers from a picture.** One `textureGather` gives all four corners of a noise: land went from 3.5 to 2.1 ms.
- **Skip by weight.** Snow, paths and rock are only worked out where their weight is above 0.
- **Sum along a line in clip space** instead of multiplying each step with a matrix.
