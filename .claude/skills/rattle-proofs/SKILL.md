---
name: rattle-proofs
description: Prove with Rattle that a small, risky engine function is correct (file and save readers, memory pools, the job queue), or decide whether a proof is worth it. Use when somebody asks for proofs, contracts, `requires`/`ensures` or verified code. For ordinary engine code use rattle-rust.
---
# Proofs with Rattle

A test tries some inputs. A proof covers all of them. **21 of 35 crates are proved memory safe as they are**, and `RESULTS.md` says where the others are refused. That code gives right answers isn't proved anywhere.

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
```
bash .claude/skills/rattle-proofs/prove.sh FOLDER            # 1 to 2 seconds
bash .claude/skills/rattle-proofs/prove.sh FOLDER --trial    # only says what is still open
```
FOLDER holds `src/lib.rt`, and `proofs/Lib.antt` with this one line, which solves simple goals by itself:
```
pub from Rattle.core.specs.Lemmas.Auto use auto as default_tactic
```
1. **Start from `examples/reader`**: the heart of our save reader, proved without a handwritten proof. `examples/window_wrong` has a mistake on purpose and must fail.
2. **Write the promise** in plain words first, and let the user confirm it if it isn't obvious. A proof of the wrong promise is worthless. Then as a contract:
   | Write | It promises |
   |---|---|
   | `#[total]` | no panic, and it ends |
   | `#[never_panics]` | no panic |
   | `requires { P }` | nothing: every proved caller must show `P` |
   | `ensures { Q }` | `Q` holds afterwards; `result` is the return value |
3. **Run it.** An open goal comes with numbers that break it, if there are any: then fix the code or the promise. Otherwise the message shows the lines to put into `proofs/Lib.antt`. Loops need an invariant, and a measure if they must end. Words of your own for contracts go in `specs/Lib.antt`.
4. **Plant mistakes** and see each one refused: a wrong comparison, a missing check, a promise that is a little too strong. If one passes, the promise is too weak.
5. Write the cost and what you learned here, and in `RESULTS.md`.

`#[total]` alone says that a function never crashes. It says nothing about the right answer: that needs `ensures`.

## The whole engine
`python3 .claude/skills/rattle-proofs/audit.py aero-math` proves a crate memory safe without any contract, straight from its `.rs` files. It needs the contracts of the crates below, so write those first with a `+`: `KEEP=1 .. audit.py +aero-math +aero-jobs aero-shape`. All 35 take about 25 minutes, one at a time. Run it for a crate after adding `unsafe` to it.

- Safe Rust passes by itself. Every new `unsafe` block costs a crate its proof, so look for a safe way first, or a helper that has the `unsafe` already.
- Contracts take 80 MB of disk each, and 500 MB before they are compressed. It stops when 900 MB are left. Delete `~/engine-work/proof-out` afterwards.
- A refusal is not a bug. Read the place, and say which it is.

## Contracts aren't Rust
| Refused | Write |
|---|---|
| `∀ e → ..` | `(e : ℕ) → ..` |
| `some e`, `none` | `Some e`, `None` |
| `==`, `&&`, `\|\|`, `<=` | `≡`, `×`, `⊎`, `≤` |
| `f(x, y)` | `f x y` |

Numbers in a contract are mathematical and never overflow. Slices and `Vec`s are lists.

## Tools
- The kit is `~/engine-work/proof-kit` (1.2 GB, not in git): the logic, already checked, and the contracts of the standard library, from the complete toolchain on the DATA drive. `make-kit.sh` makes it again. Never edit it: its checked files would no longer fit.
- `prove.sh` does the steps `theorem` and `typing`. It doesn't make a proved **program**: that needs the step `verdict` and 2 GB more of the library's proofs, and isn't possible for programs that call C, like ours.
- With `--trial`, `--only` or `--unproved-module` the script says "NOT a full proof". Believe it.
- `target/release/aero check CRATE` builds and runs tests with Rattle. It proves nothing.

## Read
In `~/engine-work/proof-kit/docs/`: `docs/GUIDE.md` (start here), `docs/REFERENCE.md`, `docs/BY_HAND.md` (raw pointers), `docs/THREAT_MODEL.md` (what a proof doesn't cover), `antt-primer.md` (the proof language; long, so search it).
