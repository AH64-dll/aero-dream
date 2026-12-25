# Engine recovery, 25 December 2026

Work in the internal checkout at `/home/amrhares/engine-work/aero-dream`. The external volume still
returned an I/O error. The internal repository has its own history. Its rescue branch and any bundles
on the same disk share a failure risk.

## Verified in this checkout

From engine/, run `. ../../env.sh` and `export CARGO_TARGET_DIR=$PWD/target/core`.
The command `cargo test --offline --workspace --no-fail-fast` passed 377 tests including doctests,
with zero ignored. The release app and live client built. Both GPU preferences passed
[scripts/check-lamp.sh](../engine/scripts/check-lamp.sh) with empty validation logs.
See [the asset skill](../.claude/skills/vulkan-assets/SKILL.md) for reproduction.

The lamp and texture came from the handoff's resources/fixtures/content/src/sceneart directory.
The lamp has 24 vertices and 36 triangles. Geometry uses the selected glTF scene, embedded
buffers and the entity material. The test supplies the material explicitly. Per-primitive material import, external buffers and automatic reloading of successful imports at
the same path remain open. Import failures can interrupt drawing until the reference is corrected.

## Animation and shader checks

The model importer and renderer sample translation, scale, rotation and morph channels, including
step, linear and cubic keys. CPU skinning uses four joint influences per vertex. The app advances
the animator during simulation, including headless replay. Both device preferences passed
[check-animation.sh](../engine/scripts/check-animation.sh) with empty validation logs. The 30-tick
replay reproduced the world and the captured PNG on each device. Two instances sharing the
lamp mesh moved independently by 25 pixels at 640 by 360. A missing clip was corrected live.

The build tool compiled 19 stages with aero-shader. External SPIR-V validation passed both cold
and warm runs. The compute, mesh draw and resource churn checks passed on the RTX 4050, Radeon
760M and llvmpipe with zero Vulkan validation messages.

The current animated path uses the original triangle topology with updated cluster bounds.
The recovered aero-anim library passed its debug and release tests. See the
[animation measurements](../engine/notes/animation.md) for timing, error and fixture corrections.
The GLB player passed timed crossfades, reversals and queued replay on both GPU preferences.
Compressed playback, IK and ragdoll integration remain open.
Per-vertex motion vectors remain open.

## World and script checks

The [supervisor measurements](../engine/notes/supervisor.md) cover a live field insertion
on 100,000 entities, rejection of five broken modules and rollback after a delayed crash.
The supervised world lost two ticks. Guarded p95 is 0.79 to 0.87 ms, below the 1 ms target; the first
guarded tick takes 4 to 5 ms and single ticks reach 2 ms.

## Windows and the small games

The engine builds, plays and recovers from crashes on Windows. See [the notes](../engine/notes/windows.md).
The third small game, the 2.5D side-scroller `games/embers`, exists now. `python scripts/check-play.py` finishes
the arena, the platformer and the side-scroller through the player role on both GPUs, which is the gate of step 7
apart from streaming. 5,000 falling boxes take 4.9 ms a tick on 6 threads and 4,992 of them sleep after 4 s.
The interlocked pile takes 22 ms, over the 16.7 ms of a tick.

## Content without files

Shapes, land, materials, tile maps, real fonts, timelines, menus, level parts, music, cloth, ropes and ragdolls are
connected to components. See [the notes](../engine/notes/content.md) for what is still open there.

## Gates still requiring evidence

- The compiled Rattle SDK is missing. The internal toolchain archive contains source and cache.
  Repeat the dual-compiler suite and live Wayland shader swap on both devices when available.
- Reproduce the full campaign through the player role, the token benchmark and the five original
  scene comparisons. The small lamp and drop fixtures cannot establish those results.
- Recover missing audio, font and shape modules from the incomplete copies or rebuild them.
  Verify the integrated physics and animation targets, UI and cinematic, lighting and streaming,
  Rune editor and replacement of borrowed components against ENGINE-PLAN.md.
- The first real game remains a decision with the user.
