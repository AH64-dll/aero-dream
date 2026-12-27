# What Rattle can prove of the engine

27 December 2026, `audit.py`, every crate as it is (the last nine of the first row after they were changed for it), no contracts written, tests not included. **Memory safe** means: no input makes it read or write memory that isn't its own, or race on it. It may still panic, and give wrong answers. Only the code as Rattle reads it (feature `rattle`) is covered. The step `verdict` was never done.

| Result | Crates | Lines |
|---|---|---|
| Proved memory safe | math codec font shape model mech2d live net sound ui draw terrain world nav anim cluster paint fx minds mech render | 106,400 |
| The same without a few files | physics (its solver files), shader (`kept`), app (`setup`) | 45,500 |
| Refused, only at the places named | game, groups (3), jobs (5), audio (6), assets (6), script (30), physics2d (47) | 24,000 |
| Calls C, so no proof is possible at those calls | gpu, window, speaker, host | 10,100 |

A proof takes for granted that the crates below keep their contracts. All that loops on several cores stands on `aero-jobs`, which isn't proved, and mech on physics, which is only partly.

Checked with planted mistakes: a read past the end and a dangling reference in `aero-math` were both refused.

## The places that were refused
- `assets/amod*.rs`, `groups/file.rs:231 234`, `groups/lib.rs:414`: numbers seen as bytes or the other way round. `aero_math::put_all` and `take_all` do that in safe code.
- `jobs/lib.rs:125`: the one raw pointer left for filling lists on all cores. `slices`, `parts` and `spans` stand on it.
- `jobs/lib.rs`, `audio/ring.rs`: locks and atomics. Need proofs by hand.
- `physics2d/joint_par.rs`, `physics` solvers: bodies written through raw pointers. Sound only because groups and colours share no moving body, which is what a proof would have to say.
- `script/game.rs`: rows of tables that the host owns.
- `game/checkpoint.rs`, `game/slots.rs:132`, `app/setup.rs`: calls to C.
- `shader/kept.rs:31`: a static that Rattle can't describe yet.

## Found by reading them
No memory mistake in what was read (jobs, audio, nav, assets, most of cluster, paint, script, mech, groups, render, world; parts of physics and physics2d). Three other things, all put right the same day:
1. `nav/build.rs`: a model with a point very far away made a list of billions of tiles before the limit of 4,096 was looked at: a hang. `minds` could do the same when tiles were seeded.
2. `jobs/lib.rs`: if a piece panicked on the calling thread, `run` left while workers still used its closure. Never in release builds, where a panic ends the program.
3. `script/game.rs`: a script can hold one component twice for writing, and rustc then used a number from before the other write. Components are no longer `Unpin`, which turns that off (`parts::Shared`). Left: a `&` and a `&mut` to the same component given to one function.

## What Rattle can't take
- A constructor or method by name as a closure, such as `.map(AtomicU32::into_inner)`: write `.map(|x| x.into_inner())`.
