//! Top-level declaration lowering: structs, blocks, buffer references, globals, and functions.
use crate::ast::{BlockDef, FieldDef, FuncDef, Qualifiers, Storage, StructDef, VarDecl};
use crate::const_eval::eval_const;
use crate::emit::{Emitter, FuncSym, VarSym};
use crate::ir::{ConstDef, Func};
use crate::reflect::{
    Binding, BindingKind, BufferRefLayout, MemLayout, PushConstant, ScalarKind, SpecConstant, StageVar,
};
use crate::spirv;
use crate::types::{compute_struct_layout, to_field_type, BufferRefInfo, SemType, StructFieldInfo, StructInfo};
use crate::Stage;

impl<'a> Emitter<'a> {
    pub fn register_struct(&mut self, s: &StructDef) {
        let fields = self.collect_fields(&s.fields, false);
        let idx = self.structs.len();
        self.structs.push(StructInfo { name: s.name.clone(), fields });
        if !s.name.is_empty() {
            self.struct_by_name.insert(s.name.clone(), idx);
            let sl = compute_struct_layout(&self.structs[idx], MemLayout::Std430, &self.structs, &self.brefs, 0);
            self.reflect.structs.push(sl);
        }
    }

    pub fn register_bref_fwd(&mut self, b: &BlockDef) {
        if self.bref_by_name.contains_key(&b.block_name) {
            return;
        }
        let sid = self.module.alloc_id();
        let ptr_ty = self.module.alloc_id();
        self.module.forward_ptrs.push((ptr_ty, spirv::SC_PHYSICAL_STORAGE_BUFFER));
        self.module.addr_model = spirv::ADDR_PHYSICAL_STORAGE_BUFFER_64;
        self.module.add_cap(spirv::CAP_PHYSICAL_STORAGE_BUFFER_ADDR);
        self.module.add_ext("SPV_KHR_physical_storage_buffer");
        self.module.types.push((
            ptr_ty,
            crate::ir::TypeDef::Pointer { storage: spirv::SC_PHYSICAL_STORAGE_BUFFER, pointee: sid },
        ));
        self.module.type_by_id.insert(
            ptr_ty,
            crate::ir::TypeDef::Pointer { storage: spirv::SC_PHYSICAL_STORAGE_BUFFER, pointee: sid },
        );
        let idx = self.brefs.len();
        let align = b.qual.buffer_reference_align.unwrap_or(16);
        let rule = b.qual.mem_layout.unwrap_or(MemLayout::Scalar);
        self.brefs.push(BufferRefInfo {
            name: b.block_name.clone(),
            align,
            mem_layout: rule,
            readonly: b.qual.readonly,
            writeonly: b.qual.writeonly,
            fields: None,
            spv_struct_id: sid,
            spv_ptr_ty: ptr_ty,
        });
        self.bref_by_name.insert(b.block_name.clone(), idx);
    }

    pub fn define_bref_body(&mut self, b: &BlockDef) {
        let Some(&idx) = self.bref_by_name.get(&b.block_name) else { return };
        let Some(fdefs) = &b.fields else { return };
        let fields = self.collect_fields(fdefs, b.qual.row_major);
        let rule = b.qual.mem_layout.unwrap_or(self.brefs[idx].mem_layout);
        let align = b.qual.buffer_reference_align.unwrap_or(self.brefs[idx].align);
        self.brefs[idx].mem_layout = rule;
        self.brefs[idx].align = align;
        self.brefs[idx].readonly |= b.qual.readonly;
        self.brefs[idx].writeonly |= b.qual.writeonly;
        self.brefs[idx].fields = Some(fields.clone());
        let sid = self.brefs[idx].spv_struct_id;
        let mut member_ids = Vec::with_capacity(fields.len());
        for f in &fields {
            member_ids.push(self.lower_type(&f.ty, Some(rule)));
        }
        self.module.add_struct_type(sid, member_ids);
        self.module.decorate(sid, spirv::DEC_BLOCK, Vec::new());
        if self.opts.debug_info {
            self.module.add_name(sid, &b.block_name);
        }
        let info = StructInfo { name: b.block_name.clone(), fields };
        let sl = compute_struct_layout(&info, rule, &self.structs, &self.brefs, 0);
        for (mi, f) in sl.fields.iter().enumerate() {
            if self.opts.debug_info {
                self.module.add_member_name(sid, mi as u32, &f.name);
            }
            self.module.member_decorate(sid, mi as u32, spirv::DEC_OFFSET, vec![f.offset]);
            if self.brefs[idx].readonly {
                self.module.member_decorate(sid, mi as u32, spirv::DEC_NON_WRITABLE, Vec::new());
            }
            if let Some(ms) = f.matrix_stride {
                let maj = if f.row_major { spirv::DEC_ROW_MAJOR } else { spirv::DEC_COL_MAJOR };
                self.module.member_decorate(sid, mi as u32, maj, Vec::new());
                self.module.member_decorate(sid, mi as u32, spirv::DEC_MATRIX_STRIDE, vec![ms]);
            }
        }
        self.reflect.buffer_refs.push(BufferRefLayout { name: b.block_name.clone(), align, layout: sl });
    }

    pub fn emit_block_decl(&mut self, b: &BlockDef) {
        let Some(fdefs) = &b.fields else { return };
        let fields = self.collect_fields(fdefs, b.qual.row_major);
        let q = &b.qual;
        let is_push = q.push_constant;
        let is_ubo = !is_push && q.storage == Some(Storage::Uniform);
        let is_ssbo = q.storage == Some(Storage::Buffer);
        let is_iface = matches!(q.storage, Some(Storage::In | Storage::Out));
        let is_task_payload = q.storage == Some(Storage::TaskPayloadShared);
        if is_iface || is_task_payload {
            let sc = if is_task_payload {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                spirv::SC_TASK_PAYLOAD_WORKGROUP_EXT
            } else if q.storage == Some(Storage::In) {
                spirv::SC_INPUT
            } else {
                spirv::SC_OUTPUT
            };
            let info = StructInfo { name: b.block_name.clone(), fields: fields.clone() };
            let s_idx = self.structs.len();
            self.structs.push(info);
            let st_id = self.lower_struct(s_idx, false, MemLayout::Std430);
            self.module.decorate(st_id, spirv::DEC_BLOCK, Vec::new());
            if is_iface {
                let mut loc = q.location.unwrap_or(0);
                for (mi, f) in fdefs.iter().enumerate() {
                    let mloc = f.qual.location.unwrap_or(loc);
                    self.module.member_decorate(st_id, mi as u32, spirv::DEC_LOCATION, vec![mloc]);
                    loc = mloc + 1;
                }
            }
            let (var_ty, array_count) = self.wrap_array_type(&b.inst_dims, st_id, None);
            let ptr_ty = self.module.ty_ptr(sc, var_ty);
            let var_id = self.module.add_global(ptr_ty, sc, None);
            if q.per_primitive {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                self.module.decorate(var_id, spirv::DEC_PER_PRIMITIVE_EXT, Vec::new());
            }
            if is_iface {
                self.interface_vars.push(var_id);
                if let Some(l) = q.location {
                    self.module.decorate(var_id, spirv::DEC_LOCATION, vec![l]);
                }
            }
            if let Some(inst_name) = &b.inst_name {
                let mut var_sem = SemType::Struct(s_idx);
                if let Some(cnt) = array_count {
                    var_sem = SemType::Array { elem: Box::new(var_sem), len: cnt };
                }
                self.define_var(inst_name.clone(), VarSym {
                    ty: var_sem, ptr_id: var_id, ptr_ty, storage: sc,
                    const_id: None, align: 0, non_uniform: false,
                });
            }
            return;
        }
        if !is_push && !is_ubo && !is_ssbo {
            return;
        }
        let rule = q.mem_layout.unwrap_or(if is_ubo { MemLayout::Std140 } else { MemLayout::Std430 });
        let info = StructInfo { name: b.block_name.clone(), fields: fields.clone() };
        let s_idx = self.structs.len();
        self.structs.push(info.clone());
        let st_id = self.lower_struct(s_idx, true, rule);
        self.module.decorate(st_id, spirv::DEC_BLOCK, Vec::new());
        let sl = compute_struct_layout(&info, rule, &self.structs, &self.brefs, 0);

        let sc = if is_push {
            spirv::SC_PUSH_CONSTANT
        } else if is_ubo {
            spirv::SC_UNIFORM
        } else {
            spirv::SC_STORAGE_BUFFER
        };
        let (var_ty, array_count) = self.wrap_array_type(&b.inst_dims, st_id, None);
        if matches!(array_count, Some(None)) {
            self.module.add_cap(spirv::CAP_RUNTIME_DESCRIPTOR_ARRAY);
        }
        let ptr_ty = self.module.ty_ptr(sc, var_ty);
        let var_id = self.module.add_global(ptr_ty, sc, None);
        if self.opts.debug_info {
            let n = b.inst_name.as_deref().unwrap_or(&b.block_name);
            self.module.add_name(var_id, n);
        }
        if is_ssbo {
            for (mi, _) in fields.iter().enumerate() {
                if q.readonly {
                    self.module.member_decorate(st_id, mi as u32, spirv::DEC_NON_WRITABLE, Vec::new());
                }
                if q.writeonly {
                    self.module.member_decorate(st_id, mi as u32, spirv::DEC_NON_READABLE, Vec::new());
                }
                if q.coherent {
                    self.module.member_decorate(st_id, mi as u32, spirv::DEC_COHERENT, Vec::new());
                }
            }
        }
        if !is_push {
            let set = q.set.unwrap_or(0);
            let bind = q.binding.unwrap_or(0);
            self.module.decorate(var_id, spirv::DEC_DESCRIPTOR_SET, vec![set]);
            self.module.decorate(var_id, spirv::DEC_BINDING, vec![bind]);
            let kind = if is_ubo { BindingKind::UniformBuffer } else { BindingKind::StorageBuffer };
            let count = match array_count {
                None => Some(1),
                Some(Some(n)) => Some(n),
                Some(None) => None,
            };
            self.reflect.bindings.push(Binding {
                name: b.inst_name.clone().unwrap_or_else(|| b.block_name.clone()),
                set,
                binding: bind,
                kind,
                count,
                readonly: q.readonly,
                writeonly: q.writeonly,
                coherent: q.coherent,
                layout: Some(sl.clone()),
                image: None,
            });
        } else {
            self.reflect.push_constants = Some(PushConstant {
                name: b.inst_name.clone().unwrap_or_else(|| b.block_name.clone()),
                offset: 0,
                size: sl.size,
                layout: sl.clone(),
            });
        }
        if let Some(inst_name) = &b.inst_name {
            let mut var_sem = SemType::Struct(s_idx);
            if let Some(cnt) = array_count {
                var_sem = SemType::Array { elem: Box::new(var_sem), len: cnt };
            }
            let sym = VarSym {
                ty: var_sem,
                ptr_id: var_id,
                ptr_ty,
                storage: sc,
                const_id: None,
                align: sl.align,
                non_uniform: false,
            };
            self.define_var(inst_name.clone(), sym);
        } else {
            for (mi, f) in fields.iter().enumerate() {
                let f_off = sl.fields[mi].offset;
                self.anon_fields.insert(
                    f.name.clone(),
                    (var_id, ptr_ty, mi as u32, f.ty.clone(), sc, q.readonly),
                );
                let _ = f_off;
            }
        }
    }

    fn wrap_array_type(
        &mut self,
        dims: &[Option<Box<crate::ast::Expr>>],
        base_id: u32,
        stride: Option<u32>,
    ) -> (u32, Option<Option<u32>>) {
        if dims.is_empty() {
            return (base_id, None);
        }
        let mut cur = base_id;
        let mut outer = Some(None);
        for d in dims.iter().rev() {
            match d {
                None => {
                    cur = self.module.intern_type(crate::ir::TypeDef::RuntimeArray { elem: cur, stride });
                    outer = Some(None);
                }
                Some(e) => {
                    let n = eval_const(e, &self.const_env).and_then(|v| v.as_u32()).unwrap_or(1).max(1);
                    let cid = self.module.const_u32(n);
                    cur = self.module.intern_type(crate::ir::TypeDef::Array { elem: cur, len_id: cid, stride });
                    outer = Some(Some(n));
                }
            }
        }
        (cur, outer)
    }

    pub fn emit_global_var(&mut self, v: &VarDecl) {
        let q = &v.qual;
        let mut sem = self.resolve_type_spec(&v.ty, &v.dims, q);
        if let Some(init) = &v.init {
            sem = infer_array_len(sem, init);
        }
        if self.stage == Stage::Mesh && q.storage == Some(Storage::Out) {
            if let SemType::Array { elem, len: None } = sem {
                let n = if q.per_primitive {
                    self.mesh_max_prims.unwrap_or(64)
                } else {
                    self.mesh_max_verts.unwrap_or(64)
                };
                sem = SemType::Array { elem, len: Some(n) };
            }
        }
        if let Some(spec_id) = q.constant_id {
            self.emit_spec_const(v, &sem, spec_id);
            return;
        }
        if q.is_const && q.storage.is_none() {
            if let Some(init) = &v.init {
                if let Some(cv) = eval_const(init, &self.const_env) {
                    self.const_env.insert(v.name.clone(), cv.clone());
                    let cid = self.emit_const_val(&sem, &cv);
                    let sym = VarSym {
                        ty: sem,
                        ptr_id: 0,
                        ptr_ty: 0,
                        storage: spirv::SC_PRIVATE,
                        const_id: Some(cid),
                        align: 0,
                        non_uniform: false,
                    };
                    self.define_var(v.name.clone(), sym);
                    return;
                }
                if let Some(cid) = self.try_emit_const_expr(&sem, init) {
                    let sym = VarSym {
                        ty: sem,
                        ptr_id: 0,
                        ptr_ty: 0,
                        storage: spirv::SC_PRIVATE,
                        const_id: Some(cid),
                        align: 0,
                        non_uniform: false,
                    };
                    self.define_var(v.name.clone(), sym);
                    return;
                }
            }
        }
        let (sc, is_iface) = match q.storage {
            Some(Storage::Uniform) => (spirv::SC_UNIFORM_CONSTANT, false),
            Some(Storage::Shared) => (spirv::SC_WORKGROUP, false),
            Some(Storage::TaskPayloadShared) => {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                (spirv::SC_TASK_PAYLOAD_WORKGROUP_EXT, false)
            }
            Some(Storage::In) => (spirv::SC_INPUT, true),
            Some(Storage::Out) => (spirv::SC_OUTPUT, true),
            _ => (spirv::SC_PRIVATE, false),
        };
        let spv_ty = self.lower_type(&sem, None);
        if matches!(&sem, SemType::Array { len: None, .. }) && sc == spirv::SC_UNIFORM_CONSTANT {
            self.module.add_cap(spirv::CAP_RUNTIME_DESCRIPTOR_ARRAY);
        }
        let ptr_ty = self.module.ty_ptr(sc, spv_ty);
        let init_id = if sc == spirv::SC_PRIVATE {
            v.init.as_ref().and_then(|e| self.try_emit_const_expr(&sem, e))
        } else {
            None
        };
        let var_id = self.module.add_global(ptr_ty, sc, init_id);
        if self.opts.debug_info {
            self.module.add_name(var_id, &v.name);
        }
        if is_iface && v.name == "gl_FragDepth" {
            self.interface_vars.push(var_id);
            self.module.decorate(var_id, spirv::DEC_BUILTIN, vec![spirv::BI_FRAG_DEPTH]);
            if q.depth_mode.is_some() {
                self.depth_mode = q.depth_mode.clone();
            }
            self.builtin_vars.insert(
                v.name.clone(),
                VarSym { ty: sem.clone(), ptr_id: var_id, ptr_ty, storage: sc, const_id: None, align: 0, non_uniform: false },
            );
        } else if is_iface {
            self.interface_vars.push(var_id);
            let loc = q.location.unwrap_or(0);
            self.module.decorate(var_id, spirv::DEC_LOCATION, vec![loc]);
            if let Some(c) = q.component {
                self.module.decorate(var_id, spirv::DEC_COMPONENT, vec![c]);
            }
            if q.flat {
                self.module.decorate(var_id, spirv::DEC_FLAT, Vec::new());
            }
            if q.noperspective {
                self.module.decorate(var_id, spirv::DEC_NO_PERSPECTIVE, Vec::new());
            }
            if q.centroid {
                self.module.decorate(var_id, spirv::DEC_CENTROID, Vec::new());
            }
            if q.per_primitive {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                self.module.decorate(var_id, spirv::DEC_PER_PRIMITIVE_EXT, Vec::new());
            }
            let svar = StageVar {
                name: v.name.clone(),
                location: loc,
                component: q.component.unwrap_or(0),
                ty: to_field_type(&sem, MemLayout::Std430, &self.structs, &self.brefs, 0),
                flat: q.flat,
            };
            if sc == spirv::SC_INPUT {
                self.reflect.inputs.push(svar);
            } else {
                self.reflect.outputs.push(svar);
            }
        } else if sc == spirv::SC_UNIFORM_CONSTANT {
            let set = q.set.unwrap_or(0);
            let bind = q.binding.unwrap_or(0);
            self.module.decorate(var_id, spirv::DEC_DESCRIPTOR_SET, vec![set]);
            self.module.decorate(var_id, spirv::DEC_BINDING, vec![bind]);
            if let Some(ia) = q.input_attachment_index {
                self.module.decorate(var_id, spirv::DEC_INPUT_ATTACHMENT_INDEX, vec![ia]);
            }
            if q.readonly {
                self.module.decorate(var_id, spirv::DEC_NON_WRITABLE, Vec::new());
            }
            if q.writeonly {
                self.module.decorate(var_id, spirv::DEC_NON_READABLE, Vec::new());
            }
            let (base_sem, count) = match &sem {
                SemType::Array { elem, len } => (elem.as_ref(), *len),
                other => (other, Some(1)),
            };
            let kind = match base_sem {
                SemType::SampledImage { .. } => BindingKind::CombinedImageSampler,
                SemType::Sampler { .. } => BindingKind::Sampler,
                SemType::AccelStruct => BindingKind::AccelerationStructure,
                SemType::Image { dim, sampled_flag, .. } => {
                    if *dim == spirv::DIM_SUBPASS_DATA {
                        BindingKind::InputAttachment
                    } else if *dim == spirv::DIM_BUFFER && *sampled_flag == 1 {
                        BindingKind::UniformTexelBuffer
                    } else if *dim == spirv::DIM_BUFFER && *sampled_flag == 2 {
                        BindingKind::StorageTexelBuffer
                    } else if *sampled_flag == 2 {
                        BindingKind::StorageImage
                    } else {
                        BindingKind::SampledImage
                    }
                }
                _ => BindingKind::UniformBuffer,
            };
            let img_info = base_sem.image_info(q.image_format.clone());
            self.reflect.bindings.push(Binding {
                name: v.name.clone(),
                set,
                binding: bind,
                kind,
                count,
                readonly: q.readonly,
                writeonly: q.writeonly,
                coherent: q.coherent,
                layout: None,
                image: img_info,
            });
        }
        let _ = Stage::Vertex;
        let sym = VarSym {
            ty: sem,
            ptr_id: var_id,
            ptr_ty,
            storage: sc,
            const_id: None,
            align: 0,
            non_uniform: false,
        };
        self.define_var(v.name.clone(), sym);
    }

    fn emit_spec_const(&mut self, v: &VarDecl, sem: &SemType, spec_id: u32) {
        let sk = sem.scalar_kind().unwrap_or(ScalarKind::I32);
        let cv = v.init.as_ref().and_then(|e| eval_const(e, &self.const_env));
        let ty = self.lower_type(sem, None);
        let (cid, bits) = if sk == ScalarKind::Bool {
            let b = cv.as_ref().and_then(|c| c.as_i64()).unwrap_or(0) != 0;
            let id = self.module.intern_const(ConstDef::SpecBool { ty, val: b, spec_id });
            (id, if b { 1u64 } else { 0u64 })
        } else {
            let wide = sk.byte_size() == 8;
            let raw: u64 = match (&cv, sk) {
                (Some(c), ScalarKind::F32) => (c.as_f64().unwrap_or(0.0) as f32).to_bits() as u64,
                (Some(c), ScalarKind::F64) => c.as_f64().unwrap_or(0.0).to_bits(),
                (Some(c), _) => c.as_i64().unwrap_or(0) as u64,
                (None, _) => 0,
            };
            let id = self.module.intern_const(ConstDef::SpecScalar {
                ty,
                lo: raw as u32,
                hi: (raw >> 32) as u32,
                wide,
                spec_id,
            });
            (id, raw)
        };
        self.module.decorate(cid, spirv::DEC_SPEC_ID, vec![spec_id]);
        if self.opts.debug_info {
            self.module.add_name(cid, &v.name);
        }
        self.reflect.spec_constants.push(SpecConstant { name: v.name.clone(), id: spec_id, ty: sk, default_bits: bits });
        self.define_var(
            v.name.clone(),
            VarSym {
                ty: sem.clone(),
                ptr_id: 0,
                ptr_ty: 0,
                storage: spirv::SC_PRIVATE,
                const_id: Some(cid),
                align: 0,
                non_uniform: false,
            },
        );
    }

    pub fn register_func(&mut self, f: &FuncDef) {
        let empty_q = Qualifiers::default();
        let ret_ty = self.resolve_type_spec(&f.ret_ty, &[], &empty_q);
        let mut params = Vec::new();
        let mut param_spv = Vec::new();
        for p in &f.params {
            let pty = self.resolve_type_spec(&p.ty, &p.dims, &p.qual);
            let is_out = matches!(p.qual.storage, Some(Storage::Out | Storage::InOut));
            let is_in = !matches!(p.qual.storage, Some(Storage::Out));
            let spv_base = self.lower_type(&pty, None);
            let spv = if is_out { self.module.ty_ptr(spirv::SC_FUNCTION, spv_base) } else { spv_base };
            params.push((pty, is_in, is_out));
            param_spv.push(spv);
        }
        if let Some(existing) = self.funcs.get(&f.name) {
            if let Some(found) = existing.iter().find(|s| same_sig(&s.params, &params)).cloned() {
                if f.body.is_some() && self.func_defs.insert(found.id, f.clone()).is_some() {
                    self.err(f.span, format!("'{}' already has a body", f.name));
                }
                return;
            }
        }
        let ret_spv = self.lower_type(&ret_ty, None);
        let func_ty = self.module.ty_fn(ret_spv, param_spv);
        let fid = self.module.alloc_id();
        if self.opts.debug_info {
            self.module.add_name(fid, &f.name);
        }
        self.funcs.entry(f.name.clone()).or_default().push(FuncSym { id: fid, ret_ty, params, func_ty });
        if f.body.is_some() {
            self.func_defs.insert(fid, f.clone());
        }
    }

    pub fn emit_func_body(&mut self, f: &FuncDef) {
        let mut p_tys = Vec::with_capacity(f.params.len());
        for p in &f.params {
            let pty = self.resolve_type_spec(&p.ty, &p.dims, &p.qual);
            let is_out = matches!(p.qual.storage, Some(Storage::Out | Storage::InOut));
            let is_in = !matches!(p.qual.storage, Some(Storage::Out));
            p_tys.push((pty, is_in, is_out));
        }
        let Some(fsym) = self.funcs.get(&f.name).and_then(|v| v.iter().find(|s| same_sig(&s.params, &p_tys))).cloned() else {
            return;
        };
        let Some(body) = &f.body else { return };
        let ret_spv = self.lower_type(&fsym.ret_ty, None);
        let mut spv_params = Vec::new();
        self.push_scope();
        for (i, p) in f.params.iter().enumerate() {
            let (pty, is_in, is_out) = &fsym.params[i];
            let base = self.lower_type(pty, None);
            let pid = self.module.alloc_id();
            let p_spv_ty = if *is_out { self.module.ty_ptr(spirv::SC_FUNCTION, base) } else { base };
            spv_params.push((pid, p_spv_ty));
            if self.opts.debug_info && !p.name.is_empty() {
                self.module.add_name(pid, &p.name);
            }
            let _ = is_in;
        }
        self.cur_func = Some(Func {
            id: fsym.id,
            ret_ty: ret_spv,
            func_ty: fsym.func_ty,
            params: spv_params.clone(),
            blocks: Vec::new(),
        });
        self.cur_ret_ty = fsym.ret_ty.clone();
        let entry = self.new_block();
        self.switch_block(entry);
        for (i, p) in f.params.iter().enumerate() {
            if p.name.is_empty() {
                continue;
            }
            let (pty, _, is_out) = &fsym.params[i];
            let (pid, p_spv_ty) = spv_params[i];
            if *is_out {
                self.define_var(
                    p.name.clone(),
                    VarSym {
                        ty: pty.clone(),
                        ptr_id: pid,
                        ptr_ty: p_spv_ty,
                        storage: spirv::SC_FUNCTION,
                        const_id: None,
                        align: 0,
                        non_uniform: false,
                    },
                );
            } else {
                let base = self.lower_type(pty, None);
                let (loc_id, loc_ptr_ty) = self.alloc_local(base, &p.name);
                self.emit_void(spirv::OP_STORE, vec![loc_id, pid]);
                self.define_var(
                    p.name.clone(),
                    VarSym {
                        ty: pty.clone(),
                        ptr_id: loc_id,
                        ptr_ty: loc_ptr_ty,
                        storage: spirv::SC_FUNCTION,
                        const_id: None,
                        align: 0,
                        non_uniform: false,
                    },
                );
            }
        }
        for stmt in body {
            self.emit_stmt(stmt);
        }
        if self.has_open_block() {
            if fsym.ret_ty == SemType::Void {
                self.emit_void(spirv::OP_RETURN, Vec::new());
            } else {
                let zero = self.module.const_null(ret_spv);
                self.emit_void(spirv::OP_RETURN_VALUE, vec![zero]);
            }
        }
        let finished = self.cur_func.take().unwrap();
        self.cur_block = None;
        self.module.functions.push(finished);
        self.pop_scope();
    }

    fn collect_fields(&mut self, fdefs: &[FieldDef], block_row_major: bool) -> Vec<StructFieldInfo> {
        let mut out = Vec::with_capacity(fdefs.len());
        for f in fdefs {
            let ty = self.resolve_type_spec(&f.ty, &f.dims, &f.qual);
            let rm = if f.qual.column_major {
                false
            } else if f.qual.row_major {
                true
            } else {
                block_row_major
            };
            out.push(StructFieldInfo { name: f.name.clone(), ty, row_major: rm, explicit_offset: f.qual.offset });
        }
        out
    }

    pub fn emit_const_val(&mut self, sem: &SemType, cv: &crate::const_eval::ConstVal) -> u32 {
        let ty = self.lower_type(sem, None);
        match (sem, cv) {
            (SemType::Scalar(ScalarKind::Bool), _) => self.module.const_bool(cv.as_i64().unwrap_or(0) != 0),
            (SemType::Scalar(ScalarKind::F32), _) => {
                self.module.const_f32(cv.as_f64().unwrap_or(0.0) as f32)
            }
            (SemType::Scalar(ScalarKind::F64), _) => {
                self.module.const_scalar_bits(ty, cv.as_f64().unwrap_or(0.0).to_bits(), true)
            }
            (SemType::Scalar(ScalarKind::F16), _) => {
                let bits = f32_to_f16(cv.as_f64().unwrap_or(0.0) as f32) as u64;
                self.module.const_scalar_bits(ty, bits, false)
            }
            (SemType::Scalar(sk), _) => {
                let raw = cv.as_i64().unwrap_or(0) as u64;
                self.module.const_scalar_bits(ty, raw, sk.byte_size() == 8)
            }
            _ => self.module.const_null(ty),
        }
    }

    pub fn try_emit_const_expr(&mut self, sem: &SemType, expr: &crate::ast::Expr) -> Option<u32> {
        if let Some(cv) = eval_const(expr, &self.const_env) {
            return Some(self.emit_const_val(sem, &cv));
        }
        match &expr.kind {
            crate::ast::ExprKind::InitList(items) => self.emit_const_composite(sem, items),
            crate::ast::ExprKind::Ctor { args, .. } => match sem {
                SemType::Array { .. } | SemType::Struct(_) | SemType::Vec { .. } | SemType::Mat { .. } => {
                    self.emit_const_composite(sem, args)
                }
                _ => None,
            },
            _ => None,
        }
    }

    fn emit_const_composite(&mut self, sem: &SemType, items: &[crate::ast::Expr]) -> Option<u32> {
        let ty = self.lower_type(sem, None);
        let mut ids = Vec::with_capacity(items.len());
        match sem {
            SemType::Array { elem, len } => {
                for it in items {
                    ids.push(self.try_emit_const_expr(elem, it)?);
                }
                if let Some(n) = len {
                    while ids.len() < *n as usize {
                        let e_ty = self.lower_type(elem, None);
                        ids.push(self.module.const_null(e_ty));
                    }
                    ids.truncate(*n as usize);
                }
            }
            SemType::Struct(idx) => {
                let fields = self.structs[*idx].fields.clone();
                for (i, it) in items.iter().enumerate() {
                    let fty = fields.get(i)?.ty.clone();
                    ids.push(self.try_emit_const_expr(&fty, it)?);
                }
            }
            SemType::Vec { scalar, count } => {
                let elem = SemType::Scalar(*scalar);
                if items.len() == 1 {
                    let s = self.try_emit_const_expr(&elem, &items[0])?;
                    ids.resize(*count as usize, s);
                } else {
                    for it in items {
                        ids.push(self.try_emit_const_expr(&elem, it)?);
                    }
                }
            }
            SemType::Mat { scalar, cols, rows } => {
                let col_ty = SemType::Vec { scalar: *scalar, count: *rows };
                let scalar_ty = SemType::Scalar(*scalar);
                if items.len() == (*cols as usize) * (*rows as usize) {
                    let col_spv = self.lower_type(&col_ty, None);
                    for c in 0..*cols as usize {
                        let mut cels = Vec::with_capacity(*rows as usize);
                        for r in 0..*rows as usize {
                            cels.push(self.try_emit_const_expr(&scalar_ty, &items[c * (*rows as usize) + r])?);
                        }
                        ids.push(self.module.const_composite(col_spv, cels));
                    }
                } else if items.len() == 1 {
                    let d = self.try_emit_const_expr(&scalar_ty, &items[0])?;
                    let z_ty = self.lower_type(&scalar_ty, None);
                    let z = self.module.const_null(z_ty);
                    let col_spv = self.lower_type(&col_ty, None);
                    for c in 0..*cols as usize {
                        let mut cels = vec![z; *rows as usize];
                        if c < cels.len() { cels[c] = d; }
                        ids.push(self.module.const_composite(col_spv, cels));
                    }
                } else {
                    for it in items {
                        ids.push(self.try_emit_const_expr(&col_ty, it)?);
                    }
                }
            }
            _ => return None,
        }
        Some(self.module.const_composite(ty, ids))
    }
}

pub fn infer_array_len(sem: SemType, init: &crate::ast::Expr) -> SemType {
    match sem {
        SemType::Array { elem, len: None } => {
            let n = match &init.kind {
                crate::ast::ExprKind::InitList(items) => Some(items.len() as u32),
                crate::ast::ExprKind::Ctor { args, .. } => Some(args.len() as u32),
                _ => None,
            };
            SemType::Array { elem, len: n }
        }
        other => other,
    }
}

fn same_sig(a: &[(SemType, bool, bool)], b: &[(SemType, bool, bool)]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.0 == y.0 && x.2 == y.2)
}

/// Convert IEEE-754 f32 to IEEE-754 binary16 bits (round-to-nearest-even).
pub fn f32_to_f16(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 255 {
        return sign | 0x7c00 | if mant != 0 { 0x0200 } else { 0 };
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        return sign | 0x7c00;
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (1 - new_exp + 13);
        return sign | (m as u16);
    }
    sign | ((new_exp as u16) << 10) | ((mant >> 13) as u16)
}
