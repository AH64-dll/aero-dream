# Read first, whatever your area

You own one area of a new game engine, for a long time. Work through your whole brief before you stop: design, code, tests, benchmarks, notes. Don't stop to ask or to report a part. When something is unclear, choose what a demanding engine programmer would, and write the choice in your notes.

1. Read `AGENTS.md` and the two skills that it names, then `docs/ENGINE-PLAN.md` sections 4, 8 and 10.
2. In `engine/`: `export CARGO_TARGET_DIR=$PWD/target/AREA AERO_OUT=$PWD/.aero/AREA AERO_SDK=$PWD/.aero/sdk CARGO_BUILD_JOBS=3` with your area's name. Three other agents are building on this machine (12 threads, 22 GB), so don't use more.
3. Create and edit files only in the crates your brief names, plus `engine/notes/AREA.md`. `aero-math` and `aero-jobs` are shared: use them, and note what you need changed instead of changing it. A small missing helper goes in your own crate.
4. Don't run any `git` command that changes something. The orchestrator reviews and commits.
5. Write your own code. You may study published papers and documentation. Don't copy code from other engines or libraries. Test fixtures must be made by your own code or come from tools already on this machine, never downloaded.
6. Go in slices: one small feature with tests, checked by both compilers, then the next. The tree has to compile at the end of each slice.
7. Look for your own bugs before you finish: random inputs against a slow simple version, damaged files, zero sizes, huge sizes, NaN, thousands of steps. Report what fails honestly.

Your last message: what works, what doesn't, benchmark numbers, and the public interface in under 40 lines.
