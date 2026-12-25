# Interface area notes (`aero-shader`, `aero-ui`, `aero-fx`, `shader-check`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), RTX 4050 Laptop GPU, Linux.
Date: 2026-12-25.

## Status

All three crates and the Vulkan GPU test app compile cleanly with both `rustc` and Rattle with zero warnings:
- `cargo aero check aero-shader aero-ui aero-fx`: **rust 15 passed**, **rattle aero-shader 6 passed**, **rattle aero-ui 3 passed**, **rattle aero-fx 3 passed**.
- `shader-check` (both `cargo run --release -p shader-check` with `VK_LAYER_KHRONOS_validation` and native Rattle binary `.aero/interface/bin/shader-check`): **3 devices verified** (AMD Radeon 760M RADV, NVIDIA GeForce RTX 4050 Laptop GPU, llvmpipe).
- Cross-checked emitted SPIR-V 1.6 against `.aero/borrowed/usr/bin/spirv-val --target-env vulkan1.3` (skipped cleanly when missing or under Rattle).

## Benchmarks (release, 2026-12-25)

| Crate | Scenario | Measured | Budget |
|---|---|---|---|
| `aero-shader` | 491-line compute shader (29,476 words, optimized) | **4.745 ms/compile** (50 runs) | < 5.0 ms |
| `aero-ui` | 10,000-row virtual list + 20 buttons (layout / paint / unchanged) | **8.0 us / 26.9 us / 5.0 ns** | unchanged ≈ 0 |
| `aero-fx` | 100,000 particles w/ gravity, wind, drag, attractor on 6 threads | **0.036–0.052 ms/tick** (200 ticks) | < 1.5 ms |

Note on `aero-shader` optimization wins: initial unoptimized pass hit 447.9 ms due to per-call remap scans in inlining and quadratic DCE/topo-sort loops; batched remap + call-count budget + reverse O(N) DCE with dense `Vec<bool>` + dense constant tables in folding + DFS topo-sort reduced it 94x to 4.745 ms.

## Public interface of `aero_shader` (for renderer integration)

Crate path: `engine/crates/aero-shader` (`aero_shader`). No external dependencies.

```rust
pub enum Stage { Vertex, Fragment, Compute, Task, Mesh }
pub struct Options<'a> {
    pub entry: &'a str,                    // default: "main"
    pub defines: &'a [(&'a str, &'a str)], // default: &[]
    pub optimize: bool,                    // default: true
    pub debug_info: bool,                  // default: true
    pub vulkan_minor: u32,                 // default: 3 (Vulkan 1.3 / SPIR-V 1.6)
}
pub type IncludeFn<'a> = &'a dyn Fn(&str, &str, bool) -> Result<String, String>;
pub fn compile(
    source: &str, name: &str, stage: Stage, opts: &Options<'_>, include: Option<IncludeFn<'_>>,
) -> Result<Output, Diagnostics>;
pub fn compile_simple(source: &str, name: &str, stage: Stage) -> Result<Output, Diagnostics>;
pub fn validate(words: &[u32]) -> Result<(), Vec<String>>;
```

- `Output`: `spirv: Vec<u32>`, `reflect: Reflection`, `warnings: Diagnostics`, `to_bytes(&self) -> Vec<u8>`.
- `Diagnostics`: `items: Vec<Diagnostic>` (`severity`, `file`, `line`, `column`, `source_line`, `message`), `Display` prints caret snippet, `has_errors()`, `is_empty()`, `len()`.
- `Reflection`: `stage`, `entry`, `local_size`, `local_size_spec_ids`, `mesh_output`, `bindings` (sorted by `(set, binding)`), `push_constants`, `spec_constants`, `buffer_refs`, `inputs`, `outputs`, `structs`, `capabilities`, `extensions`.
- `MemLayout`: `Std140`, `Std430`, `Scalar`. `Binding.count == None` indicates an unsized descriptor array.

## Rattle notes (`symptom -> fix`)

- `std::process::Command` unavailable (`nothing named Command is in scope`) -> gate external `spirv-val` calls with `#[cfg(not(feature = "rattle"))]`.
- `extern "C" { ... }` rejected (`what an extern "C" block declares is assumed, so it must be unsafe`) -> wrap in a `macro_rules!` emitting `unsafe extern "C"` under `feature = "rattle"` and `#[link(name = "vulkan")] extern "C"` under Cargo.

## Key bugs found & fixed during verification

- `OpFunctionCall` always requires `ResultType` (`%void`) and `ResultId`, even for `void` functions.
- SPIR-V 1.4+ requires all statically referenced module globals (Uniform, StorageBuffer, PushConstant, Input, Output, etc.) in `OpEntryPoint`'s interface list.
- `OpName`/`OpDecorate` emitted for IDs removed by `mem2reg`/DCE failed `spirv-val`; `encode.rs` now filters by live defined IDs.
- `PhysicalStorageBuffer` forward pointer target emitted out of order in `encode.rs`; moved forward-pointer `OpTypePointer` definitions after DFS topological emission.
- Structured `while` blocks emitted body before dominator check block; `encode.rs` now orders blocks in RPO.
- Copying a `std430` struct from an SSBO into an undecorated local `Function` variable mismatched SPIR-V type IDs; added `adapt_composite_type` field-by-field rebuild on store/init.
- Assigning to a swizzled LHS (`p.misc.y = scalar`) splatted the RHS to `vec4` instead of using the swizzled target type; fixed `emit_assign` to unwrap `lhs.swizzle`.
- `aero-ui` center-to-center focus navigation skipped a wider widget directly below a narrower one; upgraded `move_focus` to box-edge cross-gap distance with wrap-around fallback.

## Honest limitations / not yet implemented

- `aero-shader`:
  - Uses `GLSL450` memory model instead of `Vulkan` memory model (works without requiring `vulkanMemoryModel` device feature).
  - Optimizer runs inlining (single-block helpers, call-count <= 16), dominator `mem2reg`, 32-bit scalar/bool constant folding, block-local CSE, trivial-phi removal, and reverse-pass DCE. Multi-block inlining, cross-block GVN, and vector constant folding are not implemented.
  - `unsized_array.length()` returns a compile error (requires parent block `OpArrayLength` lowering).
  - CPU interpreter (`aero_shader::interp`) covers compute buffers, push constants, `Workgroup` shared memory, `PhysicalStorageBuffer`, loops/branches/switches/`OpPhi`, `inout` calls, structs, vectors/matrices, atomics, and core `GLSL.std.450`; it does not execute texture sampling, subgroups, or ray queries on CPU.
  - `shader-check` tests compute shaders on hardware GPUs (not graphics/mesh pipelines).
  - `interp.rs` (901 lines), `emit.rs` (639), `emit_decl.rs` (589), `pp.rs` (544), `emit_expr.rs` (541), `layout.rs` (532), `validate.rs` (512), `emit_builtin.rs` (510), `emit_ops.rs` (502) slightly exceed the 500-line soft target and can be split further in a cleanup pass.
- `aero-ui`:
  - No `aero-font` dependency yet; ships `FontProvider` trait and `BitmapTestFont` (5x7 ASCII) for layout/rasterizer testing.
  - Software rasterizer (`raster.rs`) does not apply `Transform2D` rotation/scale, image texture sampling, nine-slice sampling, or backdrop blur (those are emitted faithfully in `DrawList` for the GPU renderer).
- `aero-fx`:
  - `step_parallel` matches `gpu::PARTICLE_UPDATE_GLSL` (gravity, wind, drag, single attractor, integration, age, spin); full turbulence, multi-attractors, collision callbacks, sub-emitters, curves, lights, and depth sorting run in `step()` on CPU.
