# Effects, sixth round: one cloud, not many balls

Read `briefs/COMMON6.md` and `notes/interface.md`. You own `aero-fx`, `aero-ui`, `aero-render/src/{effects,overlay}.rs`, `aero-app/src/interface.rs`. The interface is good now: leave it alone. The lead looked at your effects at full size:

**Somebody before you began this round and was stopped.** Look first at what is there (`git log --oneline -15`, your notes, the files you own) before you believe that a point is open.

1. **Hard steps at the ground.** Still open in the last report: an orange square edge and hard bands like stairs where an explosion's smoke meets the ground. In `v5_fx_1_fixed.png` and `v5_fx_late.png` the smoke ends at the floor in rectangular stairs. It has to fade where it meets anything (depth difference over the size of the puff, in the full depth picture, also for the half-size pass and for its merge), and puffs near the ground should flatten and roll outwards instead of being cut.
2. **Separate balls.** A cloud must read as one body: puffs overlap with noise that is continuous in the world (erode by a world-space noise that both share), lit together (a cheap shared density for shadow from the sun: a small light-space opacity map or a froxel density that the fog already has), silhouettes without circles, and edges without cut-out rims at the horizon. Compare with photographs of a fuel explosion and of a chimney; describe the differences to yourself, then fix the largest one, and repeat at least five times.
3. **Life of an explosion**: flash (one or two frames, with a light), fireball that rolls and cools from white over orange to black, sparks and thrown bits with trails, a shock ring of dust along the ground, a column that rises and drifts with `sky.wind`, embers. All from one `effect name=explosion size=S`, right at 1 m and at 30 m. Also check `blast` (physics) and `effect` together: one event must not draw two explosions.
4. **Cost.** 200 emitters / 200k particles went from 1.18 ms to 2.2 ms at half size. Bring it to 1.2 ms with the new look: fewer and larger puffs where they lie behind others, early out for thin pixels, a quarter-size pass for what is near and large, limits by covered pixels and not by number. Then the worst case that players make: ten explosions within a second, camera inside the smoke: at most 3 ms on the RTX 4050 at 1080p, and say what the integrated GPU needs.
5. **Smoke that is simulated** (`smoke` component, froxels in physics): does it look like the same material as the particles? Same colours, same light. A person who walks through both must leave a visible wake: particles should read the velocity of the air plan (`Library::air`) where there is one, and of moving bodies nearby otherwise.
6. `play press NAME`: done.
7. A line in the skill `.claude/skills/aero-game/SKILL.md` is the lead's job: give the text (at most 40 words) for effects.

Small scenes only, no demo games. Pictures from the real running game (`scripts/try.sh`), looked at in full size with `scripts/closer.py`.

The simulated smoke changed since your last round: its pressure is solved on two sizes of cells (`air_press.comp`, `air_wide.comp`), and steps are merged when pictures come slowly. Fog and clouds are the lead's.
