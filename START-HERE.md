# Aero Dream Engine · Linux handoff · 24 December 2026

**Start here:** Extract the *whole* folder. Run `./Explore.sh station` in a terminal from that folder. Use `atrium`, `aquarium`, `rooftop`, or `coast` for the other places. If needed, `chmod +x Explore.sh Render.sh aero_explore aero_lab_graphical`. This package starts offline and does not replace another build. Press Escape to exit.

**Continue development:** the two Linux executables, full editable engine source and five editable 3D scenes are here together. See [CONTINUE-HERE.md](CONTINUE-HERE.md) for precisely which changes were recovered, how to extend the engine, and the validation boundary. This is the latest recoverable integrated checkpoint, not a claim that the 12.5-second reference was matched. There is no supplied final film.

**Walk:** open a terminal here and run `./Explore.sh station`. Other locations: `atrium`, `aquarium`, `rooftop`, `coast`. Walk with W/A/S/D, turn with Q/E, look with the arrow keys, reset pitch with Home, quit with Escape. Each place has a bounded walkable region, not a whole action game. The fixed movie camera and walking camera are separate. Keep the two executables in the folder next to the release JSON and resources. On a filesystem that stripped permissions, do `chmod +x Explore.sh Render.sh aero_lab_graphical aero_explore` first.

**No display?** On a Linux host with Mesa EGL, try:
```sh
LIBGL_ALWAYS_SOFTWARE=1 AERO_EGL=surfaceless ./Explore.sh coast --replay examples/walk.input --size 360 --capture /tmp/aero-coast-new.ppm
```
Choose a previously unused capture path. It writes a real PPM image; no screen recording or original video is needed.

**Render the five fixed shots:** `./Render.sh /path/to/new-movie-folder`. Requires Python 3 and FFmpeg/ffprobe with H.264/AAC; set aside 1.2 GB and several minutes or more. Generates 300 unique engine frame requests at 1080×1080/24 fps, plus per-frame receipts. Some adjacent pixels may repeat intentionally. The 12.5-second film uses a newly mixed ambience. For one faster frame: `python3 tools/capture.py ./aero_lab_graphical scenes /tmp/aero-still --shots 2 --frames 31`.

**Platforms:** engine playback/rendering here was verified on Linux using Mesa software GL. Requires 64-bit glibc Linux, SDL2, EGL/OpenGL, libcrypto.so.3 and zlib. A graphical session is needed for a real interactive window. Synthetic SDL keyboard events, grounded replay and offscreen frames were checked; a physical keyboard/display, Windows, native Rattle and performance on the Victus were not. Sea/pool water has a surface-height model and derived optics, not volumetric fluid simulation.

The editable source, upstream credit and scope details are in SOURCE-AND-CREDITS.md. Authentic footage was used as a target only; faithful framing and successful physics do not imply pixel identity.
