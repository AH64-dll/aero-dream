# Physics and minds, fourth round

Read `COMMON4.md` first. You own `aero-physics`, `aero-physics2d`, `aero-mech`, `aero-mech2d`, `aero-nav`, `aero-minds`. The orchestrator has changed much in `aero-physics` and `aero-mech` since: exact contacts of hulls (`solids.rs`), breaking (`pieces.rs`, `stress.rs`, `rubble.rs`), water, a search tree fitted in one go, parallel pair merging, and ball joints solved in parallel (`joint_ball.rs`: 1000 awake ragdolls went from 51 to 7 ms and now come to rest). Read `git log --stat -8` and those files before you start. `Body.half` is in metres.

The aim: **very many things flying around at once, in a real way, in few milliseconds.** `cargo run --release -p aero-mech --example collapse 40` is your measure: 40 houses, 80 blasts, about 15,000 moving pieces, about 12 ms a tick on average and up to 45 at worst. Bring the average under 7 and the worst under 16 with the same or better look and stability.

**A. Speed for big scenes.** Measure first. Ideas, use what measures well: contacts that are reused while two things barely move against each other (the exact hull test dominates in blast ticks); a cheaper test for far, small or fast pieces; broad phase that only looks at what moved; no work at all for the thousands that sleep (per-body loops over everything, `0..n`, are still in the step); spreading the cost of a blast over the ticks of its shock wave; pieces that fell out of the world stop to exist; a limit for loose pieces where the least visible and oldest crumble to dust first (an event tells the effects). Same bits on any number of threads, always.

**B. The other joints.** `joint_solve.rs` is still one joint after another. Hinges, sliders, distance, rope and wheels deserve what the ball joint got. Chains of 100 links and bridges stay together under load. In 2D as well, and there the pull of a joint is added up as the sum of |x| and |y|, which breaks diagonal joints too early.

**C. Things that break.** Today only boxes can be `breakable`. Make it work for any closed model: cells cut by its real surface, in the background or cooked, under 30 ms for 5,000 triangles, watertight pieces, inside faces marked for another material. Wood splinters along its grain, glass cracks from where it was hit, metal bends before it tears. Pieces break again when they hit hard. Things that stand on what broke fall. A building of 30 walls falls storey by storey, not all at once: look at it tick by tick.

**D. Characters.** A walker pushes loose things by its own strength and mass, isn't shot away by them, is pushed by blasts, and turns into a ragdoll that keeps its speed (`ragdoll` on an entity with a skeleton: give `aero-render` or the app the exact patch for the bones). Stands up again.

**E. `aero-minds`.** It costs 0.1 to 1 ms in nearly empty scenes: find out why, and make it nothing when nobody thinks. The walkable map uses only the boxes around bodies: use real shapes, and follow walls that break and ground that changes, tile by tile in the background.

**F. Tests and notes.** Behaviour, bad input, save and load in the middle of everything, thread counts. Remove slow tests that prove nothing: `aero-mech` takes 5 s under Rust and 12 s under Rattle; bring that under 3 and 6. Update `notes/physics.md` and `notes/minds.md`, which still say things that are no longer true.
