//! Expression lowering: literals, variables, indexing, swizzles, constructors, calls, assignments.
use crate::ast::BinOp;
use crate::ast::{AssignOp, Expr, ExprKind, UnaryOp};
use crate::emit::{Emitter, Val};
use crate::lexer::NumSuffix;
use crate::reflect::ScalarKind;
use crate::ir::TypeDef;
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
                // The number itself is marked too, as a copy of its own: the same number may be used elsewhere without it.
                let v = self.emit_rvalue(inner);
                let ty = self.lower_type(&v.ty, None);
                let id = self.emit_inst(spirv::OP_COPY_OBJECT, ty, vec![v.id]);
                self.mark_non_uniform(id, spirv::SC_FUNCTION);
                let mut v = Val::rvalue(v.ty, id);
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
            ExprKind::Binary { op, lhs, rhs } if matches!(op, BinOp::LogAnd | BinOp::LogOr) => self.emit_and_or(*op == BinOp::LogAnd, lhs, rhs),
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
        let spv_ty = self.pointee(&v);
        if let Some(swz) = v.swizzle {
            let loaded = self.emit_load(spv_ty, ptr_id, v.storage, v.align, v.non_uniform);
            let res = self.extract_swizzle(loaded, &v.ty, &swz);
            return res;
        }
        let loaded = self.emit_load(spv_ty, ptr_id, v.storage, v.align, v.non_uniform);
        // A value outside memory has no layout, so that all values of one type are the same type.
        let loaded = match v.ty {
            SemType::Struct(_) | SemType::Array { len: Some(_), .. } => {
                let plain = self.lower_type(&v.ty, None);
                self.adapt_composite_type(loaded, &v.ty, plain)
            }
            _ => loaded,
        };
        let mut out = Val::rvalue(v.ty, loaded);
        out.non_uniform = v.non_uniform;
        out
    }

    /// The type behind a pointer, just as the pointer has it. Layouts make types with the same fields different.
    fn pointee(&mut self, v: &Val) -> u32 {
        match v.ptr_ty.and_then(|p| self.module.type_of_ptr_pointee(p)) {
            Some(ty) => ty,
            None => self.lower_type(&v.ty, storage_mem_layout(v.storage, None)),
        }
    }

    /// The type and the alignment of a member, element, column or component of what a pointer points to.
    fn part_of(&mut self, ptr_ty: Option<u32>, member: u32, align: u32) -> Option<(u32, u32)> {
        let ty = self.module.type_of_ptr_pointee(ptr_ty?)?;
        let (part, step) = match self.module.type_by_id.get(&ty)? {
            TypeDef::Struct { members, .. } => {
                (*members.get(member as usize)?, self.module.member_offset(ty, member).unwrap_or(0))
            }
            TypeDef::Array { elem, stride, .. } | TypeDef::RuntimeArray { elem, stride } => (*elem, stride.unwrap_or(0)),
            TypeDef::Matrix { col_ty: elem, .. } | TypeDef::Vector { elem, .. } => {
                let mut one = *elem;
                if let Some(TypeDef::Vector { elem, .. }) = self.module.type_by_id.get(&one) {
                    one = *elem;
                }
                let width = match self.module.type_by_id.get(&one) {
                    Some(TypeDef::Int { width, .. } | TypeDef::Float { width }) => *width / 8,
                    _ => 4,
                };
                (*elem, width)
            }
            _ => return None,
        };
        let step_align = if step == 0 { align } else { 1 << step.trailing_zeros() };
        Some((part, align.min(step_align)))
    }

    /// An expression as a place in memory. One component of a vector gets its own pointer.
    pub fn emit_place(&mut self, e: &Expr) -> Val {
        let v = self.emit_expr(e);
        let (Some(ptr), Some(&[one]), Some(sk)) = (v.ptr_id, v.swizzle.as_deref(), v.ty.scalar_kind()) else {
            return v;
        };
        let ty = SemType::Scalar(sk);
        let (spv, align) = self.part_or(&v, 0, &ty);
        let ptr_ty = self.module.ty_ptr(v.storage, spv);
        let number = self.module.const_u32(one);
        let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, ptr_ty, vec![ptr, number]);
        Val::lvalue(ty, chain, ptr_ty, v.storage, align)
    }

    fn part_or(&mut self, base: &Val, member: u32, ty: &SemType) -> (u32, u32) {
        match self.part_of(base.ptr_ty, member, base.align) {
            Some(part) => part,
            None => (self.lower_type(ty, storage_mem_layout(base.storage, None)), base.align),
        }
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
            let spv_ty = self.pointee(dst);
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
            let mut lv = Val::lvalue(v.ty, v.ptr_id, v.ptr_ty, v.storage, v.align);
            lv.non_uniform = v.non_uniform;
            return lv;
        }
        if let Some((var_id, ptr_ty, field_idx, fty, sc, _ro)) = self.anon_fields.get(name).cloned() {
            let f_spv = match self.part_of(Some(ptr_ty), field_idx, 0) {
                Some((ty, _)) => ty,
                None => self.lower_type(&fty, storage_mem_layout(sc, None)),
            };
            let f_ptr_ty = self.module.ty_ptr(sc, f_spv);
            let idx_c = self.module.const_u32(field_idx);
            let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, f_ptr_ty, vec![var_id, idx_c]);
            let mut lv = Val::lvalue(fty.clone(), chain, f_ptr_ty, sc, 0);
            if matches!(fty, SemType::Array { len: None, .. }) {
                lv.parent_ptr = Some((var_id, field_idx));
            }
            return lv;
        }
        if let Some(b) = self.lookup_builtin_const(name) {
            return b;
        }
        if let Some(sym) = self.get_or_create_builtin(name) {
            if let Some(cid) = sym.const_id {
                return Val::rvalue(sym.ty, cid);
            }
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
                if let SemType::Mat { scalar, cols, rows } = v.ty {
                    let col_ty = SemType::Vec { scalar, count: rows };
                    let col_spv = self.lower_type(&col_ty, None);
                    let mat_spv = self.lower_type(&v.ty, None);
                    let mut out_cols = Vec::with_capacity(cols as usize);
                    for c in 0..cols {
                        let col = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, col_spv, vec![v.id, c]);
                        out_cols.push(self.emit_inst(spirv::OP_F_NEGATE, col_spv, vec![col]));
                    }
                    let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, mat_spv, out_cols);
                    return Val::rvalue(v.ty, id);
                }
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

    /// Only the side that is chosen may do anything: the other one may follow an address that isn't there.
    fn emit_ternary(&mut self, cond_e: &Expr, then_e: &Expr, else_e: &Expr) -> Val {
        let c = self.emit_rvalue(cond_e);
        let cbool = self.coerce_to(c, &SemType::Scalar(ScalarKind::Bool));
        let (t, f) = self.emit_choice(cbool, |e| e.emit_rvalue(then_e), |e| e.emit_rvalue(else_e));
        let res_ty = self.common_type(&t.ty, &f.ty);
        let tid = self.coerce_to(t, &res_ty);
        let fid = self.coerce_to(f, &res_ty);
        let spv_ty = self.lower_type(&res_ty, None);
        let id = self.emit_inst(spirv::OP_SELECT, spv_ty, vec![cbool, tid, fid]);
        Val::rvalue(res_ty, id)
    }

    /// `&&` and `||`. The right side only happens if the left one leaves the answer open.
    pub(crate) fn emit_and_or(&mut self, is_and: bool, lhs: &Expr, rhs: &Expr) -> Val {
        let bool_ty = SemType::Scalar(ScalarKind::Bool);
        let l = self.emit_rvalue(lhs);
        let a = self.coerce_to(l, &bool_ty);
        let known = self.module.const_bool(!is_and);
        let right = |e: &mut Self| {
            let r = e.emit_rvalue(rhs);
            Val::rvalue(SemType::Scalar(ScalarKind::Bool), e.coerce_to(r, &SemType::Scalar(ScalarKind::Bool)))
        };
        let left = |_: &mut Self| Val::rvalue(SemType::Scalar(ScalarKind::Bool), known);
        let blocks = self.cur_func.as_ref().map_or(0, |f| f.blocks.len());
        let (t, f) = if is_and { self.emit_choice(a, right, left) } else { self.emit_choice(a, left, right) };
        let spv = self.module.ty_bool();
        let is_simple = self.cur_func.as_ref().map_or(0, |f| f.blocks.len()) == blocks;
        let id = match (is_simple, is_and) {
            (true, true) => self.emit_inst(spirv::OP_LOGICAL_AND, spv, vec![a, t.id]),
            (true, false) => self.emit_inst(spirv::OP_LOGICAL_OR, spv, vec![a, f.id]),
            _ => self.emit_inst(spirv::OP_SELECT, spv, vec![a, t.id, f.id]),
        };
        Val::rvalue(bool_ty, id)
    }

    /// Works out one of two values. Where both are harmless, both are worked out, which is faster than a jump.
    fn emit_choice(&mut self, cond: u32, then_side: impl FnOnce(&mut Self) -> Val, else_side: impl FnOnce(&mut Self) -> Val) -> (Val, Val) {
        if !self.has_open_block() {
            return (then_side(self), else_side(self));
        }
        let head = self.cur_block.unwrap_or(0);
        let then_bb = self.new_block();
        self.switch_block(then_bb);
        let t = then_side(self);
        let then_end = self.cur_block;
        let else_bb = self.new_block();
        self.switch_block(else_bb);
        let f = else_side(self);
        let else_end = self.cur_block;
        // Loads that say how they are aligned follow addresses.
        let is_harmless = |i: &crate::ir::Inst| crate::opt::is_pure_op(i.op) || (i.op == spirv::OP_LOAD && i.ops.len() == 1)
            || matches!(i.op, spirv::OP_ACCESS_CHAIN | spirv::OP_CONVERT_PTR_TO_U | spirv::OP_CONVERT_U_TO_PTR);
        let func = self.cur_func.as_mut().expect("active func");
        if func.blocks.len() == else_bb + 1 && else_bb == then_bb + 1 && func.blocks[then_bb..].iter().all(|b| b.insts.iter().all(is_harmless)) {
            for block in func.blocks.split_off(then_bb) {
                func.blocks[head].insts.extend(block.insts);
            }
            self.switch_block(head);
            return (t, f);
        }
        let merge_bb = self.new_block();
        let (then_id, else_id, merge_id) = (self.block_id(then_bb), self.block_id(else_bb), self.block_id(merge_bb));
        self.switch_block(head);
        self.emit_void(spirv::OP_SELECTION_MERGE, vec![merge_id, 0]);
        self.emit_void(spirv::OP_BRANCH_CONDITIONAL, vec![cond, then_id, else_id]);
        let mut rooms = Vec::with_capacity(2);
        for (value, end) in [(&t, then_end), (&f, else_end)] {
            let ty = self.lower_type(&value.ty, None);
            let (room, _) = self.alloc_local(ty, "");
            self.cur_block = end;
            self.emit_void(spirv::OP_STORE, vec![room, value.id]);
            self.emit_void(spirv::OP_BRANCH, vec![merge_id]);
            rooms.push((room, ty));
        }
        self.switch_block(merge_bb);
        let mut load = |value: Val, (room, ty): (u32, u32)| {
            let mut out = Val::rvalue(value.ty.clone(), self.emit_inst(spirv::OP_LOAD, ty, vec![room]));
            out.non_uniform = value.non_uniform;
            out
        };
        (load(t, rooms[0]), load(f, rooms[1]))
    }

    fn emit_index(&mut self, base_e: &Expr, idx_e: &Expr) -> Val {
        let base = self.emit_expr(base_e);
        let idx = self.emit_rvalue(idx_e);
        let non_uni = base.non_uniform || idx.non_uniform;
        let idx_i = if idx.ty.is_int() {
            idx.id
        } else {
            self.coerce_to(idx.clone(), &SemType::Scalar(ScalarKind::I32))
        };
        match base.ty.clone() {
            SemType::BufferRef(bidx) => {
                let bref = self.brefs[bidx].clone();
                let ptr_val = self.load_val(base);
                let stride = self.bref_stride(bidx);
                let u64_ty = self.module.ty_int(64, false);
                let base_addr = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![ptr_val.id]);
                let idx_u64 = if idx.ty.is_unsigned_int() {
                    self.coerce_to(idx, &SemType::Scalar(ScalarKind::U64))
                } else {
                    let s64 = self.coerce_to(idx, &SemType::Scalar(ScalarKind::I64));
                    self.emit_inst(spirv::OP_BITCAST, u64_ty, vec![s64])
                };
                let st_c = self.module.const_scalar_bits(u64_ty, stride as u64, true);
                let off = self.emit_inst(spirv::OP_I_MUL, u64_ty, vec![idx_u64, st_c]);
                let addr = self.emit_inst(spirv::OP_I_ADD, u64_ty, vec![base_addr, off]);
                let ptr_ty = bref.spv_ptr_ty;
                let elem_ptr = self.emit_inst(spirv::OP_CONVERT_U_TO_PTR, ptr_ty, vec![addr]);
                let s_idx = self.bref_struct_sem(bref.spv_struct_id, bidx);
                let mut lv = Val::lvalue(
                    s_idx,
                    elem_ptr,
                    ptr_ty,
                    spirv::SC_PHYSICAL_STORAGE_BUFFER,
                    bref.align,
                );
                lv.non_uniform = non_uni;
                lv
            }
            SemType::Array { elem, .. } => {
                let elem_ty = elem.as_ref().clone();
                if let Some(ptr) = base.ptr_id {
                    let (e_spv, align) = self.part_or(&base, 0, &elem_ty);
                    let e_ptr_ty = self.module.ty_ptr(base.storage, e_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, e_ptr_ty, vec![ptr, idx_i]);
                    if non_uni
                        && (elem_ty.is_opaque_descriptor()
                            || matches!(base.storage, spirv::SC_STORAGE_BUFFER | spirv::SC_UNIFORM))
                    {
                        self.mark_non_uniform(chain, base.storage);
                    }
                    let mut out = Val::lvalue(elem_ty, chain, e_ptr_ty, base.storage, align);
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
                let col_ty = SemType::Vec { scalar, count: rows };
                if let Some(ptr) = base.ptr_id {
                    let (c_spv, align) = self.part_or(&base, 0, &col_ty);
                    let c_ptr = self.module.ty_ptr(base.storage, c_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, c_ptr, vec![ptr, idx_i]);
                    Val::lvalue(col_ty, chain, c_ptr, base.storage, align)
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
                let s_ty = SemType::Scalar(scalar);
                if let Some(swz) = &base.swizzle {
                    let mapped = self.module.const_u32(swz.first().copied().unwrap_or(0));
                    let (s_spv, align) = self.part_or(&base, 0, &s_ty);
                    if let (Some(ptr), Some(k)) = (base.ptr_id, self.module.const_value_u32(idx_i)) {
                        let comp = swz.get(k as usize).copied().unwrap_or(0);
                        let ci = self.module.const_u32(comp);
                        let s_ptr = self.module.ty_ptr(base.storage, s_spv);
                        let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, s_ptr, vec![ptr, ci]);
                        return Val::lvalue(s_ty, chain, s_ptr, base.storage, align);
                    }
                    let _ = mapped;
                    let loaded = self.load_val(base);
                    let id = self.emit_inst(spirv::OP_VECTOR_EXTRACT_DYNAMIC, s_spv, vec![loaded.id, idx_i]);
                    return Val::rvalue(s_ty, id);
                }
                if let Some(ptr) = base.ptr_id {
                    let (s_spv, align) = self.part_or(&base, 0, &s_ty);
                    let s_ptr = self.module.ty_ptr(base.storage, s_spv);
                    let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, s_ptr, vec![ptr, idx_i]);
                    Val::lvalue(s_ty, chain, s_ptr, base.storage, align)
                } else {
                    let s_spv = self.lower_type(&s_ty, None);
                    let id = self.emit_inst(spirv::OP_VECTOR_EXTRACT_DYNAMIC, s_spv, vec![base.id, idx_i]);
                    Val::rvalue(s_ty, id)
                }
            }
            _ => base,
        }
    }

    pub fn bref_stride(&self, bidx: usize) -> u32 {
        let bref = &self.brefs[bidx];
        let Some(fields) = &bref.fields else { return bref.align.max(4) };
        let info = crate::types::StructInfo { name: bref.name.clone(), fields: fields.clone() };
        let sl = crate::types::compute_struct_layout(&info, bref.mem_layout, &self.structs, &self.brefs, 0);
        crate::types::round_up(sl.size.max(1), bref.align.max(sl.align).max(1))
    }

    fn bref_struct_sem(&mut self, _sid: u32, bidx: usize) -> SemType {
        let bref = self.brefs[bidx].clone();
        let name = format!("__bref_elem_{}", bref.name);
        if let Some(&idx) = self.struct_by_name.get(&name) {
            return SemType::Struct(idx);
        }
        let idx = self.structs.len();
        self.structs.push(crate::types::StructInfo {
            name: name.clone(),
            fields: bref.fields.unwrap_or_default(),
        });
        self.struct_by_name.insert(name, idx);
        // Point this struct's decorated layout to the buffer_reference's exact struct ID.
        let key_rule = match bref.mem_layout {
            crate::reflect::MemLayout::Std140 => 1,
            crate::reflect::MemLayout::Std430 => 2,
            crate::reflect::MemLayout::Scalar => 3,
        };
        self.struct_spv.insert((idx, key_rule), bref.spv_struct_id);
        SemType::Struct(idx)
    }

    fn emit_member(&mut self, base_e: &Expr, name: &str, sp: crate::diag::Span) -> Val {
        let base = self.emit_expr(base_e);
        match &base.ty {
            SemType::Struct(sidx) => {
                let fields = self.structs[*sidx].fields.clone();
                if let Some((fi, f)) = fields.iter().enumerate().find(|(_, f)| f.name == name) {
                    let f_ty = f.ty.clone();
                    if let Some(ptr) = base.ptr_id {
                        let (f_spv, align) = self.part_or(&base, fi as u32, &f_ty);
                        let f_ptr = self.module.ty_ptr(base.storage, f_spv);
                        let idx_c = self.module.const_u32(fi as u32);
                        let chain = self.emit_inst(spirv::OP_ACCESS_CHAIN, f_ptr, vec![ptr, idx_c]);
                        let mut lv = Val::lvalue(f_ty.clone(), chain, f_ptr, base.storage, align);
                        if matches!(f_ty, SemType::Array { len: None, .. }) {
                            lv.parent_ptr = Some((ptr, fi as u32));
                        }
                        return lv;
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
                        let part = self.part_of(Some(bref.spv_ptr_ty), fi as u32, bref.align);
                        let (f_spv, align) =
                            part.unwrap_or_else(|| (self.lower_type(&f_ty, Some(bref.mem_layout)), bref.align));
                        let f_ptr = self.module.ty_ptr(spirv::SC_PHYSICAL_STORAGE_BUFFER, f_spv);
                        let idx_c = self.module.const_u32(fi as u32);
                        let chain = self.emit_inst(
                            spirv::OP_ACCESS_CHAIN,
                            f_ptr,
                            vec![ptr_val.id, idx_c],
                        );
                        let mut lv = Val::lvalue(
                            f_ty.clone(),
                            chain,
                            f_ptr,
                            spirv::SC_PHYSICAL_STORAGE_BUFFER,
                            align,
                        );
                        if matches!(f_ty, SemType::Array { len: None, .. }) {
                            lv.parent_ptr = Some((ptr_val.id, fi as u32));
                        }
                        return lv;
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
                    let composed = match &base.swizzle {
                        Some(prev) => swz.into_iter().map(|i| prev.get(i as usize).copied().unwrap_or(0)).collect(),
                        None => swz,
                    };
                    let mut lv = base;
                    lv.swizzle = Some(composed);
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
        if let Some(candidates) = self.funcs.get(name).cloned() {
            let arg_vals: Vec<Val> = args.iter().map(|a| self.emit_expr(a)).collect();
            let arg_tys: Vec<SemType> = arg_vals.iter().map(effective_ty).collect();
            if let Some(fsym) = resolve_overload(&candidates, &arg_tys) {
                let mut arg_ids = Vec::with_capacity(arg_vals.len());
                let mut out_writebacks: Vec<(Val, u32)> = Vec::new();
                for (i, av) in arg_vals.into_iter().enumerate() {
                    let (pty, is_in, is_out) = fsym
                        .params
                        .get(i)
                        .cloned()
                        .unwrap_or((SemType::Scalar(ScalarKind::F32), true, false));
                    if is_out {
                        // SPIR-V takes only a whole variable here, not a part of a struct or an array.
                        let whole = matches!(args[i].kind, ExprKind::Ident(_)) && av.storage == spirv::SC_FUNCTION && av.swizzle.is_none();
                        if let (true, Some(variable)) = (whole, av.ptr_id) {
                            arg_ids.push(variable);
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
                        let rv = self.load_val(av);
                        let cid = self.coerce_to(rv, &pty);
                        arg_ids.push(cid);
                    }
                }
                let ret_spv = self.lower_type(&fsym.ret_ty, None);
                let mut ops = vec![fsym.id];
                ops.extend_from_slice(&arg_ids);
                let res_id = self.emit_inst(spirv::OP_FUNCTION_CALL, ret_spv, ops);
                for (dst, tmp) in out_writebacks {
                    let dst_ty = effective_ty(&dst);
                    let base_spv = self.lower_type(&dst_ty, None);
                    let val = self.emit_load(base_spv, tmp, spirv::SC_FUNCTION, 0, false);
                    let coerced = self.coerce_to(Val::rvalue(dst_ty.clone(), val), &dst_ty);
                    self.emit_store(&dst, coerced);
                }
                return Val::rvalue(fsym.ret_ty, res_id);
            }
            self.err(sp, format!("no matching overload for '{name}'"));
            return Val::rvalue(SemType::Scalar(ScalarKind::F32), self.module.const_f32(0.0));
        }
        self.emit_builtin_call(name, args, sp)
    }

    fn emit_length_method(&mut self, base: Val, sp: crate::diag::Span) -> Val {
        match base.ty {
            SemType::Array { len: Some(n), .. } => {
                Val::rvalue(SemType::Scalar(ScalarKind::I32), self.module.const_i32(n as i32))
            }
            SemType::Array { len: None, .. } => {
                if let Some((parent_ptr, field_idx)) = base.parent_ptr {
                    let u32_ty = self.module.ty_int(32, false);
                    let i32_ty = self.module.ty_int(32, true);
                    let ulen = self.emit_inst(spirv::OP_ARRAY_LENGTH, u32_ty, vec![parent_ptr, field_idx]);
                    let ilen = self.emit_inst(spirv::OP_BITCAST, i32_ty, vec![ulen]);
                    Val::rvalue(SemType::Scalar(ScalarKind::I32), ilen)
                } else {
                    self.err(sp, "unsized array .length() requires enclosing buffer struct".into());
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

fn effective_ty(v: &Val) -> SemType {
    if let Some(swz) = &v.swizzle {
        let sk = v.ty.scalar_kind().unwrap_or(ScalarKind::F32);
        if swz.len() == 1 {
            SemType::Scalar(sk)
        } else {
            SemType::Vec { scalar: sk, count: swz.len() as u32 }
        }
    } else {
        v.ty.clone()
    }
}

fn resolve_overload(cands: &[crate::emit::FuncSym], arg_tys: &[SemType]) -> Option<crate::emit::FuncSym> {
    if let Some(exact) = cands.iter().find(|f| {
        f.params.len() == arg_tys.len() && f.params.iter().zip(arg_tys).all(|((pt, _, _), at)| pt == at)
    }) {
        return Some(exact.clone());
    }
    let mut best: Option<(i32, &crate::emit::FuncSym)> = None;
    for f in cands {
        if f.params.len() != arg_tys.len() {
            continue;
        }
        let mut score = 0i32;
        let mut ok = true;
        for ((pt, _, _), at) in f.params.iter().zip(arg_tys) {
            if pt == at {
                continue;
            }
            if can_implicitly_convert(at, pt) {
                score += 1;
            } else {
                ok = false;
                break;
            }
        }
        if ok && best.as_ref().map_or(true, |(bs, _)| score < *bs) {
            best = Some((score, f));
        }
    }
    best.map(|(_, f)| f.clone())
}

fn can_implicitly_convert(from: &SemType, to: &SemType) -> bool {
    if from == to {
        return true;
    }
    match (from, to) {
        (SemType::Scalar(a), SemType::Scalar(b)) => {
            use ScalarKind::*;
            matches!(
                (a, b),
                (I32, U32 | F32 | F64 | I64 | U64)
                    | (U32, F32 | F64 | U64)
                    | (F32, F64)
                    | (F16, F32 | F64)
                    | (I8 | I16, I32 | I64 | F32 | F64)
                    | (U8 | U16, U32 | U64 | I32 | F32 | F64)
            )
        }
        (SemType::Vec { scalar: a, count: ca }, SemType::Vec { scalar: b, count: cb }) if ca == cb => {
            can_implicitly_convert(&SemType::Scalar(*a), &SemType::Scalar(*b))
        }
        (SemType::Mat { scalar: a, cols: c1, rows: r1 }, SemType::Mat { scalar: b, cols: c2, rows: r2 })
            if c1 == c2 && r1 == r2 =>
        {
            can_implicitly_convert(&SemType::Scalar(*a), &SemType::Scalar(*b))
        }
        _ => false,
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
