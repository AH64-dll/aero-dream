# Aero Dream Studio

Run **Open Aero Studio.cmd** on this Windows computer. The app uses Debian under WSL with Tk and a local Rust process. Keep the launchers and their companion files together. The Windows copy is usable without mounting the Acer drive.

## First edit

1. Studio opens at tick 560 in Lullaby. The route timeline runs at 60 ticks per second. Select a room, an event or a tick to change the view.
2. Select **bell**, set **Z** to **-2700**, and choose **Check placement**. Read the replay result before applying. The mint circle shows interaction range. The gold outline shows where the Scientist can aim.
3. Choose **Compare** to see the previous and current camera images at the same input tick. Choose **Play here** to control the game from this moment. Escape closes the playtest. It has no access to player progress slots through the game interface.
4. Try adjusting **Slam warning** from 70 to 55. The editor reports the first event difference. **Verify route** checks that the stored input still reaches all three openings and earns one stamp.
5. **Undo** and **Redo** also work after reopening Studio. Applied revisions are automatically stored in **Studio Projects/First Room**. Reopen that folder with **Open project**, or select an empty folder to start a new project. **Export rules** creates a new JSON file.

The map supports placement of toys, valves, memories and beacons. Other geometry is fixed. An unchecked **Require one stamp** permits experimental edits that break the recorded route. A failed replay does not establish that the room is impossible. Camera views replay the same controls, so an edit can change where the player stands.

## Play and recovery

**Play Aero Dream.cmd** runs the six-room game with persistent settings and progress. Use WASD to move, Q and E to turn, F to interact, C to jump, V to dive, Shift to dash, Ctrl to slide, R to tune, Tab to swap, J or Space to strike, and Enter to retry.

Press P to pause, F to save, Tab for options or P to resume. Inside options use Q and E to browse, F and J to change a setting, Tab to apply and P to cancel. The gamepad equivalents are Start, Y, Back, LB and RB, and X. Press Escape to save and exit. If saving fails, the game waits for you to restore access or free space. F retries.

**Recover Aero Dream.cmd** lists prior generations in **Saves**. Selecting an earlier valid generation preserves the existing files. When testing a new build, keep a backup of this folder. Exact replay files are build-specific.

## Source

The working Git repository is at `/mnt/acer/engine/development/source` inside Debian. Run **Open Engine Source.ps1** in PowerShell to reopen it. If necessary the script requests Windows elevation for WSL to attach the Acer SA100. Close programs accessing the drive before detaching it. Source builds use the pinned Rust 1.93.0 toolchain from the Fedora volume on E.

## Independent playtest

**Try Lullaby.cmd** starts an alternate encounter without touching player saves. For first-time playtests, keep this guide and the editor away from the participant. The packet starts with ordinary play at the entrance. It does not record anyone. Human playtests, audio and comfort review, long-session testing and independent editor qualification remain pending.
