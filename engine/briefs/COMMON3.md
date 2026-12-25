# Third round: read first

`COMMON2.md` still holds, with these changes.

1. Today the tree passes 377 tests. It must still pass at the end: finish with `cargo test --offline --workspace`, and look at failures outside your crates too. If they come from somebody else's unfinished work, say so and leave them.
2. The disk has 9 GB left in all. Use your own `CARGO_TARGET_DIR=$PWD/target/AREA`, stay under 1.5 GB unless your brief says otherwise, and delete it at the end.
3. Up to four agents and the orchestrator work here at once. Edit only what your brief names. To need a change elsewhere, write it in your report, with the exact patch.
4. Never loosen a test to make it pass. If a test is wrong, explain why in your report.
5. New components for the world go into your own crate with the `component!` macro from `aero-script`, not into `aero-script` itself.
6. A part that games use is a `System` (`crates/aero-game/src/game.rs`): `step(&mut World, &Pool, dt)`, with `save` and `load`, the same bits from the same input, and nearly no cost when nothing changed. `crates/aero-mech` is the example to follow.
7. Look at every picture you make, with your image reading tool, before you say that it is good.
