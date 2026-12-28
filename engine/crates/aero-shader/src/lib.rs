//! Vulkan GLSL 4.60 to SPIR-V 1.6 compiler, reflection extractor, optimizer, and validator.
//!
//! ```no_run
//! use aero_shader::{compile_simple, Stage};
//! let src = "#version 460\nlayout(local_size_x = 64) in;\nvoid main() {}\n";
//! let out = compile_simple(src, "empty.comp", Stage::Compute).unwrap();
//! assert_eq!(out.spirv[0], 0x0723_0203);
//! ```
pub mod ast;
mod const_eval;
pub mod diag;
mod emit;
mod emit_builtin;
mod emit_builtins_var;
mod emit_decl;
mod emit_expr;
mod emit_ext;
mod emit_ops;
mod emit_stmt;
mod emit_tex;
mod encode;
pub mod interp;
mod interp_math;
pub mod ir;
mod kept;
pub mod lexer;
pub mod opt;
mod opt_cse;
mod opt_fold;
mod opt_hoist;
mod opt_inline;
mod opt_mem2reg;
mod opt_sroa;
mod opt_unroll;
pub mod parser;
mod parser_expr;
mod parser_qual;
mod parser_stmt;
pub mod pp;
mod pp_expr;
pub mod reflect;
pub mod spirv;
mod spirv_ext;
pub mod types;
pub mod validate;

/// What every shader of the engine includes as `aero.glsl`. The file lies here since Rattle includes only files of
/// the crate itself.
pub const AERO_GLSL: &str = include_str!("aero.glsl");

pub use diag::{Diagnostic, Diagnostics, Severity, SourceTable, Span};
pub use kept::{brought, compile_kept, READY};
pub use reflect::{
    Binding, BindingKind, BufferRefLayout, FieldLayout, FieldType, ImageDim, ImageInfo, MemLayout,
    MeshOutput, MeshTopology, PushConstant, Reflection, ScalarKind, SpecConstant, StageVar,
    StructLayout,
};
pub use validate::validate;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_engine;
#[cfg(test)]
mod tests_features;

/// Shader pipeline stage compiled by `aero-shader`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Vertex,
    Fragment,
    Compute,
    Task,
    Mesh,
}

/// Options controlling GLSL preprocessing, optimization, and debug metadata.
#[derive(Clone, Debug)]
pub struct Options<'a> {
    /// Entry point function name in GLSL (normally `"main"`).
    pub entry: &'a str,
    /// Preprocessor defines `(name, body)` injected before line 1.
    pub defines: &'a [(&'a str, &'a str)],
    /// Run inlining, SSA promotion, constant folding, CSE, and DCE passes.
    pub optimize: bool,
    /// Emit `OpName`, `OpMemberName`, and `OpSource` debug instructions.
    pub debug_info: bool,
    /// Target Vulkan minor version (`3` for Vulkan 1.3, `4` for Vulkan 1.4).
    pub vulkan_minor: u32,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self { entry: "main", defines: &[], optimize: true, debug_info: true, vulkan_minor: 3 }
    }
}

/// Callback resolving `#include` paths: `(path, including_file, is_system) -> source`.
pub type IncludeFn<'a> = &'a dyn Fn(&str, &str, bool) -> Result<String, String>;

/// Compiled SPIR-V 1.6 module, reflection metadata, and non-fatal warnings.
#[derive(Clone, Debug)]
pub struct Output {
    /// Little-endian 32-bit SPIR-V words ready for `VkShaderModuleCreateInfo`.
    pub spirv: Vec<u32>,
    /// Reflected entry point, bindings, push constants, layouts, and capabilities.
    pub reflect: Reflection,
    /// Non-fatal compiler warnings produced during compilation.
    pub warnings: Diagnostics,
}

impl Output {
    /// Copy the SPIR-V word stream into little-endian bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.spirv.len() * 4);
        for &w in &self.spirv {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        bytes
    }
}

/// Compile Vulkan GLSL 4.60 source to SPIR-V 1.6 words plus reflection metadata.
pub fn compile(
    source: &str,
    name: &str,
    stage: Stage,
    opts: &Options<'_>,
    include: Option<IncludeFn<'_>>,
) -> Result<Output, Diagnostics> {
    let mut sources = SourceTable::new();
    let mut diags = Diagnostics::new();
    let pp_out = pp::preprocess(source, name, opts.defines, include, &mut sources, &mut diags);
    if diags.has_errors() {
        let (errs, _) = diags.split_warnings();
        return Err(errs);
    }
    let unit = parser::parse(&pp_out.tokens, &sources, &mut diags);
    if diags.has_errors() {
        let (errs, _) = diags.split_warnings();
        return Err(errs);
    }
    let (mut module, reflect) = emit::lower(&unit, stage, name, opts, &sources, &mut diags);
    if diags.has_errors() {
        let (errs, _) = diags.split_warnings();
        return Err(errs);
    }
    if opts.optimize {
        opt::optimize(&mut module);
    }
    let spirv = encode::encode(&module, opts.debug_info);
    let (_, warnings) = diags.split_warnings();
    Ok(Output { spirv, reflect, warnings })
}

/// Compile GLSL with default options and no include callback.
pub fn compile_simple(source: &str, name: &str, stage: Stage) -> Result<Output, Diagnostics> {
    compile(source, name, stage, &Options::default(), None)
}
