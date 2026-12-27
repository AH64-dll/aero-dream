---
name: aero-animation
description: Change or verify how people and models move in Aero - recordings (BVH, motion matching), feet on the ground, poses by code, clips of GLB files, IK. Use when working on aero-anim or aero-app's animation.
---
# Aero animation

Run commands from engine/ with the checkout environment loaded. Select the package explicitly
because several crates name their example bench.

```sh
cargo test --offline -p aero-anim
cargo test --release --offline -p aero-anim
cargo run --release --offline -p aero-anim --example bench
```

- Compare a raw clip, packed sample and UniformSoa at endpoints, off-grid times and reverse
  wraps. Poison a reused destination pose first. UniformSoa caches only joint transforms.
  Restore constant and untracked morphs before writing animated channels.
- Allocate three scratch poses and one destination per BlendJob3. Check the returned Result.
  Validate indices and buffer sizes before workers take raw pointers. Compare one and six workers.
- In IK tests derive maximum reach from the actual model-space segment lengths. Verify the
  pose after recomputing model transforms. For skinning under nonuniform scale compare full
  matrix products because decomposed transforms can lose shear.
- Report packed payload bytes separately from dense cache memory. Check skin error on a
  deep chain with correlated rotations. A small angular error can accumulate at the tip.
  Record the machine, worker count and scope of each timing in engine/notes/animation.md.
- Check the live Animator separately with scripts/check-animation.sh fast and integrated
  after building the app and live client. Simulation owns clip time. Verify headless replay
  and two independent entities sharing one model before claiming renderer integration.
- For transition regressions pause clip speed, switch between distinct cursors, then step
  the simulation. Compare PNG bytes at identical scene times. Across different ticks
  compare joint positions or silhouettes because time-dependent shading can change pixels.
  Exercise a draw after the edit and before the next tick to catch single-frame flashes.
- During an interruption, animator.clip is the request and animator.active is the sampled
  destination. Keep sampling active at its own duration until a third request takes over.
  For a reversal swap both times and complement the weight. Compare the pre-tick frames,
  then verify the direction of the first tick and replay through the queued switch.

## People: recordings, not clips

A person with `locomotion` moves by motion matching. The way of a pose, each tick (`anim_eval.rs`, `animation.rs`):
1. `Figure::go` advances in the recording, and every 0.1 s looks for a moment that fits better: feet, hips and the next
   second of the path (`matching.rs`). To stay is favoured (`limit`), else it jitters between equals.
2. `Figure::write` samples it and turns the hips towards the real way. In the air, in moves (`wave`) and with
   `style=code` the pose comes from code instead; `source` in `follow` is a number for where it comes from.
3. `Figure::follow` hides every change of source or moment: the difference to the last two poses fades (half in 0.09 s).
   So never blend by hand between sources. A saved figure is only its last two poses; loading counts as a change.
4. `Figure::stand` fits the legs: longer steps, standing feet held in the world, feet on the ground below them.

- Numbers first, pictures after: `cargo run --release -p aero-anim --example follow_motions motions/neutral.amov neutral`
  prints for 15 ways of going the jumps per second (1 to 3 is good), how much standing feet slide (m/s), the worst jerk and
  the time (3 µs a person). `bench_200_walking_humanoids` in aero-app has the whole step.
- Then a strip: `step 8t; shot 640` many times from the side, put side by side with `magick montage`. One picture never
  shows a fault of movement. Try start, stop, stairs (boxes 0.17 high), sideways, jump, `crouching=1`.
- `motions/cook.sh 100STYLE_FOLDER CMU_FOLDER` makes the engine's own recordings. A game gets a style from `motions/NAME_*.bvh` in its folder
  by itself (names of joints: `FITS` in `motions.rs`; packed into `.aero/cache/motions`).
- A style is the part of a take's name before the first underscore. `moves.amov` has whole moves: `animator clip=roll` plays
  one by name, `agile` (`aero-app/src/agile.rs`) bends them over what is in the way. To add one: find frames with stick
  figures of the BVH from the side, cook `NAME=FILE.bvh:FROM:TO` after `--rises` (it prints distance, height and contacts;
  FROM after TO turns time around; `--in SECONDS` shortens where nothing happens; `--upright PART` takes lean away), name it
  in `shown`, and test it in `it_finds_the_way_over_and_under`. CMU's 2,500 takes are free; their first frame is a T.
- A stroke for swimmers: cook after `--afloat`; `stroke` in `animation.rs` chooses it by speed and `walker.depth`.
- A gesture: cook after `--stays`, with `--loop 0.3` if it goes round, or `NAME=FILE:A:B:C:D` for a way in, a part that goes round
  and a way out. Look at it in rows of people with `rotation=180` (they face the camera): who strikes to the side needs
  `--facing DEGREES` (to its left), the wrong hand `--other-side`. Names of moves with fists: `FISTS` in `anim_eval.rs`.
- A move that doesn't reach is fixed at its place first (`climbs`: the body follows from where the hands hold), and with the
  arms (`reach_out`) only for the last centimetres. Bending limbs over larger errors looks broken.
- Hands on things: `hands.rs`, last of all. In a hand -Y goes along the fingers: a gun is long in Y (`place parent=her joint=hand_r
  position=0.02,-0.3,-0.03`), and `reach left=gun left_at=0,-0.45,0` brings the other hand.
- A blow, a wall, a landing: `Sway` in `sway.rs` (after `follow`, before `stand`). Try `set hero.locomotion.jolt 5,0,0`.
- A person with `ragdoll rises=1` falls out of its pose and gets up by itself. What crosses between animation and physics are
  the 11 large bones (`bodies_of`, `large_of` in aero-app's `physics.rs`).
- 31 bones in the order of `H_*` (`character.rs`), the same as `B_*` in aero-shape and `BodyAnchors::as_array`. Change all
  three together. The first 21 are what recordings move. Poses by code write one trunk and one head; `share_spine` spreads that.
- Recordings of a suit rest in a T with straight bones, ours in an A with bent ones. `LIMBS` says which bones are turned to fit.
  Heads of actors look at the floor: `--look-up`.
- New or teleported cloth hangs `SETTLES` calm ticks before anybody sees it. Arms that touch nothing are spread beside wide
  coats and skirts (`Worn::spread_arms`, from the widths in `bells`).
- Loose cloth (`worn.rs` in aero-anim simulates, `worn.rs` in aero-shape sews): new garment = a `Cut` (surface over `u`, `t`), a net
  size, which limbs it `touches`, `stiff`/`air`/`along`, and a surface in `append_hanging`. Judge it running (`wish 3.5,0,0`, side
  view, 12 ticks apart), standing in wind, and as a ragdoll. A limb shows through: more `MARGIN` or thicker `limbs_of`, not more steps.

## Animals

- Bodies: `aero-shape/src/people/beasts.rs` has one table for each kind (rings along torso, neck, head, legs, in shares of the
  height at the withers); `quadruped.rs` turns them into one surface (`surface_nets`), then paints it. Small things (ears,
  eyelids, a cat's lips) are own fine patches that melt into the coarse skin: never make the whole grid finer for them.
- New kind: a table, a `QuadKind` with colours in `spec.rs`, a `paint` arm, its size in `habits.rs` of aero-live.
- Steps: `aero-anim/src/quadruped.rs`. Walk, trot and gallop follow from speed and leg length, each foot is held on the ground
  below it (`below` comes from rays in `animation.rs`). Look at it as a strip from the side at 1, 4 and 11 m/s, and one jump
  (`set me.walker.jump=4.5`, a speed).
- People: `human.rs` body, `clothes.rs` garments, `hands.rs` one hand made once and mirrored. A garment's box of cells must hold
  all of it: what sticks out is cut off open. Skin under cloth is left out only where all corners of a triangle are covered
  (`SHIRT_SLEEVE`, `COAT_SLEEVE`). The colours of skin vertices are a tint on its picture (nails, knuckles, folds).
- Falling: people have 11 bodies (`aero_physics::Ragdoll::humanoid`), animals 17 (`BeastBuild`, sizes from `Beast::trunks`). `Limbs` in
  `anim_rig.rs` goes from bones to bodies and back; only the first body says where, then every joint is put together again. Legs get
  at least 0.3 of the weight of what they hang on, or their joints stretch. A repair of places must turn bodies too: moved only, a
  heap begins to spin by itself and never sleeps.
- `cargo run --release -p aero-shape --example body_time horse cat` prints how long a body takes (a quarter second) and its triangles
  (under 40,000).

## Crowds

- What bends costs: vertices (only those that its distance needs, `Sight::finest` in `camera.rs`, sorted by `coarse_first` when
  cooked), and structures for rays (they follow their triangles 48 times before they are made anew, `rays.rs`).
- A hundred different people: 5.5 ms on the RTX 4050 at 640x360 and 3.5 ms on the processor for a picture. More than that is a fault.
- Cloth, skin, hair and eyes of the same colour share their pictures. Only a face is its own (4 MB on disk).
