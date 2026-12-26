# Source and assets
Source supplied here is for the custom Aero Dream Engine and five editable scene documents, not a port of the reference creator's private project. The team studied [the 12.5-second reference](https://x.com/lostnlatency/status/2134770833411424267); none of its pictures or audio is rendered back into the scenes. The layouts, meshes, material parameters, animation and renderer changes are reconstructed. The original source project, shaders, camera data and rig files were not supplied. Art fidelity cannot be inferred from a successful build or replay.

**Source layout:** `source/rattle-port` is the complete amended Rattle/Rust-dialect engine source, with its existing contracts and historical port notes. `source/explorer` adds grounded exploration. The runnable Linux binaries are from a Rust **compatibility** projection, not a native Rattle executable or proof. The original repository remains separate. Each `scenes/NN.json` is editable bounded geometry and camera/animation/light data; `water-study.aero` is its shared content catalog. It is sufficient to load or render these frozen scenes without network or upstream assets. If you edit geometry, regenerate/review the relevant walk sidecar rather than disable its identity check.

- [Poly Haven · Kloofendal 48d Partly Cloudy (Pure Sky)](https://polyhaven.com/a/kloofendal_48d_partly_cloudy_puresky), CC0: environment lighting input with authored cloud density, horizon, and motion.
- [ambientCG · LeafSet016](https://ambientcg.com/view?id=LeafSet016), CC0: sampled outlines and pigment for folded volumetric oak leaves; not a billboard photo.
- [Mint · Shiba Inu](https://mint.gg/free-3d-models/shiba-inu-dog) and [sleeping curled cat](https://mint.gg/free-3d-models/sleeping-curled-cat), CC0: model surfaces adapted, rigged and re-posed in the engine. Not the original video's assets. Other animals are modeled and animated in this project unless noted in the accompanying asset list.
- Ambience combines CC0 field recordings by TRP, roisin.gleeson and CHallSmith. File-level credits and licenses are in `licenses/field-recordings.json`. No original reference soundtrack.
- [100STYLE](https://www.ianxmason.com/100style/) by Ian Mason, Sebastian Starke and Taku Komura, CC BY 4.0: how people walk, run, sidestep, stand and sneak. See `engine/motions/NOTICE.md`.
- [CMU Graphics Lab Motion Capture Database](http://mocap.cs.cmu.edu/), free also for commercial projects: how people sprint, vault, climb, leap, swim, duck and roll, and their gestures: sitting, waving, talking, striking, dancing and more. The database was created with funding from NSF EIA-0196217.
- Previous engine dependency notices retained in `licenses/`. These upstream source licenses are distinct from the original reference video.

**Rebuild** on Linux x86-64 with Python 3, system Rust 1.93/Cargo, pkg-config, GCC/ar, development linker files for SDL2, EGL/OpenGL, libcrypto and zlib. From this folder, choose previously unused `$WORK`:
```sh
python3 source/rattle-port/compat.py "$WORK"
(cd "$WORK" && CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo build --offline -p aero_lab_graphical -p release_descriptor)
python3 source/explorer/build-explore.py source/rattle-port "$WORK" "$WORK/explorer"
```
The `aero-release.json` and `resources/` shipped together must stay with the compiled binaries. For a changed source tree use that build's `release_descriptor SHA SOURCE_ROOT TARGET/resources TARGET/aero-release.json` to make a new matching bundle. See `source/explorer/INTEGRATION.md` for walk sidecars. Native Rattle and physical hardware were not tested.
