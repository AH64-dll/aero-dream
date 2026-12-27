# What Rattle can prove of the engine

27 December 2026, `audit.py`, every crate as it is, no contracts written, tests not included. **Memory safe** means: no input makes it read or write memory that isn't its own, or race on it. It may still panic, and give wrong answers. Only the code as Rattle reads it (feature `rattle`) is covered. The step `verdict` was never done.

| Result | Crates | Lines |
|---|---|---|
| Proved memory safe | math codec font shape model mech2d live net sound ui draw terrain | 52,700 |
| The same without a few files | physics (8 solver files, 4,000 lines), shader (`kept`), anim (`blend`), fx (`pool`), paint (`gen`), app (`setup`) | 64,800, of which 5,200 left out |
| Refused, only at the places named | render, world (1 each), mech, minds (2), game, groups (3), nav (4), jobs (5), cluster, audio (6), assets (7), script (30), physics2d (49) | 58,300 |
| Calls C, so no proof is possible at those calls | gpu, window, speaker, host | 10,100 |

Checked with planted mistakes: a read past the end and a dangling reference in `aero-math` were both refused.

## The places that were refused
- `render/water.rs:98`, `world/bytes.rs:63`, `mech/snapshot.rs:30 100`, `assets/amod*.rs`, `assets/cache.rs:283`, `groups/file.rs:231 234`, `groups/lib.rs:414`: numbers seen as bytes or the other way round. Could be safe code, or one helper.
- `nav/orca.rs:83`, `nav/build.rs:50`, `minds/nav_builder.rs:336`, `cluster/{cut,topology}.rs`, `anim/blend.rs`, `paint/gen.rs`, `fx/pool.rs`, much of physics: a raw pointer, so that `Pool::run` can fill a list on all cores. Nine copies of that pointer type exist. Helpers in `aero-jobs` would leave one place to prove.
- `jobs/lib.rs`, `audio/ring.rs`: locks and atomics. Need proofs by hand.
- `physics2d/joint_par.rs`, `physics` solvers: bodies written through raw pointers. Sound only because groups and colours share no moving body, which is what a proof would have to say.
- `script/game.rs`: rows of tables that the host owns.
- `game/checkpoint.rs`, `game/slots.rs:132`, `app/setup.rs`: calls to C.
- `shader/kept.rs:31`: a static that Rattle can't describe yet.

## Found by reading them
No memory mistake in what was read (jobs, audio, nav, assets, most of cluster, paint, script, mech, groups, render, world; parts of physics and physics2d). Three other things:
1. `nav/build.rs`: a model with a point very far away makes a list of billions of tiles before the limit of 4,096 is looked at: a hang. Check the size first.
2. `jobs/lib.rs`: if a piece panics on the calling thread, `run` leaves while workers still use its closure. Harmless with `panic = "abort"`, as in every release build, but not in debug and test builds.
3. `script/game.rs`: two loops inside each other over the same table can hold the same row twice for writing. Rust forbids that, and nothing stops a script from it.
