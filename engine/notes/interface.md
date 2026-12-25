# Interface area notes (`aero-shader`, `aero-ui`, `aero-fx`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), Linux.
Date: 2026-12-25.

## Public interface of `aero_shader` (for renderer integration)

Crate path: `engine/crates/aero-shader` (`aero_shader`).
No external dependencies. Compiles with both `rustc` and Rattle.

```rust
use aero_shader::{
    compile, compile_simple, validate,
    Diagnostics, IncludeFn, Options, Output, Reflection, Stage,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Vertex,
    Fragment,
    Compute,
    Task,
    Mesh,
}

#[derive(Clone, Debug)]
pub struct Options<'a> {
    pub entry: &'a str,                   // default: "main"
    pub defines: &'a [(&'a str, &'a str)],// default: &[]
    pub optimize: bool,                   // default: true
    pub debug_info: bool,                 // default: true
    pub vulkan_minor: u32,                // default: 3 (Vulkan 1.3 / SPIR-V 1.6)
}

pub type IncludeFn<'a> = &'a dyn Fn(&str, &str, bool) -> Result<String, String>;

pub fn compile(
    source: &str,
    name: &str,
    stage: Stage,
    opts: &Options<'_>,
    include: Option<IncludeFn<'_>>,
) -> Result<Output, Diagnostics>;

pub fn compile_simple(source: &str, name: &str, stage: Stage) -> Result<Output, Diagnostics>;

/// Validate a SPIR-V binary for header, section order, types, layouts, CFG, and dominance.
pub fn validate(words: &[u32]) -> Result<(), Vec<String>>;
```

`Output` fields:
- `pub spirv: Vec<u32>` — SPIR-V 1.6 words ready for `VkShaderModuleCreateInfo.pCode`.
- `pub reflect: Reflection` — entry, stage, `local_size`, `local_size_spec_ids`, `mesh_output`,
  `bindings` (sorted by `(set, binding)`), `push_constants`, `spec_constants`, `buffer_refs`,
  `inputs`, `outputs`, `structs`, `capabilities`, `extensions`.
- `pub warnings: Diagnostics` — non-fatal diagnostics.
- `pub fn to_bytes(&self) -> Vec<u8>` — little-endian byte copy of `spirv`.

`Diagnostics`:
- `pub items: Vec<Diagnostic>` where each `Diagnostic` has `severity` (`Error`/`Warning`),
  `file`, `line`, `column`, `source_line`, `message`.
- Implements `Display` (prints `file:line:col: error: ...`, source line, and caret).
- `has_errors(&self) -> bool`, `is_empty(&self) -> bool`, `len(&self) -> usize`.

Key `Reflection` types (in `aero_shader::reflect`):
- `Binding { name, set, binding, kind, count: Option<u32>, readonly, writeonly, coherent, layout, image }`
  (`count == None` indicates an unsized descriptor array).
- `PushConstant { name, offset, size, layout: StructLayout }`
- `SpecConstant { name, id, ty: ScalarKind, default_bits: u64 }`
- `BufferRefLayout { name, align, layout: StructLayout }`
- `StructLayout { name, mem_layout: MemLayout, size, align, fields: Vec<FieldLayout> }`
- `FieldLayout { name, offset, size, align, array_stride, matrix_stride, row_major, ty: FieldType }`
- `StageVar { name, location, component, ty: FieldType, flat }`
- `MeshOutput { max_vertices, max_primitives, topology: MeshTopology }`
- `MemLayout { Std140, Std430, Scalar }`
- `BindingKind { UniformBuffer, StorageBuffer, SampledImage, CombinedImageSampler, Sampler, StorageImage, AccelerationStructure, InputAttachment, UniformTexelBuffer, StorageTexelBuffer }`

This section is stabilized early so the renderer crate can call `aero_shader::compile` directly.
Wait-to-finish items (status, benchmarks, unsupported features, Rattle notes) will be added below as slices complete.
