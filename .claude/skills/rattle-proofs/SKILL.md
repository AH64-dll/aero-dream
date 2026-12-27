---
name: rattle-proofs
description: Prove with Rattle that a small, risky engine function is correct (file and save readers, memory pools, the job queue), or decide whether a proof is worth it. Use when somebody asks for proofs, contracts, `requires`/`ensures` or verified code. For ordinary engine code use rattle-rust.
---
# Proofs with Rattle

A test tries some inputs. A proof covers all of them. **Nothing in the engine is proved yet.** What is below comes from Rattle's guide and `rattle --help`, except where it says "tried". Correct it when you learn better.

## First: is it worth it?
Usually not. Feeding damaged input to a reader finds most mistakes for far fewer tokens, so do that first. Prove something only if all of these hold:
- a mistake there crashes games or loses data,
- it is small, a few functions without calls to C,
- it rarely changes,
- the user agreed to the cost.

| Good candidates, in this order | Promise |
|---|---|
| Reader for saves and models | no input reads outside of the data or panics |
| Memory pools | no two live things share memory |
| Job queue | every job runs exactly once |

Never for looks, feel, speed, or anything that talks to Vulkan, Wayland or sound: contracts of C functions are only assumed.

## The catch
- A `.rs` file can't have a contract. Rattle wants a `.rt` file with `#![dialect(Rust)]`, and **rustc can't read contracts**. Our daily build is rustc, so either keep a `.rs` twin (the proof then says nothing about the twin; compare both with the same inputs) or ship that crate as built by Rattle.
- The guide calls Rattle a research preview, not maintained, with known holes. Say "proved with Rattle", never "cannot fail". Memory or stack running out is not covered.

## How
1. **Choose one function** and write its promise in plain words. Let the user confirm it if it isn't obvious: a proof of the wrong promise is worthless.
2. **Write the contract** on the signature. `requires` is what the caller must prove, `ensures` what holds afterwards, `result` is the return value. `#[total]` promises that it ends, `#[never_panics]` that it doesn't panic. From Rattle's README:
   ```
   #[total]
   pub fn at(&self, index: usize) -> &T
       requires { index < length self.now }
       ensures { specs.IsAt self.now index result.now }
   ```
3. **Write the proof** in the crate's `proofs/` folder, and words used by contracts in `specs/`. Both are in AnTT, Rattle's proof language. Rattle generates a record with one field per goal, and the proof fills it. `?` marks an unfinished part, `prove!` a step in between, and the guide closes simple goals with `grind_qf`. Loops need an invariant, and a measure if they must end.
4. **Check** until no `?` and no error is left. `--unproved` skips every proof, so a build with it shows nothing.
5. **Try to break it:** put a mistake into the function. If the check still passes, the promise is too weak.
6. Write the cost and what you learned here and in `engine/notes/`, and correct "Nothing is proved" in `docs/ENGINE-PLAN.md`.

## Tools
The proof steps of `~/engine-work/sdk/rattle` are `logic`, `contracts`, `theorem`, `typing` and `verdict`; `--help` says what each needs. The whole toolchain runs them through Bazel: `bazel run //PACKAGE:NAME.dev` checks again what changed.

**Our sdk copy can't check proofs yet.** Tried on 27 December 2026: `interface` accepts a function with a contract, while `logic` and `contracts` stop with ``this step needs `--logic-hashes` ``. The copy holds no logic library. Look for it in the complete toolchain on the DATA drive (`runs/3237c149…`) or take it from the public repository, at **our** version. Copy, never edit the toolchain, and look at the free space on the home disk first.

`target/release/aero check CRATE` builds and runs tests with Rattle. It proves nothing.

## Read
Under `https://raw.githubusercontent.com/anthropics/rattle/main/`:
- `rattle/docs/GUIDE.md`: start here
- `rattle/docs/REFERENCE.md`, and `rattle/docs/BY_HAND.md` for raw pointers
- `rattle/docs/THREAT_MODEL.md`: what a proof doesn't cover
- `antt/docs/primer.md`: the proof language. Long, so read only the part you need
