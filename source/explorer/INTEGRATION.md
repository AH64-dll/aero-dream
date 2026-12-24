# Grounded Explore player (Linux x86-64 compatibility path)

**Package-builder shortcut**: on a setup with the existing Rust/toolchain env loaded, run
`./install-explore.sh SOURCE_ROOT COMPAT_BUILD STAGED_RELEASE_ROOT`. This checks the frozen manifest, links the matching player, generates walk sidecars against the *actual final* scene bytes/catalog, replays a movement probe on all five, then installs the sibling executable, sidecars and launcher. It does not invoke the graphical app or overwrite its engine/manifest/resources. The release must use scenes/01.json … 05.json and scenes/water-study.aero.
This is a sibling executable rendering the same editable Aero Dream documents through the real engine. Add `aero_explore/` to the corresponding Rattle source tree if distributing source. Against an existing matching Linux compatibility build, run:

    python build-explore.py /path/to/source-root /path/to/compat-build /tmp/standalone-walk
    cp /tmp/standalone-walk/aero_explore /path/to/release/

The latter directory must hold the *same* `aero-release.json` and resources/ as the corresponding regular executable. The script reads the renderer configuration directly from that branch's real scene host and links its compiled rlibs. It does not modify campaign or renderer sources. Never install a different build's resources/schemas over these. No native Rattle or physical GPU claim.

**After all changes to scene files**, generate the five walk assets:

    python make_walks.py --scenes /path/to/final/scenes --catalog /path/to/water-study.aero --out /path/to/final/walk
    ./aero_explore --explore scenes/01.json --walk walk/01.walk --catalog scenes/water-study.aero

W/A/S/D move; Q/E turn; up/down look; Home resets pitch; Escape exits. The local SDL window uses the existing EGL/graphics pipeline. `--size 360` is useful on a software renderer. This does not install a platform driver.

**Evidence and reproducibility**: `--replay qa/walk.input` applies recorded axes at 60 simulated ticks/second; `--capture NEW.ppm` captures the actual final view without overwriting. `--show-replay` also presents the final frame through SDL. All five scenes were validated for grounded walking, sidecar–scene/content digest binding, still/moved rendered pixels, repeated inputs, and edge rejection. Physical keyboards/displays, hardware speed, native Rattle, Windows and gameplay are not established. A private SDL-dummy virtual-input build used real focus, W/E/Up and Escape events, then real window poll/presentation/rendering. Probe fixture is not linked into production.

**Navigation scope**: static authored triangles come from select identified scene meshes. Engine collision evaluates actual triangle heights, step/slope thresholds, player footprint and opt-in wall/obstacle envelopes. It intentionally blocks unmapped space/water; it does not give all decorative geometry dynamic collision or make a flythrough into gameplay. Selected routes: station west bank; atrium bridge; dry aquarium porcelain corridor; rooftop grass/bridge; coastal headland. No jumping/swimming, rigid-body character, doors or room interactions.

The text .walk format can be extended by an author with more named spawns, walk triangles or world-space obstacle bounds. Unknown options, malformed input, ungrounded spawns, digest mismatch, and non-empty output collisions fail closed. The generator is intentionally shot-specific, not a universal auto-navigation criterion.
Optional: copy `explore.sh` into the release root, chmod +x, then `./explore.sh rooftop`. It launches the true grounded player on the same scenes; no services, installs, elevated permissions or network calls.

The player preserves the imported scene FOV, up and far clipping plane on replacing only eye/target; independent 85 vs 160m beacons under 120/300m draw distance verified this in real captured frames.
