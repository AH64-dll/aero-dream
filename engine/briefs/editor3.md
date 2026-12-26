# Editor, third round: everything the engine can do now

Read `briefs/COMMON6.md`, `notes/editor.md`, `.claude/skills/aero-game/SKILL.md` (what a game can have). You own `engine/editor`. It has its own workspace and depends on Rune; the sources are in the cargo cache, work offline. Target folder `target/editor`, stay below 3 GB, delete it at the end.

Much has been added to the engine since your last round, and nobody has opened the editor since. First let it build and run against today's `aero-run`, and take a picture at 1920x1080 of the scenes `materials`, `town`, `hills` and `street`. Repair what broke.

Then, most useful first:
1. **Play in the editor**, really: one key starts and stops, the world goes back to what it was before, the mouse is caught, keys and mouse go to the game at every frame without delay (the `view` link carries input; if it doesn't, write the exact patch for `aero-live/src/view.rs`), Escape frees the mouse, sound plays.
2. **Land**: brushes for `ground raise|lower|flat|road|paint` in the picture, with size, strength and a ring that lies on the land; undo for a whole stroke.
3. **Making things**: a palette with everything ready-made (shapes, people with their words, furniture, lamps, water, smoke, fire, explosion, sounds, creatures), that one drags into the picture; it stands on what is below. Files dropped onto the window are copied into the game and appear.
4. **Material and light**: a ball that shows the material while one changes it, looks as pictures to choose from, hour of day, weather (rain, snow, clouds) as sliders at the top.
5. **Tree of things**: search, folders by parent, several at once, copy, paste, hide, lock, rename; prefabs (`groups`).
6. **What happens**: `perf` as a graph over time with the costliest parts, warnings and errors of the game in one list; a click on an entity's name selects it.
7. **Agents beside you.** Several agents may edit the same game. Show who changed what in the last minutes, and what somebody has claimed.
8. **Looks**: compare with the best editors. Calm colours, one accent, clear type, icons that one understands, even distances, no text cut off at 1280x720 and at 150 %.

Everything goes through the live link, as agents do it. If a command is missing there, write down the exact patch and carry on. Test with pictures of the running editor (`--snap`), and look at each at full size.
