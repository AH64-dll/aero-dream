---
name: rattle-rust
description: Write Rust that both rustc 1.93 and the Rattle compiler accept, with the same results and good speed. Use before writing or fixing any code in engine/crates or engine/apps, or when `aero rattle` refuses code that cargo accepts.
---
# Rust that Rattle accepts

Engine code is ordinary `.rs`. Rattle compiles it too, in its Rust dialect. You don't need contracts, proofs or `.rt` files.

**Check often:** `cargo aero check CRATE` runs the crate's `#[test]`s under rustc, then under Rattle. A warm run takes under a second, so run it after each small step. Never write a thousand lines before the first check.

## Not available
| Missing | Use |
|---|---|
| crates.io, build scripts, procedural macros | our own crates, `macro_rules!` |
| `static mut`, `union`, `repr(packed)`, `asm!`, `core::arch`, `include_bytes!`, 128-bit enum `repr` | owned state, byte buffers, `aero_math::wide`, files read at run time |
| unwinding (`catch_unwind`), starting processes | return `Result`. A panic ends the process |
| rarer std methods | write the few lines yourself |
| `str`, `[T]`, `dyn Trait` as a bare type argument in your own generics | `&[T]`, `Box<dyn Trait>` |
| crates that depend on each other in a circle | a third crate |

## Same results from both compilers
- `sin cos tan atan2 acos exp ln powf` come from `aero_math`, never from `f32` methods. `sqrt abs floor ceil round trunc` are safe.
- No `mul_add`. No dependence on `HashMap` order: sort, or use `BTreeMap` or a `Vec`.
- Work done in parallel writes only its own part. Combine the parts in index order.

## Speed
- Generic code is compiled once and gets its types at run time, unless the optimizer specializes it. Use concrete types in hot loops, and no `dyn` call per element.
- Hot data lives in separate arrays (`x: Vec<f32>, y: Vec<f32>`), worked on eight at a time with `aero_math::F32x8`.
- Slice once before a loop (`let a = &a[..n];`) so that bounds checks disappear.
- No allocation per frame or tick: keep `Vec`s and `clear()` them.
- Loop over cores with `aero_jobs::Pool`. One piece should take 20 microseconds or more.
- To fill lists on all cores: `slices` for one list, `parts` for several at once (`Times(4, &mut bytes)` for four elements per step), `spans` for parts of uneven length. No raw pointers: safe code built on these is proved memory safe by itself (`rattle-proofs`). Put `#[inline]` on small functions called in the loop, and measure.
- Lists of numbers as bytes and back: `aero_math::put_all` and `take_all`.

## Robust
- Files, network and script data are hostile: check every length and offset, use `get`, `checked_add` and size limits, and return an error that says what was wrong and where. No input may panic, hang or allocate without a limit.
- Overflow panics in development builds. Say `wrapping_` where wrapping is meant. `rustc --release` wraps silently, so only the Rattle build shows such a mistake: hashes and seeds need `wrapping_mul`.

## When only Rattle refuses
Read the first error. Then try, in this order: give the type explicitly, replace a long iterator chain by a loop, split a closure into a function, replace a rare std method. Write what you learned in `engine/notes/AREA.md` as `symptom -> fix`.

| Refused | Write |
|---|---|
| `size_of_val(slice)` | `slice.len() * size_of::<T>()` |
| `f as *const c_void` for a function `f` | `unsafe { transmute::<extern "C" fn(..), *const c_void>(f) }` |
| `#[link(..)]` | `#[cfg_attr(not(feature = "rattle"), link(name = "x"))]`, and `link = ["x"]` in the manifest |
| `extern "C" { .. }` | `unsafe extern "C" { .. }` |
| `std::env::set_var` | call `setenv` from C, before any thread starts |
| `include_str!` outside of the crate's folder | a symlink inside it |
| `env!("CARGO_MANIFEST_DIR")` | `option_env!`, or look upwards from `current_exe()` |
| `Error::last_os_error()` | read C's `errno`, or say what was tried |
| `.copied()` on an `Option` | `.map(\|x\| *x)` |
| `Box::leak(b)` | `std::mem::forget(list)` after `list.as_ptr()` |
| `T: 'static` where `Any` is used (`downcast_ref::<T>()`) | `T: std::any::Any` |
| `pointer.write_volatile(x)` | `std::ptr::write_volatile(pointer, x)` |

## Data for shaders
- Send arrays, or structs with `repr(C)`. Rattle orders tuples differently from rustc, so a tuple arrives scrambled.
- In a `buffer_reference` block, `X at[]` where `X` is itself such a block is an array of pointers. It hangs the GPU. Point at a struct.
- `mat4 at[]` in a scalar block has the wrong stride on AMD. Use a struct of four `vec4`.
