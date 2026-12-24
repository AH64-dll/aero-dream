> **Since the handoff:** this folder is now a Git repository whose first commit is the untouched package, so `PACKAGE-SHA256.txt` describes that commit. The source also builds with the native Rattle compiler, and [live/README.md](live/README.md) covers editing the game while it runs.

# What's in this handoff

This is the R8/B17 Linux compatibility engine with the later recoverable, already-authored changes integrated. The goal is to leave a runnable and editable starting point, **not** to start another art iteration. Nothing was pushed to GitHub.

| Location | Content in this copy |
|---|---|
| Station | Turf already in R8, B47 actor patch applied (cat reaching vending control), and the saved portal-shadow sunlight setup. |
| Atrium | G27 ringed bridge with the matched collision mesh and crossing/return replay inputs. Water and koi use the engine. |
| Aquarium | R7 sculpted overhead cove, local lighting, baked light visibility, and the saved B47 dolphin patch. |
| Rooftop | B47 reclining Shiba, yawn rig and placed water bowl. |
| Coast | T8m rooted shelter oak, ground shading and walkable earth triangles. |

### Where to edit

- `source/rattle-port/`: engine, renderer, resource and simulation code. `source/explorer/`: grounded player and collision builder. See [source/build instructions](SOURCE-AND-CREDITS.md). The frozen R8 runtime bytes are deliberately retained: the later handoff changes are authored data and offline builders, not new runtime ABI. The binaries are not native Rattle and were not recompiled for this package.
- `scenes/01.json`…`05.json`: definitive editable combined scenes; `scenes/water-study.aero`: common catalog. Scene meshes, lights, keyframes and surface maps are editable data, not embedded reference frames.
- `authoring/`: the checkpoint authoring sources and relevant credits. `baseline/` contains historical recipes; some expect the original author's local input and are *not* turnkey or required to launch. Render/play the shipped scenes directly. Later stage sources are organized by component. `tools/lightbake/` holds the R8 bakers. The restored R7 bake matched its archived sky percentile controls; two local-light cell counts differed slightly from the old private bake. No later unsaved R11+ binaries or unrecovered in-progress experiments are claimed here.
- `walk/`: hash-bound collision files. If you edit any scene, generate *new* sidecars in a fresh directory. Generate first using `python3 source/explorer/make_walks.py --scenes scenes --catalog scenes/water-study.aero --out new-walk`; for the G27 atrium, **replace that generated 02.walk** with the correct specialized result using `python3 authoring/geometry-G27/bridge_walk.py scenes/02.json source/explorer/make_walks.py scenes/water-study.aero new-walk/02.walk new-walk/bridge.input new-walk/bridge-qa.json`. Inspect before replacing the real sidecars. The coast generator includes the rooted trunk and earthen path patch.
- `verification/handoff/`: check results for the actual final files. `verification/R8/`: historical evidence, not substituted for final checks. `PACKAGE-SHA256.txt` hashes everything except itself; run `sha256sum -c PACKAGE-SHA256.txt` from this directory.

### Scope

Linux x86-64 with SDL2, EGL/OpenGL, libcrypto 3 and zlib. Offscreen compatibility checks do not certify physical display/input, performance on your Victus, Windows, native Rattle, or final visual fidelity. The downloadable engine is the handoff; no new film or fresh round of enhancements was requested. No frames or soundtrack from the source video are in the project.

**Final combined files checked:** all five locations produced a real 568×568 Studio frame at frame 31, plus a separate 256×256 Explore capture after a 60-tick grounded replay. Both binary hashes match the R8 release. This is a smoke check, not an exhaustive test.
