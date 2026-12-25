//! Semantic checker and SPIR-V IR emitter core state, type lowering, and built-in variables.
use crate::ast::{FuncDef, Item, Qualifiers, TypeSpec, Unit};
use crate::const_eval::{eval_const, ConstVal};
use crate::diag::{Diagnostics, SourceTable, Span};
use crate::ir::{Block, EntryPoint, ExecMode, Func, Inst, Module, TypeDef};
use crate::reflect::{MemLayout, Reflection, ScalarKind};
use crate::spirv;
use crate::types::{type_layout, BufferRefInfo, SemType, StructInfo};
use crate::{Options, Stage};
use std::collections::BTreeMap;

/// Variable entry stored in lexical scopes.
#[derive(Clone, Debug)]
pub struct VarSym {
    pub ty: SemType,
    pub ptr_id: u32,
    pub ptr_ty: u32,
    pub storage: u32,
    pub const_id: Option<u32>,
    pub align: u32,
    pub non_uniform: bool,
}

/// User function signature table entry.
#[derive(Clone, Debug)]
pub struct FuncSym {
    pub id: u32,
    pub ret_ty: SemType,
    pub params: Vec<(SemType, bool, bool)>,
    pub func_ty: u32,
}

/// Active loop/switch merge targets for `break` and `continue`.
#[derive(Clone, Copy, Debug)]
pub struct LoopTarget {
    pub merge_bb: usize,
    pub cont_bb: Option<usize>,
}

/// Value returned by expression emission (either SSA value or addressable pointer).
#[derive(Clone, Debug)]
pub struct Val {
    pub ty: SemType,
    pub id: u32,
    pub ptr_id: Option<u32>,
    pub ptr_ty: Option<u32>,
    pub storage: u32,
    pub swizzle: Option<Vec<u32>>,
    pub align: u32,
    pub non_uniform: bool,
    pub parent_ptr: Option<(u32, u32)>,
}

impl Val {
    pub fn rvalue(ty: SemType, id: u32) -> Self {
        Self {
            ty,
            id,
            ptr_id: None,
            ptr_ty: None,
            storage: spirv::SC_FUNCTION,
            swizzle: None,
            align: 0,
            non_uniform: false,
            parent_ptr: None,
        }
    }
    pub fn lvalue(ty: SemType, ptr_id: u32, ptr_ty: u32, storage: u32, align: u32) -> Self {
        Self {
            ty,
            id: 0,
            ptr_id: Some(ptr_id),
            ptr_ty: Some(ptr_ty),
            storage,
            swizzle: None,
            align,
            non_uniform: false,
            parent_ptr: None,
        }
    }
}

/// Stateful AST-to-SPIR-V IR lowering context.
pub struct Emitter<'a> {
    pub module: Module,
    pub reflect: Reflection,
    pub stage: Stage,
    pub opts: &'a Options<'a>,
    pub sources: &'a SourceTable,
    pub diags: &'a mut Diagnostics,
    pub structs: Vec<StructInfo>,
    pub struct_by_name: BTreeMap<String, usize>,
    pub struct_spv: BTreeMap<(usize, u32), u32>,
    pub brefs: Vec<BufferRefInfo>,
    pub bref_by_name: BTreeMap<String, usize>,
    pub scopes: Vec<BTreeMap<String, VarSym>>,
    pub const_env: BTreeMap<String, ConstVal>,
    pub funcs: BTreeMap<String, Vec<FuncSym>>,
    pub func_defs: BTreeMap<u32, FuncDef>,
    pub interface_vars: Vec<u32>,
    pub builtin_vars: BTreeMap<String, VarSym>,
    pub anon_fields: BTreeMap<String, (u32, u32, u32, SemType, u32, bool)>,
    pub cur_func: Option<Func>,
    pub cur_block: Option<usize>,
    pub cur_ret_ty: SemType,
    pub loops: Vec<LoopTarget>,
    pub local_size: [u32; 3],
    pub local_size_ids: [Option<u32>; 3],
    pub inst_types: Vec<u32>,
    pub mesh_max_verts: Option<u32>,
    pub mesh_max_prims: Option<u32>,
    pub mesh_topo: Option<String>,
    pub early_frag_tests: bool,
    pub depth_mode: Option<String>,
    pub mesh_verts_var: Option<u32>,
    pub mesh_prims_var: Option<u32>,
}

/// Lower a parsed GLSL unit into an IR `Module` and `Reflection` structure.
pub fn lower(
    unit: &Unit,
    stage: Stage,
    name: &str,
    opts: &Options<'_>,
    sources: &SourceTable,
    diags: &mut Diagnostics,
) -> (Module, Reflection) {
    let mut module = Module::new();
    if opts.debug_info {
        let fid = module.add_string(name);
        module.source_info = Some((spirv::SRC_LANG_GLSL, 460, fid));
    }
    let mut em = Emitter {
        module,
        reflect: Reflection::empty(stage, opts.entry),
        stage,
        opts,
        sources,
        diags,
        structs: Vec::new(),
        struct_by_name: BTreeMap::new(),
        struct_spv: BTreeMap::new(),
        brefs: Vec::new(),
        bref_by_name: BTreeMap::new(),
        scopes: vec![BTreeMap::new()],
        const_env: BTreeMap::new(),
        funcs: BTreeMap::new(),
        func_defs: BTreeMap::new(),
        interface_vars: Vec::new(),
        builtin_vars: BTreeMap::new(),
        anon_fields: BTreeMap::new(),
        cur_func: None,
        cur_block: None,
        cur_ret_ty: SemType::Void,
        loops: Vec::new(),
        local_size: [1, 1, 1],
        local_size_ids: [None, None, None],
        inst_types: Vec::new(),
        mesh_max_verts: None,
        mesh_max_prims: None,
        mesh_topo: None,
        early_frag_tests: false,
        depth_mode: None,
        mesh_verts_var: None,
        mesh_prims_var: None,
    };
    em.emit_unit(unit);
    em.finalize_reflection();
    (em.module, em.reflect)
}

impl<'a> Emitter<'a> {
    pub fn err(&mut self, sp: Span, msg: String) {
        self.diags.push_error(self.sources, sp, msg);
    }

    pub fn emit_unit(&mut self, unit: &Unit) {
        for item in &unit.items {
            if let Item::LayoutOnly { qual, .. } = item {
                self.apply_global_layout(qual);
            }
        }
        for item in &unit.items {
            match item {
                Item::Struct(s) => self.register_struct(s),
                Item::Block(b) if b.qual.buffer_reference => self.register_bref_fwd(b),
                _ => {}
            }
        }
        for item in &unit.items {
            if let Item::Block(b) = item {
                if b.qual.buffer_reference && b.fields.is_some() {
                    self.define_bref_body(b);
                }
            }
        }
        for item in &unit.items {
            match item {
                Item::Block(b) if !b.qual.buffer_reference => self.emit_block_decl(b),
                Item::Var(v) => self.emit_global_var(v),
                Item::Function(f) => self.register_func(f),
                _ => {}
            }
        }
        let funcs: Vec<FuncDef> = unit
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Function(f) if f.body.is_some() => Some(f.clone()),
                _ => None,
            })
            .collect();
        for f in &funcs {
            self.emit_func_body(f);
        }
        self.emit_entry_point();
    }

    fn apply_global_layout(&mut self, q: &Qualifiers) {
        for i in 0..3 {
            if let Some(v) = q.local_size[i] {
                self.local_size[i] = v.max(1);
            }
            if let Some(id) = q.local_size_id[i] {
                self.local_size_ids[i] = Some(id);
            }
        }
        if let Some(v) = q.max_vertices {
            self.mesh_max_verts = Some(v);
        }
        if let Some(p) = q.max_primitives {
            self.mesh_max_prims = Some(p);
        }
        if let Some(t) = &q.topology {
            self.mesh_topo = Some(t.clone());
        }
        if q.early_fragment_tests {
            self.early_frag_tests = true;
        }
        if let Some(d) = &q.depth_mode {
            self.depth_mode = Some(d.clone());
        }
    }

    fn emit_entry_point(&mut self) {
        let entry_name = self.opts.entry.to_string();
        let Some(fsym) = self.funcs.get(&entry_name).and_then(|v| v.first()).cloned() else {
            self.err(Span::new(0, 1, 1), format!("entry point '{entry_name}' not found"));
            return;
        };
        let exec_model = match self.stage {
            Stage::Vertex => spirv::EXEC_VERTEX,
            Stage::Fragment => spirv::EXEC_FRAGMENT,
            Stage::Compute => spirv::EXEC_GL_COMPUTE,
            Stage::Task => {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                spirv::EXEC_TASK_EXT
            }
            Stage::Mesh => {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                spirv::EXEC_MESH_EXT
            }
        };
        self.module.entry_points.push(EntryPoint {
            exec_model,
            func_id: fsym.id,
            name: entry_name,
            interface: self.interface_vars.clone(),
        });
        match self.stage {
            Stage::Compute | Stage::Task | Stage::Mesh => {
                let any_spec = self.local_size_ids.iter().any(|x| x.is_some());
                if any_spec {
                    let u32_ty = self.module.ty_int(32, false);
                    let mut ids = [0u32; 3];
                    for i in 0..3 {
                        if let Some(spec_id) = self.local_size_ids[i] {
                            let def = crate::ir::ConstDef::SpecScalar {
                                ty: u32_ty,
                                lo: self.local_size[i],
                                hi: 0,
                                wide: false,
                                spec_id,
                            };
                            let cid = self.module.intern_const(def);
                            self.module.decorate(cid, spirv::DEC_SPEC_ID, vec![spec_id]);
                            ids[i] = cid;
                        } else {
                            ids[i] = self.module.const_u32(self.local_size[i]);
                        }
                    }
                    self.module.exec_modes.push(ExecMode {
                        func_id: fsym.id,
                        mode: spirv::MODE_LOCAL_SIZE_ID,
                        args: ids.to_vec(),
                        is_id: true,
                    });
                } else {
                    self.module.exec_modes.push(ExecMode {
                        func_id: fsym.id,
                        mode: spirv::MODE_LOCAL_SIZE,
                        args: self.local_size.to_vec(),
                        is_id: false,
                    });
                }
                if self.stage == Stage::Mesh {
                    let verts = self.mesh_max_verts.unwrap_or(64);
                    let prims = self.mesh_max_prims.unwrap_or(64);
                    let topo_mode = match self.mesh_topo.as_deref() {
                        Some("points") => spirv::MODE_OUTPUT_POINTS,
                        Some("lines") => spirv::MODE_OUTPUT_LINES_EXT,
                        _ => spirv::MODE_OUTPUT_TRIANGLES_EXT,
                    };
                    self.module.exec_modes.push(ExecMode {
                        func_id: fsym.id,
                        mode: spirv::MODE_OUTPUT_VERTICES,
                        args: vec![verts],
                        is_id: false,
                    });
                    self.module.exec_modes.push(ExecMode {
                        func_id: fsym.id,
                        mode: spirv::MODE_OUTPUT_PRIMITIVES_EXT,
                        args: vec![prims],
                        is_id: false,
                    });
                    self.module.exec_modes.push(ExecMode {
                        func_id: fsym.id,
                        mode: topo_mode,
                        args: Vec::new(),
                        is_id: false,
                    });
                }
            }
            Stage::Fragment => {
                self.module.exec_modes.push(ExecMode {
                    func_id: fsym.id,
                    mode: spirv::MODE_ORIGIN_UPPER_LEFT,
                    args: Vec::new(),
                    is_id: false,
                });
                if self.early_frag_tests {
                    self.module.exec_modes.push(ExecMode {
                        func_id: fsym.id,
                        mode: spirv::MODE_EARLY_FRAGMENT_TESTS,
                        args: Vec::new(),
                        is_id: false,
                    });
                }
                if self.builtin_vars.contains_key("gl_FragDepth") || self.depth_mode.is_some() {
                    self.module.exec_modes.push(ExecMode {
                        func_id: fsym.id,
                        mode: 12, // DepthReplacing
                        args: Vec::new(),
                        is_id: false,
                    });
                }
                if let Some(dm) = &self.depth_mode {
                    let mode = match dm.as_str() {
                        "depth_greater" => Some(spirv::MODE_DEPTH_GREATER),
                        "depth_less" => Some(spirv::MODE_DEPTH_LESS),
                        "depth_unchanged" => Some(spirv::MODE_DEPTH_UNCHANGED),
                        _ => None,
                    };
                    if let Some(m) = mode {
                        self.module.exec_modes.push(ExecMode {
                            func_id: fsym.id,
                            mode: m,
                            args: Vec::new(),
                            is_id: false,
                        });
                    }
                }
            }
            Stage::Vertex => {}
        }
    }

    pub fn resolve_type_spec(&mut self, ts: &TypeSpec, extra_dims: &[Option<Box<crate::ast::Expr>>], q: &Qualifiers) -> SemType {
        let mut ty = if let Some(t) = SemType::from_builtin(&ts.name, q.image_format.as_deref()) {
            t
        } else if let Some(&idx) = self.bref_by_name.get(&ts.name) {
            SemType::BufferRef(idx)
        } else if let Some(&idx) = self.struct_by_name.get(&ts.name) {
            SemType::Struct(idx)
        } else {
            self.err(ts.span, format!("unknown type '{}'", ts.name));
            SemType::Scalar(ScalarKind::F32)
        };
        let mut all_dims: Vec<&Option<Box<crate::ast::Expr>>> = Vec::new();
        for d in &ts.dims {
            all_dims.push(d);
        }
        for d in extra_dims {
            all_dims.push(d);
        }
        for dim in all_dims.into_iter().rev() {
            let len = match dim {
                None => None,
                Some(expr) => match eval_const(expr, &self.const_env).and_then(|v| v.as_u32()) {
                    Some(n) if n > 0 => Some(n),
                    _ => {
                        self.err(expr.span, "array size must be a positive constant integer".into());
                        Some(1)
                    }
                },
            };
            ty = SemType::Array { elem: Box::new(ty), len };
        }
        ty
    }

    pub fn lower_type(&mut self, ty: &SemType, layout: Option<MemLayout>) -> u32 {
        match ty {
            SemType::Void => self.module.ty_void(),
            SemType::Scalar(ScalarKind::Bool) => self.module.ty_bool(),
            SemType::Scalar(sk) => self.lower_scalar(*sk, layout.is_some()),
            SemType::Vec { scalar, count } => {
                let elem = self.lower_scalar(*scalar, layout.is_some());
                self.module.ty_vec(elem, *count)
            }
            SemType::Mat { scalar, cols, rows } => {
                let elem = self.lower_scalar(*scalar, layout.is_some());
                let col_ty = self.module.ty_vec(elem, *rows);
                self.module.ty_mat(col_ty, *cols)
            }
            SemType::Array { elem, len } => {
                let ety = self.lower_type(elem, layout);
                let stride = layout.map(|rule| {
                    let (es, ea, _, _) = type_layout(elem, rule, false, &self.structs, &self.brefs, 0);
                    let a = if rule == MemLayout::Std140 { crate::types::round_up(ea, 16) } else { ea };
                    crate::types::round_up(es, a)
                });
                match len {
                    Some(n) => {
                        let cid = self.module.const_u32(*n);
                        self.module.intern_type(TypeDef::Array { elem: ety, len_id: cid, stride })
                    }
                    None => self.module.intern_type(TypeDef::RuntimeArray { elem: ety, stride }),
                }
            }
            SemType::Struct(idx) => {
                let rule = layout.unwrap_or(MemLayout::Std430);
                self.lower_struct(*idx, layout.is_some(), rule)
            }
            SemType::BufferRef(idx) => self.brefs[*idx].spv_ptr_ty,
            SemType::Image { sampled, dim, depth, arrayed, ms, sampled_flag, format } => {
                let sty = self.lower_scalar(*sampled, false);
                let def = TypeDef::Image {
                    sampled_ty: sty,
                    dim: *dim,
                    depth: *depth,
                    arrayed: *arrayed,
                    ms: *ms,
                    sampled: *sampled_flag,
                    format: *format,
                };
                if *sampled_flag == 2 && *format == spirv::FMT_UNKNOWN && *dim != spirv::DIM_SUBPASS_DATA {
                    self.module.add_cap(spirv::CAP_STORAGE_IMAGE_READ_WITHOUT_FMT);
                    self.module.add_cap(spirv::CAP_STORAGE_IMAGE_WRITE_WITHOUT_FMT);
                }
                self.module.intern_type(def)
            }
            SemType::Sampler { .. } => self.module.intern_type(TypeDef::Sampler),
            SemType::SampledImage { sampled, dim, depth, arrayed, ms } => {
                let sty = self.lower_scalar(*sampled, false);
                let img = self.module.intern_type(TypeDef::Image {
                    sampled_ty: sty,
                    dim: *dim,
                    depth: *depth,
                    arrayed: *arrayed,
                    ms: *ms,
                    sampled: 1,
                    format: spirv::FMT_UNKNOWN,
                });
                if *dim == spirv::DIM_BUFFER {
                    img
                } else {
                    self.module.intern_type(TypeDef::SampledImage { image_ty: img })
                }
            }
            SemType::AccelStruct => self.module.intern_type(TypeDef::AccelStruct),
            SemType::RayQuery => self.module.intern_type(TypeDef::RayQuery),
        }
    }

    fn lower_scalar(&mut self, sk: ScalarKind, in_storage: bool) -> u32 {
        match sk {
            ScalarKind::Bool => self.module.ty_bool(),
            ScalarKind::I8 | ScalarKind::U8 => {
                if in_storage {
                    self.module.add_cap(spirv::CAP_STORAGE_BUFFER_8BIT);
                }
                self.module.ty_int(8, sk == ScalarKind::I8)
            }
            ScalarKind::I16 | ScalarKind::U16 => {
                if in_storage {
                    self.module.add_cap(spirv::CAP_STORAGE_BUFFER_16BIT);
                }
                self.module.ty_int(16, sk == ScalarKind::I16)
            }
            ScalarKind::I32 => self.module.ty_int(32, true),
            ScalarKind::U32 => self.module.ty_int(32, false),
            ScalarKind::I64 => self.module.ty_int(64, true),
            ScalarKind::U64 => self.module.ty_int(64, false),
            ScalarKind::F16 => {
                if in_storage {
                    self.module.add_cap(spirv::CAP_STORAGE_BUFFER_16BIT);
                }
                self.module.ty_float(16)
            }
            ScalarKind::F32 => self.module.ty_float(32),
            ScalarKind::F64 => self.module.ty_float(64),
        }
    }

    pub fn lower_struct(&mut self, idx: usize, decorated: bool, rule: MemLayout) -> u32 {
        let key_rule = if !decorated { 0 } else { match rule { MemLayout::Std140 => 1, MemLayout::Std430 => 2, MemLayout::Scalar => 3 } };
        if let Some(&id) = self.struct_spv.get(&(idx, key_rule)) {
            return id;
        }
        let sid = self.module.alloc_id();
        self.struct_spv.insert((idx, key_rule), sid);
        let info = self.structs[idx].clone();
        let layout_opt = if decorated { Some(rule) } else { None };
        let mut member_ids = Vec::with_capacity(info.fields.len());
        for f in &info.fields {
            member_ids.push(self.lower_type(&f.ty, layout_opt));
        }
        self.module.add_struct_type(sid, member_ids);
        if self.opts.debug_info {
            self.module.add_name(sid, &info.name);
        }
        if decorated {
            let sl = crate::types::compute_struct_layout(&info, rule, &self.structs, &self.brefs, 0);
            for (mi, f) in sl.fields.iter().enumerate() {
                if self.opts.debug_info {
                    self.module.add_member_name(sid, mi as u32, &f.name);
                }
                self.module.member_decorate(sid, mi as u32, spirv::DEC_OFFSET, vec![f.offset]);
                if let Some(ms) = f.matrix_stride {
                    let maj = if f.row_major { spirv::DEC_ROW_MAJOR } else { spirv::DEC_COL_MAJOR };
                    self.module.member_decorate(sid, mi as u32, maj, Vec::new());
                    self.module.member_decorate(sid, mi as u32, spirv::DEC_MATRIX_STRIDE, vec![ms]);
                }
            }
        } else if self.opts.debug_info {
            for (mi, f) in info.fields.iter().enumerate() {
                self.module.add_member_name(sid, mi as u32, &f.name);
            }
        }
        sid
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(BTreeMap::new());
    }
    pub fn pop_scope(&mut self) {
        self.scopes.pop();
    }
    pub fn define_var(&mut self, name: String, sym: VarSym) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name, sym);
        }
    }
    pub fn lookup_var(&self, name: &str) -> Option<VarSym> {
        for s in self.scopes.iter().rev() {
            if let Some(v) = s.get(name) {
                return Some(v.clone());
            }
        }
        None
    }

    pub fn new_block(&mut self) -> usize {
        let id = self.module.alloc_id();
        let f = self.cur_func.as_mut().expect("active func");
        let idx = f.blocks.len();
        f.blocks.push(Block { id, insts: Vec::new() });
        idx
    }
    pub fn block_id(&self, idx: usize) -> u32 {
        self.cur_func.as_ref().expect("active func").blocks[idx].id
    }
    pub fn switch_block(&mut self, idx: usize) {
        self.cur_block = Some(idx);
    }
    pub fn has_open_block(&self) -> bool {
        let Some(bi) = self.cur_block else { return false };
        let Some(f) = &self.cur_func else { return false };
        match f.blocks[bi].insts.last() {
            Some(i) => !crate::ir::is_terminator(i.op),
            None => true,
        }
    }
    pub fn emit_inst(&mut self, op: u16, ty: u32, ops: Vec<u32>) -> u32 {
        if !self.has_open_block() {
            return if ty != 0 { self.module.alloc_id() } else { 0 };
        }
        let id = if ty != 0 { self.module.alloc_id() } else { 0 };
        if id != 0 {
            if self.inst_types.len() <= id as usize {
                self.inst_types.resize(id as usize + 1, 0);
            }
            self.inst_types[id as usize] = ty;
        }
        let bi = self.cur_block.unwrap();
        self.cur_func.as_mut().unwrap().blocks[bi].insts.push(Inst { op, ty, id, ops });
        id
    }
    pub fn emit_void(&mut self, op: u16, ops: Vec<u32>) {
        self.emit_inst(op, 0, ops);
    }
    pub fn alloc_local(&mut self, ty: u32, name: &str) -> (u32, u32) {
        let ptr_ty = self.module.ty_ptr(spirv::SC_FUNCTION, ty);
        let id = self.module.alloc_id();
        if self.opts.debug_info && !name.is_empty() {
            self.module.add_name(id, name);
        }
        let entry = &mut self.cur_func.as_mut().unwrap().blocks[0].insts;
        let mut pos = 0;
        while pos < entry.len() && entry[pos].op == spirv::OP_VARIABLE {
            pos += 1;
        }
        entry.insert(pos, Inst { op: spirv::OP_VARIABLE, ty: ptr_ty, id, ops: vec![spirv::SC_FUNCTION] });
        (id, ptr_ty)
    }

    fn finalize_reflection(&mut self) {
        self.reflect.local_size = if matches!(self.stage, Stage::Compute | Stage::Task | Stage::Mesh) {
            self.local_size
        } else {
            [0, 0, 0]
        };
        self.reflect.local_size_spec_ids = self.local_size_ids;
        if self.stage == Stage::Mesh {
            let topo = match self.mesh_topo.as_deref() {
                Some("points") => crate::reflect::MeshTopology::Points,
                Some("lines") => crate::reflect::MeshTopology::Lines,
                _ => crate::reflect::MeshTopology::Triangles,
            };
            self.reflect.mesh_output = Some(crate::reflect::MeshOutput {
                max_vertices: self.mesh_max_verts.unwrap_or(64),
                max_primitives: self.mesh_max_prims.unwrap_or(64),
                topology: topo,
            });
        }
        self.reflect.bindings.sort_by_key(|b| (b.set, b.binding));
        self.reflect.inputs.sort_by_key(|v| (v.location, v.component));
        self.reflect.outputs.sort_by_key(|v| (v.location, v.component));
        self.reflect.capabilities = self.module.capabilities.clone();
        self.reflect.extensions = self.module.extensions.clone();
    }
}
