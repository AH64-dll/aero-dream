//! Expression lowering: literals, variables, indexing, swizzles, constructors, calls, assignments.
use crate::ast::{AssignOp, Expr, ExprKind, UnaryOp};
use crate::emit::{Emitter, Val};
use crate::lexer::NumSuffix;
use crate::reflect::ScalarKind;
use crate::spirv;
use crate::types::SemType;

impl<'a> Emitter<'a> {
    pub fn emit_expr(&mut self, expr: &Expr) -> Val {
        match &expr.kind {
            ExprKind::BoolLit(b) => {
                let id = self.module.const_bool(*b);
                Val::rvalue(SemType::Scalar(ScalarKind::Bool), id)
            }
            ExprKind::IntLit(v, suf) => self.emit_int_lit(*v, *suf),
            ExprKind::FloatLit(f, suf) => self.emit_float_lit(*f, *suf),
            ExprKind::Ident(name) => self.emit_ident(name, expr.span),
            ExprKind::NonUniform(inner) => {
                let mut v = self.emit_expr(inner);
                v.non_uniform = true;
                v
            }
            ExprKind::InitList(items) => {
                if let Some(first) = items.first() {
                    self.emit_expr(first)
                } else {
                    let id = self.module.const_u32(0);
                    Val::rvalue(SemType::Scalar(ScalarKind::U32), id)
                }
            }
            ExprKind::Unary { op, expr: inner } => self.emit_unary(*op, inner),
            ExprKind::Postfix { op, expr: inner } => self.emit_postfix(*op, inner),
            ExprKind::Binary { op, lhs, rhs } => self.emit_binary(*op, lhs, rhs),
            ExprKind::Assign { op, lhs, rhs } => self.emit_assign(*op, lhs, rhs),
            ExprKind::Ternary { cond, then_e, else_e } => self.emit_ternary(cond, then_e, else_e),
            ExprKind::Index { base, index } => self.emit_index(base, index),
            ExprKind::Member { base, name } => self.emit_member(base, name, expr.span),
            ExprKind::Call { callee, args } => self.emit_call(callee, args, expr.span),
            ExprKind::Ctor { ty, args } => self.emit_ctor(ty, args, expr.span),
        }
    }

    pub fn emit_rvalue(&mut self, expr: &Expr) -> Val {
        let v = self.emit_expr(expr);
        self.load_val(v)
    }

    pub fn load_val(&mut self, v: Val) -> Val {
        if v.ptr_id.is_none() {
            return v;
        }
        let ptr_id = v.ptr_id.unwrap();
        let layout = storage_mem_layout(v.storage, None);
        let spv_ty = self.lower_type(&v.ty, layout);
        if let Some(swz) = v.swizzle {
            let loaded = self.emit_load(spv_ty, ptr_id, v.storage, v.align, v.non_uniform);
            let res = self.extract_swizzle(loaded, &v.ty, &swz);
            return res;
        }
        let loaded = self.emit_load(spv_ty, ptr_id, v.storage, v.align, v.non_uniform);
        let mut out = Val::rvalue(v.ty, loaded);
        out.non_uniform = v.non_uniform;
        out
    }

    pub fn emit_load(&mut self, ty: u32, ptr: u32, storage: u32, align: u32, non_uni: bool) -> u32 {
        let mut ops = vec![ptr];
        if storage == spirv::SC_PHYSICAL_STORAGE_BUFFER {
            ops.push(spirv::MEM_OP_ALIGNED);
            ops.push(align.max(1));
        }
        let id = self.emit_inst(spirv::OP_LOAD, ty, ops);
        if non_uni {
            self.mark_non_uniform(id, storage);
        }
        id
    }

    pub fn emit_store(&mut self, dst: &Val, mut value_id: u32) {
        let Some(ptr_id) = dst.ptr_id else { return };
        if let Some(dst_ptr_ty) = dst.ptr_ty {
            if let Some(dst_pointee) = self.module.type_of_ptr_pointee(dst_ptr_ty) {
                value_id = self.adapt_composite_type(value_id, &dst.ty, dst_pointee);
            }
        }
        if let Some(swz) = &dst.swizzle {
            let spv_ty = self.lower_type(&dst.ty, storage_mem_layout(dst.storage, None));
            let old = self.emit_load(spv_ty, ptr_id, dst.storage, dst.align, dst.non_uniform);
            let updated = self.insert_swizzle(old, &dst.ty, swz, value_id);
            let mut ops = vec![ptr_id, updated];
            if dst.storage == spirv::SC_PHYSICAL_STORAGE_BUFFER {
                ops.push(spirv::MEM_OP_ALIGNED);
                ops.push(dst.align.max(1));
            }
            self.emit_void(spirv::OP_STORE, ops);
            return;
        }
        let mut ops = vec![ptr_id, value_id];
        if dst.storage == spirv::SC_PHYSICAL_STORAGE_BUFFER {
            ops.push(spirv::MEM_OP_ALIGNED);
            ops.push(dst.align.max(1));
        }
        self.emit_void(spirv::OP_STORE, ops);
    }

    pub fn mark_non_uniform(&mut self, id: u32, storage: u32) {
        self.module.add_cap(spirv::CAP_SHADER_NON_UNIFORM);
        self.module.add_ext("SPV_EXT_descriptor_indexing");
        match storage {
            spirv::SC_UNIFORM_CONSTANT => {
                self.module.add_cap(spirv::CAP_SAMPLED_IMAGE_ARRAY_NON_UNIFORM);
                self.module.add_cap(spirv::CAP_STORAGE_IMAGE_ARRAY_NON_UNIFORM);
            }
            spirv::SC_STORAGE_BUFFER => {
                self.module.add_cap(spirv::CAP_STORAGE_BUFFER_ARRAY_NON_UNIFORM);
            }
            spirv::SC_UNIFORM => {
                self.module.add_cap(spirv::CAP_UNIFORM_BUFFER_ARRAY_NON_UNIFORM);
            }
            _ => {}
        }
        self.module.decorate(id, spirv::DEC_NON_UNIFORM, Vec::new());
    }

    fn emit_int_lit(&mut self, v: u64, suf: NumSuffix) -> Val {
        let sk = match suf {
            NumSuffix::U => ScalarKind::U32,
            NumSuffix::I64 => ScalarKind::I64,
            NumSuffix::U64 => ScalarKind::U64,
            NumSuffix::I16 => ScalarKind::I16,
            NumSuffix::U16 => ScalarKind::U16,
            NumSuffix::I8 => ScalarKind::I8,
            NumSuffix::U8 => ScalarKind::U8,
            _ => ScalarKind::I32,
        };
        let ty = self.lower_type(&SemType::Scalar(sk), None);
        let id = self.module.const_scalar_bits(ty, v, sk.byte_size() == 8);
        Val::rvalue(SemType::Scalar(sk), id)
    }

    fn emit_float_lit(&mut self, f: f64, suf: NumSuffix) -> Val {
        let sk = match suf {
            NumSuffix::F64 => ScalarKind::F64,
            NumSuffix::F16 => ScalarKind::F16,
            _ => ScalarKind::F32,
        };
        let ty = self.lower_type(&SemType::Scalar(sk), None);
        let id = match sk {
            ScalarKind::F32 => self.module.const_f32(f as f32),
            ScalarKind::F64 => self.module.const_scalar_bits(ty, f.to_bits(), true),
            ScalarKind::F16 => {
                let bits = crate::emit_decl::f32_to_f16(f as f32) as u64;
                self.module.const_scalar_bits(ty, bits, false)
            }
            _ => self.module.const_f32(f as f32),
        };
        Val::rvalue(SemType::Scalar(sk), id)
    }

    fn emit_ident(&mut self, name: &str, sp: crate::diag::Span) -> Val {
        if let Some(v) = self.lookup_var(name) {
            if let Some(cid) = v.const_id {
                return Val::rvalue(v.ty, cid);
            }
            return Val::lvalue(v.ty, v.ptr_id, v.ptr_ty, v.storage, v.align);
        }
        if let Some((var_id, _ptr_ty, field_idx, fty, sc, _ro)) = self.anon_fields.get(name).cloned() {
            let layout = storage_mem_layout(sc, None);
            let f_spv = self.lower_type(&fty, layout);
            let f_ptr_ty = self.module.ty_ptr(sc, f_spv);
            let idx_c = self.module.const_u32(field_idx);
            let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, f_ptr_ty, vec![var_id, idx_c]);
            return Val::lvalue(fty, chain, f_ptr_ty, sc, 0);
        }
        if let Some(b) = self.lookup_builtin_const(name) {
            return b;
        }
        if let Some(sym) = self.get_or_create_builtin(name) {
            return Val::lvalue(sym.ty, sym.ptr_id, sym.ptr_ty, sym.storage, sym.align);
        }
        self.err(sp, format!("undeclared identifier '{name}'"));
        let id = self.module.const_f32(0.0);
        Val::rvalue(SemType::Scalar(ScalarKind::F32), id)
    }

    fn emit_unary(&mut self, op: UnaryOp, inner: &Expr) -> Val {
        match op {
            UnaryOp::Inc | UnaryOp::Dec => {
                let lhs = self.emit_expr(inner);
                let old = self.load_val(lhs.clone());
                let one = self.const_one(&old.ty);
                let next = self.emit_bin_vals(
                    if op == UnaryOp::Inc { crate::ast::BinOp::Add } else { crate::ast::BinOp::Sub },
                    old,
                    one,
                );
                self.emit_store(&lhs, next.id);
                next
            }
            UnaryOp::Pos => self.emit_rvalue(inner),
            UnaryOp::Neg => {
                let v = self.emit_rvalue(inner);
                let ty_id = self.lower_type(&v.ty, None);
                let opcode = if v.ty.is_float() { spirv::OP_F_NEGATE } else { spirv::OP_S_NEGATE };
                let id = self.emit_inst(opcode, ty_id, vec![v.id]);
                Val::rvalue(v.ty, id)
            }
            UnaryOp::Not => {
                let v = self.emit_rvalue(inner);
                let b = self.coerce_to(v, &SemType::Scalar(ScalarKind::Bool));
                let ty_id = self.module.ty_bool();
                let id = self.emit_inst(spirv::OP_LOGICAL_NOT, ty_id, vec![b]);
                Val::rvalue(SemType::Scalar(ScalarKind::Bool), id)
            }
            UnaryOp::BitNot => {
                let v = self.emit_rvalue(inner);
                let ty_id = self.lower_type(&v.ty, None);
                let id = self.emit_inst(spirv::OP_NOT, ty_id, vec![v.id]);
                Val::rvalue(v.ty, id)
            }
        }
    }

    fn emit_postfix(&mut self, op: UnaryOp, inner: &Expr) -> Val {
        let lhs = self.emit_expr(inner);
        let old = self.load_val(lhs.clone());
        let one = self.const_one(&old.ty);
        let next = self.emit_bin_vals(
            if op == UnaryOp::Inc { crate::ast::BinOp::Add } else { crate::ast::BinOp::Sub },
            old.clone(),
            one,
        );
        self.emit_store(&lhs, next.id);
        old
    }

    fn emit_assign(&mut self, op: AssignOp, lhs_e: &Expr, rhs_e: &Expr) -> Val {
        let lhs = self.emit_expr(lhs_e);
        let rhs = self.emit_rvalue(rhs_e);
        let target_ty = if let Some(swz) = &lhs.swizzle {
            let sk = lhs.ty.scalar_kind().unwrap_or(ScalarKind::F32);
            if swz.len() == 1 {
                SemType::Scalar(sk)
            } else {
                SemType::Vec { scalar: sk, count: swz.len() as u32 }
            }
        } else {
            lhs.ty.clone()
        };
        let final_val = if op == AssignOp::Set {
            let cid = self.coerce_to(rhs, &target_ty);
            Val::rvalue(target_ty.clone(), cid)
        } else {
            let bop = match op {
                AssignOp::Add => crate::ast::BinOp::Add,
                AssignOp::Sub => crate::ast::BinOp::Sub,
                AssignOp::Mul => crate::ast::BinOp::Mul,
                AssignOp::Div => crate::ast::BinOp::Div,
                AssignOp::Mod => crate::ast::BinOp::Mod,
                AssignOp::Shl => crate::ast::BinOp::Shl,
                AssignOp::Shr => crate::ast::BinOp::Shr,
                AssignOp::And => crate::ast::BinOp::BitAnd,
                AssignOp::Or => crate::ast::BinOp::BitOr,
                AssignOp::Xor => crate::ast::BinOp::BitXor,
                AssignOp::Set => unreachable!(),
            };
            let old = self.load_val(lhs.clone());
            let computed = self.emit_bin_vals(bop, old, rhs);
            let cid = self.coerce_to(computed, &target_ty);
            Val::rvalue(target_ty.clone(), cid)
        };
        self.emit_store(&lhs, final_val.id);
        final_val
    }

    fn emit_ternary(&mut self, cond_e: &Expr, then_e: &Expr, else_e: &Expr) -> Val {
        let c = self.emit_rvalue(cond_e);
        let cbool = self.coerce_to(c, &SemType::Scalar(ScalarKind::Bool));
        let t = self.emit_rvalue(then_e);
        let f = self.emit_rvalue(else_e);
        let res_ty = self.common_type(&t.ty, &f.ty);
        let tid = self.coerce_to(t, &res_ty);
        let fid = self.coerce_to(f, &res_ty);
        let spv_ty = self.lower_type(&res_ty, None);
        let id = self.emit_inst(spirv::OP_SELECT, spv_ty, vec![cbool, tid, fid]);
        Val::rvalue(res_ty, id)
    }

    fn emit_index(&mut self, base_e: &Expr, idx_e: &Expr) -> Val {
        let base = self.emit_expr(base_e);
        let idx = self.emit_rvalue(idx_e);
        let non_uni = base.non_uniform || idx.non_uniform;
        let idx_i = if idx.ty.is_int() {
            idx.id
        } else {
            self.coerce_to(idx, &SemType::Scalar(ScalarKind::I32))
        };
        match &base.ty {
            SemType::Array { elem, .. } => {
                let elem_ty = elem.as_ref().clone();
                if let Some(ptr) = base.ptr_id {
                    let layout = storage_mem_layout(base.storage, None);
                    let e_spv = self.lower_type(&elem_ty, layout);
                    let e_ptr_ty = self.module.ty_ptr(base.storage, e_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, e_ptr_ty, vec![ptr, idx_i]);
                    if non_uni && elem_ty.is_opaque_descriptor() {
                        self.mark_non_uniform(chain, base.storage);
                    }
                    let mut out = Val::lvalue(elem_ty, chain, e_ptr_ty, base.storage, base.align);
                    out.non_uniform = non_uni;
                    out
                } else {
                    let e_spv = self.lower_type(&elem_ty, None);
                    let base_spv = self.lower_type(&base.ty, None);
                    let (loc, lptr) = self.alloc_local(base_spv, "");
                    self.emit_void(spirv::OP_STORE, vec![loc, base.id]);
                    let e_ptr_ty = self.module.ty_ptr(spirv::SC_FUNCTION, e_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, e_ptr_ty, vec![loc, idx_i]);
                    let _ = lptr;
                    Val::lvalue(elem_ty, chain, e_ptr_ty, spirv::SC_FUNCTION, 0)
                }
            }
            SemType::Mat { scalar, rows, .. } => {
                let col_ty = SemType::Vec { scalar: *scalar, count: *rows };
                if let Some(ptr) = base.ptr_id {
                    let c_spv = self.lower_type(&col_ty, storage_mem_layout(base.storage, None));
                    let c_ptr = self.module.ty_ptr(base.storage, c_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, c_ptr, vec![ptr, idx_i]);
                    Val::lvalue(col_ty, chain, c_ptr, base.storage, base.align)
                } else {
                    let c_spv = self.lower_type(&col_ty, None);
                    let base_spv = self.lower_type(&base.ty, None);
                    let (loc, _) = self.alloc_local(base_spv, "");
                    self.emit_void(spirv::OP_STORE, vec![loc, base.id]);
                    let c_ptr = self.module.ty_ptr(spirv::SC_FUNCTION, c_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, c_ptr, vec![loc, idx_i]);
                    Val::lvalue(col_ty, chain, c_ptr, spirv::SC_FUNCTION, 0)
                }
            }
            SemType::Vec { scalar, .. } => {
                let s_ty = SemType::Scalar(*scalar);
                if let Some(ptr) = base.ptr_id {
                    let s_spv = self.lower_type(&s_ty, storage_mem_layout(base.storage, None));
                    let s_ptr = self.module.ty_ptr(base.storage, s_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, s_ptr, vec![ptr, idx_i]);
                    Val::lvalue(s_ty, chain, s_ptr, base.storage, base.align)
                } else {
                    let s_spv = self.lower_type(&s_ty, None);
                    let id = self.emit_inst(spirv::OP_VECTOR_EXTRACT_DYNAMIC, s_spv, vec![base.id, idx_i]);
                    Val::rvalue(s_ty, id)
                }
            }
            _ => base,
        }
    }

    fn emit_member(&mut self, base_e: &Expr, name: &str, sp: crate::diag::Span) -> Val {
        let base = self.emit_expr(base_e);
        match &base.ty {
            SemType::Struct(sidx) => {
                let fields = self.structs[*sidx].fields.clone();
                if let Some((fi, f)) = fields.iter().enumerate().find(|(_, f)| f.name == name) {
                    let f_ty = f.ty.clone();
                    if let Some(ptr) = base.ptr_id {
                        let layout = storage_mem_layout(base.storage, None);
                        let f_spv = self.lower_type(&f_ty, layout);
                        let f_ptr = self.module.ty_ptr(base.storage, f_spv);
                        let idx_c = self.module.const_u32(fi as u32);
                        let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, f_ptr, vec![ptr, idx_c]);
                        return Val::lvalue(f_ty, chain, f_ptr, base.storage, base.align);
                    } else {
                        let f_spv = self.lower_type(&f_ty, None);
                        let id = self.emit_inst(
                            spirv::OP_COMPOSITE_EXTRACT,
                            f_spv,
                            vec![base.id, fi as u32],
                        );
                        return Val::rvalue(f_ty, id);
                    }
                }
                self.err(sp, format!("struct has no field '{name}'"));
                base
            }
            SemType::BufferRef(bidx) => {
                let bref = self.brefs[*bidx].clone();
                let ptr_val = self.load_val(base.clone());
                if let Some(fields) = &bref.fields {
                    if let Some((fi, f)) = fields.iter().enumerate().find(|(_, f)| f.name == name) {
                        let f_ty = f.ty.clone();
                        let f_spv = self.lower_type(&f_ty, Some(bref.mem_layout));
                        let f_ptr = self.module.ty_ptr(spirv::SC_PHYSICAL_STORAGE_BUFFER, f_spv);
                        let idx_c = self.module.const_u32(fi as u32);
                        let chain = self.emit_inst(
                            spirv::OP_ACCESS_CHAIN,
                            f_ptr,
                            vec![ptr_val.id, idx_c],
                        );
                        return Val::lvalue(
                            f_ty,
                            chain,
                            f_ptr,
                            spirv::SC_PHYSICAL_STORAGE_BUFFER,
                            bref.align,
                        );
                    }
                }
                self.err(sp, format!("buffer_reference '{}' has no field '{name}'", bref.name));
                base
            }
            SemType::Vec { .. } => {
                let Some(swz) = parse_swizzle(name) else {
                    self.err(sp, format!("invalid swizzle '.{name}'"));
                    return base;
                };
                if base.ptr_id.is_some() {
                    let mut lv = base;
                    lv.swizzle = Some(swz);
                    lv
                } else {
                    self.extract_swizzle(base.id, &base.ty, &swz)
                }
            }
            _ => {
                self.err(sp, format!("type has no member '{name}'"));
                base
            }
        }
    }

    fn emit_call(&mut self, callee: &Expr, args: &[Expr], sp: crate::diag::Span) -> Val {
        if let ExprKind::Member { base, name } = &callee.kind {
            if name == "length" && args.is_empty() {
                let bv = self.emit_expr(base);
                return self.emit_length_method(bv, sp);
            }
        }
        let ExprKind::Ident(name) = &callee.kind else {
            self.err(sp, "invalid call target".into());
            return Val::rvalue(SemType::Scalar(ScalarKind::F32), self.module.const_f32(0.0));
        };
        if let Some(fsym) = self.funcs.get(name).cloned() {
            let mut arg_ids = Vec::with_capacity(args.len());
            let mut out_writebacks: Vec<(Val, u32)> = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let (pty, is_in, is_out) = fsym
                    .params
                    .get(i)
                    .cloned()
                    .unwrap_or((SemType::Scalar(ScalarKind::F32), true, false));
                if is_out {
                    let av = self.emit_expr(a);
                    if av.storage == spirv::SC_FUNCTION && av.swizzle.is_none() && av.ptr_id.is_some() {
                        arg_ids.push(av.ptr_id.unwrap());
                    } else {
                        let base_spv = self.lower_type(&pty, None);
                        let (tmp, _) = self.alloc_local(base_spv, "");
                        if is_in {
                            let loaded = self.load_val(av.clone());
                            let cid = self.coerce_to(loaded, &pty);
                            self.emit_void(spirv::OP_STORE, vec![tmp, cid]);
                        }
                        arg_ids.push(tmp);
                        out_writebacks.push((av, tmp));
                    }
                } else {
                    let rv = self.emit_rvalue(a);
                    let cid = self.coerce_to(rv, &pty);
                    arg_ids.push(cid);
                }
            }
            let ret_spv = self.lower_type(&fsym.ret_ty, None);
            let mut ops = vec![fsym.id];
            ops.extend_from_slice(&arg_ids);
            // SPIR-V OpFunctionCall always carries a ResultType and ResultId, even for void.
            let res_id = self.emit_inst(spirv::OP_FUNCTION_CALL, ret_spv, ops);
            for (dst, tmp) in out_writebacks {
                let base_spv = self.lower_type(&dst.ty, None);
                let val = self.emit_load(base_spv, tmp, spirv::SC_FUNCTION, 0, false);
                self.emit_store(&dst, val);
            }
            return Val::rvalue(fsym.ret_ty, res_id);
        }
        self.emit_builtin_call(name, args, sp)
    }

    fn emit_length_method(&mut self, base: Val, sp: crate::diag::Span) -> Val {
        let i32_ty = self.module.ty_int(32, true);
        match base.ty {
            SemType::Array { len: Some(n), .. } => {
                Val::rvalue(SemType::Scalar(ScalarKind::I32), self.module.const_i32(n as i32))
            }
            SemType::Array { len: None, .. } => {
                if let Some(_ptr) = base.ptr_id {
                    let id = self.module.const_i32(0);
                    let _ = i32_ty;
                    self.err(sp, "unsized array .length() requires parent block struct; use array_length helper".into());
                    Val::rvalue(SemType::Scalar(ScalarKind::I32), id)
                } else {
                    Val::rvalue(SemType::Scalar(ScalarKind::I32), self.module.const_i32(0))
                }
            }
            SemType::Vec { count, .. } => {
                Val::rvalue(SemType::Scalar(ScalarKind::I32), self.module.const_i32(count as i32))
            }
            SemType::Mat { cols, .. } => {
                Val::rvalue(SemType::Scalar(ScalarKind::I32), self.module.const_i32(cols as i32))
            }
            _ => Val::rvalue(SemType::Scalar(ScalarKind::I32), self.module.const_i32(0)),
        }
    }
}

fn storage_mem_layout(storage: u32, explicit: Option<crate::reflect::MemLayout>) -> Option<crate::reflect::MemLayout> {
    if explicit.is_some() {
        return explicit;
    }
    match storage {
        spirv::SC_UNIFORM => Some(crate::reflect::MemLayout::Std140),
        spirv::SC_STORAGE_BUFFER | spirv::SC_PUSH_CONSTANT => Some(crate::reflect::MemLayout::Std430),
        _ => None,
    }
}

pub fn parse_swizzle(name: &str) -> Option<Vec<u32>> {
    if name.is_empty() || name.len() > 4 {
        return None;
    }
    let mut out = Vec::with_capacity(name.len());
    for b in name.bytes() {
        let idx = match b {
            b'x' | b'r' | b's' => 0,
            b'y' | b'g' | b't' => 1,
            b'z' | b'b' | b'p' => 2,
            b'w' | b'a' | b'q' => 3,
            _ => return None,
        };
        out.push(idx);
    }
    Some(out)
}
