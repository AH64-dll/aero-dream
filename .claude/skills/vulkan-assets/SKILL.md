---
name: vulkan-assets
description: Trace static GLB and PNG data from a live Aero world to a validated Vulkan capture.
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
