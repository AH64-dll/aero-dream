# Engine recovery, 25 December 2026

Work in the internal checkout at `/home/amrhares/engine-work/aero-dream`. The external volume still
returned an I/O error. The internal repository has its own history. Its rescue branch and any bundles
on the same disk share a failure risk.

## Verified in this checkout

From engine/, run `. ../../env.sh` and `export CARGO_TARGET_DIR=$PWD/target/core`.
The command `cargo test --offline --workspace --no-fail-fast` passed 231 tests including doctests,
with zero ignored. The release app and live client built. Both GPU preferences passed
[scripts/check-lamp.sh](../engine/scripts/check-lamp.sh) with empty validation logs.
See [the asset skill](../.claude/skills/vulkan-assets/SKILL.md) for reproduction.

The lamp and texture came from the handoff's resources/fixtures/content/src/sceneart directory.
The lamp has 24 vertices and 36 triangles. Static geometry uses the selected glTF scene, embedded
buffers and the entity material. The test supplies the material explicitly. Skinning, clip playback,
per-primitive material import, external buffers and automatic reloading of successful imports at
the same path remain open. Import failures can interrupt drawing until the reference is corrected.

## Gates still requiring evidence

- The compiled Rattle SDK is missing. The internal toolchain archive contains source and cache.
  Repeat the dual-compiler suite and live Wayland shader swap on both devices when available.
- Reproduce the full campaign through the player role, the token benchmark and the five original
  scene comparisons. The small lamp and drop fixtures cannot establish those results.
- Recover missing animation, audio, font and shape modules from the incomplete copies or rebuild them.
  Verify the integrated physics and animation targets, UI and cinematic, lighting and streaming,
  three test games, Rune editor and replacement of borrowed components against ENGINE-PLAN.md.
- Keep the interrupted physics changes in the separate comparison directory until they pass the
  unchanged determinism and stability tests. The working tree uses the restored solver.
- The first real game remains a decision with the user.
