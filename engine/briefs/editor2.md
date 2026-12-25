# Editor, round two: a picture that moves

Read `briefs/COMMON5.md`, `editor/DESIGN.md` and `crates/aero-live/src/view.rs` first. You own `editor/` only.

The engine now gives other programs moving pictures: the live command `view` answers the path of a file in memory, and
`aero_live::view::Viewer` reads it. `crates/aero-live/examples/watch.rs` uses all of it. Measured: 60 pictures a second,
16 ms from a camera's move to its picture. The viewer's camera is not in the world: never add `editor-cam` again.

1. **Viewport on `Viewer`.** Its own thread: `wish` for each shown frame, `latest`, then hand the pixels to Rune without
   a copy too many. Size follows the panel and the screen's scale. `is_alive` false: ask for a new `view`. Measure
   frames per second and the UI thread's cost per frame, and write both down. PNG `shot` stays only for the Shot button.
2. **Camera.** Right mouse looks and WASD/QE flies (Shift faster, wheel changes speed), middle pans, Alt+left orbits the
   selection, F frames it, numbers 1/3/7 look along the axes, 5 switches flat and perspective. A key goes back to the
   game's camera. Movement is smooth and follows time, not frames.
3. **Picking** with `Viewer::pick`, exact to the pixel. Ctrl adds, drag selects a box. Escape selects nothing.
4. **Gizmos** drawn from `Frame::eyes`, the camera of the very frame that is shown, so that they never swim. Move, turn
   and scale on axes and planes, snapping, in world or own directions. A drag sends at most one `set` for each picture and
   is one step for `undo`.
5. **Less talk.** Now it asks for `ls *` four times a second. Ask `changes` instead, and `ls` only for what changed.
   With 5,000 entities, idle, the editor must cost the game under 0.1 ms per frame.
6. **Play.** A button that gives keyboard and mouse to the game inside the viewport through `play`-like controls if the
   live link has a way; if not, write in your report exactly which command you need.
7. Look at it at 1280×720, 1920×1080 and 2560×1440, with a real game open, and fix what is ugly, cut off or unclear.

Finished means: tested against a running `aero-run --hidden`, pictures of the editor viewed by you, numbers in
`notes/editor.md`, no command that blocks the UI.
