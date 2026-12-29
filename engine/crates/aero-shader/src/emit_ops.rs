//! Arithmetic, vector/matrix algebra, swizzles, constructors, and scalar/vector type coercions.
use crate::ast::{BinOp, Expr, TypeSpec};
use crate::diag::Span;
use crate::emit::{Emitter, Val};
use crate::reflect::ScalarKind;
use crate::spirv;
use crate::types::SemType;

impl<'a> Emitter<'a> {
    pub fn const_one(&mut self, ty: &SemType) -> Val {
        let sk = ty.scalar_kind().unwrap_or(ScalarKind::I32);
        let s_ty = self.lower_type(&SemType::Scalar(sk), None);
        let sid = match sk {
            ScalarKind::F32 => self.module.const_f32(1.0),
            ScalarKind::F64 => self.module.const_scalar_bits(s_ty, 1.0f64.to_bits(), true),
            ScalarKind::F16 => self.module.const_scalar_bits(s_ty, 0x3c00, false),
            _ => self.module.const_scalar_bits(s_ty, 1, sk.byte_size() == 8),
        };
        if let SemType::Vec { count, .. } = ty {
            let vty = self.lower_type(ty, None);
            let vid = self.module.const_composite(vty, vec![sid; *count as usize]);
            Val::rvalue(ty.clone(), vid)
        } else {
            Val::rvalue(SemType::Scalar(sk), sid)
        }
    }

    pub fn common_type(&self, a: &SemType, b: &SemType) -> SemType {
        if a == b {
            return a.clone();
        }
        let (sa, sb) = match (a.scalar_kind(), b.scalar_kind()) {
            (Some(x), Some(y)) => (x, y),
            _ => return a.clone(),
        };
        let s = promote_scalar(sa, sb);
        match (a, b) {
            (SemType::Mat { cols, rows, .. }, _) | (_, SemType::Mat { cols, rows, .. }) => {
                SemType::Mat { scalar: s, cols: *cols, rows: *rows }
            }
            (SemType::Vec { count, .. }, _) | (_, SemType::Vec { count, .. }) => {
                SemType::Vec { scalar: s, count: *count }
            }
            _ => SemType::Scalar(s),
        }
    }

    pub fn coerce_to(&mut self, val: Val, target: &SemType) -> u32 {
        if &val.ty == target {
            return val.id;
        }
        if let (SemType::BufferRef(_), SemType::Scalar(ScalarKind::U64)) = (&val.ty, target) {
            let u64_ty = self.module.ty_int(64, false);
            return self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![val.id]);
        }
        if let (SemType::Scalar(ScalarKind::U64), SemType::BufferRef(bi)) = (&val.ty, target) {
            let ptr_ty = self.brefs[*bi].spv_ptr_ty;
            return self.emit_inst(spirv::OP_CONVERT_U_TO_PTR, ptr_ty, vec![val.id]);
        }
        if let (SemType::BufferRef(_), SemType::Vec { scalar: ScalarKind::U32, count: 2 }) =
            (&val.ty, target)
        {
            let u64_ty = self.module.ty_int(64, false);
            let addr = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![val.id]);
            let v2_ty = self.lower_type(target, None);
            return self.emit_inst(spirv::OP_BITCAST, v2_ty, vec![addr]);
        }
        if let (SemType::Vec { scalar: ScalarKind::U32, count: 2 }, SemType::BufferRef(bi)) =
            (&val.ty, target)
        {
            let u64_ty = self.module.ty_int(64, false);
            let addr = self.emit_inst(spirv::OP_BITCAST, u64_ty, vec![val.id]);
            let ptr_ty = self.brefs[*bi].spv_ptr_ty;
            return self.emit_inst(spirv::OP_CONVERT_U_TO_PTR, ptr_ty, vec![addr]);
        }
        if let (SemType::Scalar(sk), SemType::BufferRef(bi)) = (&val.ty, target) {
            if matches!(sk, ScalarKind::I32 | ScalarKind::U32 | ScalarKind::I64) {
                let addr = self.coerce_to(val, &SemType::Scalar(ScalarKind::U64));
                let ptr_ty = self.brefs[*bi].spv_ptr_ty;
                return self.emit_inst(spirv::OP_CONVERT_U_TO_PTR, ptr_ty, vec![addr]);
            }
        }
        if let (SemType::Scalar(_), SemType::Vec { scalar, count }) = (&val.ty, target) {
            let sid = self.coerce_to(val, &SemType::Scalar(*scalar));
            let vty = self.lower_type(target, None);
            return self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, vty, vec![sid; *count as usize]);
        }
        if let (Some(src_s), Some(dst_s)) = (val.ty.scalar_kind(), target.scalar_kind()) {
            if val.ty.component_count() == target.component_count() && !matches!(target, SemType::Mat { .. }) {
                return self.emit_convert(val.id, src_s, dst_s, target);
            }
        }
        val.id
    }

    fn emit_convert(&mut self, id: u32, src: ScalarKind, dst: ScalarKind, dst_ty: &SemType) -> u32 {
        if src == dst {
            return id;
        }
        let spv_ty = self.lower_type(dst_ty, None);
        let sf = matches!(src, ScalarKind::F16 | ScalarKind::F32 | ScalarKind::F64);
        let df = matches!(dst, ScalarKind::F16 | ScalarKind::F32 | ScalarKind::F64);
        let ss = matches!(src, ScalarKind::I8 | ScalarKind::I16 | ScalarKind::I32 | ScalarKind::I64);
        let ds = matches!(dst, ScalarKind::I8 | ScalarKind::I16 | ScalarKind::I32 | ScalarKind::I64);
        if dst == ScalarKind::Bool {
            let zero = self.zero_of(dst_ty.with_scalar(src));
            let op = if sf { spirv::OP_F_ORD_NOT_EQUAL } else { spirv::OP_I_NOT_EQUAL };
            return self.emit_inst(op, spv_ty, vec![id, zero]);
        }
        if src == ScalarKind::Bool {
            let one = self.const_one(dst_ty).id;
            let zero = self.zero_of(dst_ty.clone());
            return self.emit_inst(spirv::OP_SELECT, spv_ty, vec![id, one, zero]);
        }
        let op = match (sf, df) {
            (true, true) => spirv::OP_F_CONVERT,
            (true, false) => if ds { spirv::OP_CONVERT_F_TO_S } else { spirv::OP_CONVERT_F_TO_U },
            (false, true) => if ss { spirv::OP_CONVERT_S_TO_F } else { spirv::OP_CONVERT_U_TO_F },
            (false, false) => {
                if src.byte_size() == dst.byte_size() {
                    spirv::OP_BITCAST
                } else if ds {
                    spirv::OP_S_CONVERT
                } else {
                    spirv::OP_U_CONVERT
                }
            }
        };
        self.emit_inst(op, spv_ty, vec![id])
    }

    pub fn zero_of(&mut self, ty: SemType) -> u32 {
        let spv_ty = self.lower_type(&ty, None);
        self.module.const_null(spv_ty)
    }

    /// Rebuild a struct or array value when source and destination SPIR-V layout types differ
    /// (for example copying a `std430` buffer struct into an undecorated `Function` local).
    pub fn adapt_composite_type(&mut self, val_id: u32, sem: &SemType, dst_spv_ty: u32) -> u32 {
        let src_spv_ty = self.lookup_result_type(val_id);
        let Some(src_ty) = src_spv_ty else { return val_id };
        if src_ty == dst_spv_ty {
            return val_id;
        }
        match sem {
            SemType::Struct(idx) => {
                let Some(crate::ir::TypeDef::Struct { members: dst_members, .. }) =
                    self.module.type_by_id.get(&dst_spv_ty).cloned()
                else {
                    return val_id;
                };
                let fields = self.structs[*idx].fields.clone();
                let mut rebuilt = Vec::with_capacity(fields.len());
                for (fi, f) in fields.iter().enumerate() {
                    let Some(&dm_ty) = dst_members.get(fi) else { break };
                    let sm_ty = match self.module.type_by_id.get(&src_ty) {
                        Some(crate::ir::TypeDef::Struct { members, .. }) => {
                            members.get(fi).copied().unwrap_or(dm_ty)
                        }
                        _ => dm_ty,
                    };
                    let ex = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, sm_ty, vec![val_id, fi as u32]);
                    rebuilt.push(self.adapt_composite_type(ex, &f.ty, dm_ty));
                }
                self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, dst_spv_ty, rebuilt)
            }
            SemType::Array { elem, len: Some(n) } => {
                let de_ty = match self.module.type_by_id.get(&dst_spv_ty) {
                    Some(crate::ir::TypeDef::Array { elem, .. }) => *elem,
                    _ => return val_id,
                };
                let se_ty = match self.module.type_by_id.get(&src_ty) {
                    Some(crate::ir::TypeDef::Array { elem, .. }) => *elem,
                    _ => de_ty,
                };
                let mut rebuilt = Vec::with_capacity(*n as usize);
                for k in 0..*n {
                    let ex = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, se_ty, vec![val_id, k]);
                    rebuilt.push(self.adapt_composite_type(ex, elem, de_ty));
                }
                self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, dst_spv_ty, rebuilt)
            }
            _ => val_id,
        }
    }

    fn lookup_result_type(&self, id: u32) -> Option<u32> {
        if let Some(&ty) = self.inst_types.get(id as usize) {
            if ty != 0 {
                return Some(ty);
            }
        }
        for (cid, def) in &self.module.consts {
            if *cid == id {
                let ty = match def {
                    crate::ir::ConstDef::Bool { ty, .. }
                    | crate::ir::ConstDef::Scalar { ty, .. }
                    | crate::ir::ConstDef::Composite { ty, .. }
                    | crate::ir::ConstDef::Null { ty }
                    | crate::ir::ConstDef::SpecBool { ty, .. }
                    | crate::ir::ConstDef::SpecScalar { ty, .. }
                    | crate::ir::ConstDef::SpecComposite { ty, .. }
                    | crate::ir::ConstDef::SpecOp { ty, .. } => *ty,
                };
                return Some(ty);
            }
        }
        None
    }

    pub fn emit_binary(&mut self, op: BinOp, lhs_e: &Expr, rhs_e: &Expr) -> Val {
        let lhs = self.emit_rvalue(lhs_e);
        let rhs = self.emit_rvalue(rhs_e);
        self.emit_bin_vals(op, lhs, rhs)
    }

    pub fn emit_bin_vals(&mut self, op: BinOp, lhs: Val, rhs: Val) -> Val {
        if let Some(p) = self.try_bref_bin(op, &lhs, &rhs) {
            return p;
        }
        if op == BinOp::Mul {
            if let Some(m) = self.try_mat_vec_mul(&lhs, &rhs) {
                return m;
            }
        }
        if matches!(lhs.ty, SemType::Mat { .. }) || matches!(rhs.ty, SemType::Mat { .. }) {
            if let Some(m) = self.try_mat_comp_bin(op, &lhs, &rhs) {
                return m;
            }
        }
        if matches!(lhs.ty, SemType::Struct(_)) && lhs.ty == rhs.ty && matches!(op, BinOp::Eq | BinOp::Ne) {
            return self.emit_struct_eq(op == BinOp::Ne, &lhs, &rhs);
        }
        if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            let is_vec = matches!(lhs.ty, SemType::Vec { .. }) || matches!(rhs.ty, SemType::Vec { .. });
            let cmp = self.emit_comp_compare(op, lhs, rhs);
            if is_vec && matches!(op, BinOp::Eq | BinOp::Ne) {
                let bty = self.module.ty_bool();
                let red_op = if op == BinOp::Eq { spirv::OP_ALL } else { spirv::OP_ANY };
                let id = self.emit_inst(red_op, bty, vec![cmp.id]);
                return Val::rvalue(SemType::Scalar(ScalarKind::Bool), id);
            }
            return cmp;
        }
        if matches!(op, BinOp::LogAnd | BinOp::LogOr | BinOp::LogXor) {
            let a = self.coerce_to(lhs, &SemType::Scalar(ScalarKind::Bool));
            let b = self.coerce_to(rhs, &SemType::Scalar(ScalarKind::Bool));
            let bty = self.module.ty_bool();
            let opcode = match op {
                BinOp::LogAnd => spirv::OP_LOGICAL_AND,
                BinOp::LogOr => spirv::OP_LOGICAL_OR,
                _ => spirv::OP_LOGICAL_NOT_EQUAL,
            };
            let id = self.emit_inst(opcode, bty, vec![a, b]);
            return Val::rvalue(SemType::Scalar(ScalarKind::Bool), id);
        }
        let ct = if matches!(op, BinOp::Shl | BinOp::Shr) {
            lhs.ty.clone()
        } else {
            self.common_type(&lhs.ty, &rhs.ty)
        };
        let is_f = ct.is_float();
        let is_s = ct.is_signed_int();
        // Whole numbers have no such instruction: there both sides become vectors.
        if op == BinOp::Mul && is_f {
            if let (SemType::Vec { .. }, SemType::Scalar(_)) = (&lhs.ty, &rhs.ty) {
                let s = self.coerce_to(rhs, &SemType::Scalar(lhs.ty.scalar_kind().unwrap()));
                let spv_ty = self.lower_type(&lhs.ty, None);
                let id = self.emit_inst(spirv::OP_VECTOR_TIMES_SCALAR, spv_ty, vec![lhs.id, s]);
                return Val::rvalue(lhs.ty, id);
            }
            if let (SemType::Scalar(_), SemType::Vec { .. }) = (&lhs.ty, &rhs.ty) {
                let s = self.coerce_to(lhs, &SemType::Scalar(rhs.ty.scalar_kind().unwrap()));
                let spv_ty = self.lower_type(&rhs.ty, None);
                let id = self.emit_inst(spirv::OP_VECTOR_TIMES_SCALAR, spv_ty, vec![rhs.id, s]);
                return Val::rvalue(rhs.ty, id);
            }
        }
        let a = self.coerce_to(lhs, &ct);
        let b = if matches!(op, BinOp::Shl | BinOp::Shr) {
            if let (SemType::Vec { count, .. }, Some(sk)) = (&ct, rhs.ty.scalar_kind()) {
                if matches!(rhs.ty, SemType::Scalar(_)) {
                    let vty = SemType::Vec { scalar: sk, count: *count };
                    self.coerce_to(rhs, &vty)
                } else {
                    rhs.id
                }
            } else {
                rhs.id
            }
        } else {
            self.coerce_to(rhs, &ct)
        };
        let spv_ty = self.lower_type(&ct, None);
        let opcode = match op {
            BinOp::Add => if is_f { spirv::OP_F_ADD } else { spirv::OP_I_ADD },
            BinOp::Sub => if is_f { spirv::OP_F_SUB } else { spirv::OP_I_SUB },
            BinOp::Mul => if is_f { spirv::OP_F_MUL } else { spirv::OP_I_MUL },
            BinOp::Div => if is_f { spirv::OP_F_DIV } else if is_s { spirv::OP_S_DIV } else { spirv::OP_U_DIV },
            BinOp::Mod => if is_f { spirv::OP_F_MOD } else if is_s { spirv::OP_S_MOD } else { spirv::OP_U_MOD },
            BinOp::Shl => spirv::OP_SHIFT_LEFT_LOGICAL,
            BinOp::Shr => if is_s { spirv::OP_SHIFT_RIGHT_ARITHMETIC } else { spirv::OP_SHIFT_RIGHT_LOGICAL },
            BinOp::BitAnd => spirv::OP_BITWISE_AND,
            BinOp::BitOr => spirv::OP_BITWISE_OR,
            BinOp::BitXor => spirv::OP_BITWISE_XOR,
            _ => spirv::OP_I_ADD,
        };
        let id = self.emit_inst(opcode, spv_ty, vec![a, b]);
        Val::rvalue(ct, id)
    }

    pub fn emit_comp_compare(&mut self, op: BinOp, lhs: Val, rhs: Val) -> Val {
        let ct = self.common_type(&lhs.ty, &rhs.ty);
        let a = self.coerce_to(lhs, &ct);
        let b = self.coerce_to(rhs, &ct);
        let res_ty = match &ct {
            SemType::Vec { count, .. } => SemType::Vec { scalar: ScalarKind::Bool, count: *count },
            _ => SemType::Scalar(ScalarKind::Bool),
        };
        let spv_ty = self.lower_type(&res_ty, None);
        let opcode = if ct.is_bool() {
            if op == BinOp::Eq { spirv::OP_LOGICAL_EQUAL } else { spirv::OP_LOGICAL_NOT_EQUAL }
        } else if ct.is_float() {
            match op {
                BinOp::Eq => spirv::OP_F_ORD_EQUAL,
                BinOp::Ne => spirv::OP_F_ORD_NOT_EQUAL,
                BinOp::Lt => spirv::OP_F_ORD_LESS_THAN,
                BinOp::Le => spirv::OP_F_ORD_LESS_THAN_EQUAL,
                BinOp::Gt => spirv::OP_F_ORD_GREATER_THAN,
                _ => spirv::OP_F_ORD_GREATER_THAN_EQUAL,
            }
        } else if ct.is_signed_int() {
            match op {
                BinOp::Eq => spirv::OP_I_EQUAL,
                BinOp::Ne => spirv::OP_I_NOT_EQUAL,
                BinOp::Lt => spirv::OP_S_LESS_THAN,
                BinOp::Le => spirv::OP_S_LESS_THAN_EQUAL,
                BinOp::Gt => spirv::OP_S_GREATER_THAN,
                _ => spirv::OP_S_GREATER_THAN_EQUAL,
            }
        } else {
            match op {
                BinOp::Eq => spirv::OP_I_EQUAL,
                BinOp::Ne => spirv::OP_I_NOT_EQUAL,
                BinOp::Lt => spirv::OP_U_LESS_THAN,
                BinOp::Le => spirv::OP_U_LESS_THAN_EQUAL,
                BinOp::Gt => spirv::OP_U_GREATER_THAN,
                _ => spirv::OP_U_GREATER_THAN_EQUAL,
            }
        };
        let id = self.emit_inst(opcode, spv_ty, vec![a, b]);
        Val::rvalue(res_ty, id)
    }

    fn try_bref_bin(&mut self, op: BinOp, lhs: &Val, rhs: &Val) -> Option<Val> {
        let u64_ty = self.module.ty_int(64, false);
        match (&lhs.ty, &rhs.ty, op) {
            (SemType::BufferRef(bi), SemType::BufferRef(_), BinOp::Eq | BinOp::Ne) => {
                let _ = bi;
                let a = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![lhs.id]);
                let b = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![rhs.id]);
                let bty = self.module.ty_bool();
                let opc = if op == BinOp::Eq { spirv::OP_I_EQUAL } else { spirv::OP_I_NOT_EQUAL };
                return Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), self.emit_inst(opc, bty, vec![a, b])));
            }
            (SemType::BufferRef(_), SemType::Scalar(_), BinOp::Eq | BinOp::Ne) => {
                let a = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![lhs.id]);
                let b = self.coerce_to(rhs.clone(), &SemType::Scalar(ScalarKind::U64));
                let bty = self.module.ty_bool();
                let opc = if op == BinOp::Eq { spirv::OP_I_EQUAL } else { spirv::OP_I_NOT_EQUAL };
                return Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), self.emit_inst(opc, bty, vec![a, b])));
            }
            (SemType::BufferRef(bi), SemType::BufferRef(_), BinOp::Sub) => {
                let a = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![lhs.id]);
                let b = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![rhs.id]);
                let diff = self.emit_inst(spirv::OP_I_SUB, u64_ty, vec![a, b]);
                let i64_ty = self.module.ty_int(64, true);
                let sdiff = self.emit_inst(spirv::OP_BITCAST, i64_ty, vec![diff]);
                let stride = self.bref_stride(*bi).max(1) as u64;
                let st_c = self.module.const_scalar_bits(i64_ty, stride, true);
                let elems = self.emit_inst(spirv::OP_S_DIV, i64_ty, vec![sdiff, st_c]);
                return Some(Val::rvalue(SemType::Scalar(ScalarKind::I64), elems));
            }
            (SemType::BufferRef(bi), SemType::Scalar(sk), BinOp::Add | BinOp::Sub) if sk.is_int_kind() => {
                let base = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![lhs.id]);
                let off_i = self.ptr_offset_u64(rhs, *bi);
                let opc = if op == BinOp::Add { spirv::OP_I_ADD } else { spirv::OP_I_SUB };
                let addr = self.emit_inst(opc, u64_ty, vec![base, off_i]);
                let pty = self.brefs[*bi].spv_ptr_ty;
                return Some(Val::rvalue(lhs.ty.clone(), self.emit_inst(spirv::OP_CONVERT_U_TO_PTR, pty, vec![addr])));
            }
            (SemType::Scalar(sk), SemType::BufferRef(bi), BinOp::Add) if sk.is_int_kind() => {
                let base = self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![rhs.id]);
                let off_i = self.ptr_offset_u64(lhs, *bi);
                let addr = self.emit_inst(spirv::OP_I_ADD, u64_ty, vec![base, off_i]);
                let pty = self.brefs[*bi].spv_ptr_ty;
                return Some(Val::rvalue(rhs.ty.clone(), self.emit_inst(spirv::OP_CONVERT_U_TO_PTR, pty, vec![addr])));
            }
            _ => None,
        }
    }

    fn ptr_offset_u64(&mut self, idx: &Val, bidx: usize) -> u32 {
        let u64_ty = self.module.ty_int(64, false);
        let idx_u64 = if idx.ty.is_unsigned_int() {
            self.coerce_to(idx.clone(), &SemType::Scalar(ScalarKind::U64))
        } else {
            let s64 = self.coerce_to(idx.clone(), &SemType::Scalar(ScalarKind::I64));
            self.emit_inst(spirv::OP_BITCAST, u64_ty, vec![s64])
        };
        let stride = self.bref_stride(bidx) as u64;
        let st_c = self.module.const_scalar_bits(u64_ty, stride, true);
        self.emit_inst(spirv::OP_I_MUL, u64_ty, vec![idx_u64, st_c])
    }

    fn try_mat_comp_bin(&mut self, op: BinOp, lhs: &Val, rhs: &Val) -> Option<Val> {
        let (mat_ty, scalar_sk, cols, rows) = match (&lhs.ty, &rhs.ty) {
            (SemType::Mat { scalar, cols, rows }, _) | (_, SemType::Mat { scalar, cols, rows }) => {
                (SemType::Mat { scalar: *scalar, cols: *cols, rows: *rows }, *scalar, *cols, *rows)
            }
            _ => return None,
        };
        let col_ty = SemType::Vec { scalar: scalar_sk, count: rows };
        let col_spv = self.lower_type(&col_ty, None);
        let mat_spv = self.lower_type(&mat_ty, None);
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            let mut acc: Option<u32> = None;
            let bty = self.module.ty_bool();
            for c in 0..cols {
                let lc = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, col_spv, vec![lhs.id, c]);
                let rc = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, col_spv, vec![rhs.id, c]);
                let cmp = self.emit_comp_compare(op, Val::rvalue(col_ty.clone(), lc), Val::rvalue(col_ty.clone(), rc));
                let red = self.emit_inst(if op == BinOp::Eq { spirv::OP_ALL } else { spirv::OP_ANY }, bty, vec![cmp.id]);
                acc = Some(match acc {
                    None => red,
                    Some(prev) => self.emit_inst(if op == BinOp::Eq { spirv::OP_LOGICAL_AND } else { spirv::OP_LOGICAL_OR }, bty, vec![prev, red]),
                });
            }
            return Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), acc.unwrap_or_else(|| self.module.const_bool(true))));
        }
        if !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Div) {
            return None;
        }
        let mut out_cols = Vec::with_capacity(cols as usize);
        for c in 0..cols {
            let lc = if matches!(lhs.ty, SemType::Mat { .. }) {
                Val::rvalue(col_ty.clone(), self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, col_spv, vec![lhs.id, c]))
            } else {
                lhs.clone()
            };
            let rc = if matches!(rhs.ty, SemType::Mat { .. }) {
                Val::rvalue(col_ty.clone(), self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, col_spv, vec![rhs.id, c]))
            } else {
                rhs.clone()
            };
            out_cols.push(self.emit_bin_vals(op, lc, rc).id);
        }
        Some(Val::rvalue(mat_ty, self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, mat_spv, out_cols)))
    }

    fn emit_struct_eq(&mut self, ne: bool, lhs: &Val, rhs: &Val) -> Val {
        let SemType::Struct(idx) = lhs.ty else { return Val::rvalue(SemType::Scalar(ScalarKind::Bool), self.module.const_bool(false)) };
        let fields = self.structs[idx].fields.clone();
        let bty = self.module.ty_bool();
        let mut acc: Option<u32> = None;
        for (fi, f) in fields.iter().enumerate() {
            let fspv = self.lower_type(&f.ty, None);
            let la = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, fspv, vec![lhs.id, fi as u32]);
            let rb = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, fspv, vec![rhs.id, fi as u32]);
            let cmp = self.emit_bin_vals(if ne { BinOp::Ne } else { BinOp::Eq }, Val::rvalue(f.ty.clone(), la), Val::rvalue(f.ty.clone(), rb));
            acc = Some(match acc {
                None => cmp.id,
                Some(prev) => self.emit_inst(if ne { spirv::OP_LOGICAL_OR } else { spirv::OP_LOGICAL_AND }, bty, vec![prev, cmp.id]),
            });
        }
        Val::rvalue(SemType::Scalar(ScalarKind::Bool), acc.unwrap_or_else(|| self.module.const_bool(!ne)))
    }

    fn try_mat_vec_mul(&mut self, lhs: &Val, rhs: &Val) -> Option<Val> {
        match (&lhs.ty, &rhs.ty) {
            (SemType::Mat { scalar, cols, rows }, SemType::Vec { count, .. }) if *cols == *count => {
                let res_ty = SemType::Vec { scalar: *scalar, count: *rows };
                let spv = self.lower_type(&res_ty, None);
                let id = self.emit_inst(spirv::OP_MATRIX_TIMES_VECTOR, spv, vec![lhs.id, rhs.id]);
                Some(Val::rvalue(res_ty, id))
            }
            (SemType::Vec { count, .. }, SemType::Mat { scalar, cols, rows }) if *rows == *count => {
                let res_ty = SemType::Vec { scalar: *scalar, count: *cols };
                let spv = self.lower_type(&res_ty, None);
                let id = self.emit_inst(spirv::OP_VECTOR_TIMES_MATRIX, spv, vec![lhs.id, rhs.id]);
                Some(Val::rvalue(res_ty, id))
            }
            (
                SemType::Mat { scalar, cols: ac, rows: ar },
                SemType::Mat { cols: bc, rows: br, .. },
            ) if *ac == *br => {
                let res_ty = SemType::Mat { scalar: *scalar, cols: *bc, rows: *ar };
                let spv = self.lower_type(&res_ty, None);
                let id = self.emit_inst(spirv::OP_MATRIX_TIMES_MATRIX, spv, vec![lhs.id, rhs.id]);
                Some(Val::rvalue(res_ty, id))
            }
            (SemType::Mat { scalar, .. }, SemType::Scalar(_)) => {
                let spv = self.lower_type(&lhs.ty, None);
                let s = self.coerce_to(rhs.clone(), &SemType::Scalar(*scalar));
                let id = self.emit_inst(spirv::OP_MATRIX_TIMES_SCALAR, spv, vec![lhs.id, s]);
                Some(Val::rvalue(lhs.ty.clone(), id))
            }
            (SemType::Scalar(_), SemType::Mat { scalar, .. }) => {
                let spv = self.lower_type(&rhs.ty, None);
                let s = self.coerce_to(lhs.clone(), &SemType::Scalar(*scalar));
                let id = self.emit_inst(spirv::OP_MATRIX_TIMES_SCALAR, spv, vec![rhs.id, s]);
                Some(Val::rvalue(rhs.ty.clone(), id))
            }
            _ => None,
        }
    }

    pub fn extract_swizzle(&mut self, vec_id: u32, vec_ty: &SemType, swz: &[u32]) -> Val {
        let sk = vec_ty.scalar_kind().unwrap_or(ScalarKind::F32);
        if swz.len() == 1 {
            let s_ty = SemType::Scalar(sk);
            let spv = self.lower_type(&s_ty, None);
            let id = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, spv, vec![vec_id, swz[0]]);
            return Val::rvalue(s_ty, id);
        }
        let res_ty = SemType::Vec { scalar: sk, count: swz.len() as u32 };
        let spv = self.lower_type(&res_ty, None);
        let mut ops = vec![vec_id, vec_id];
        ops.extend_from_slice(swz);
        let id = self.emit_inst(spirv::OP_VECTOR_SHUFFLE, spv, ops);
        Val::rvalue(res_ty, id)
    }

    pub fn insert_swizzle(&mut self, old: u32, vec_ty: &SemType, swz: &[u32], val: u32) -> u32 {
        let spv = self.lower_type(vec_ty, None);
        if swz.len() == 1 {
            return self.emit_inst(spirv::OP_COMPOSITE_INSERT, spv, vec![val, old, swz[0]]);
        }
        let count = vec_ty.component_count();
        let mut map = Vec::with_capacity(count as usize);
        for c in 0..count {
            match swz.iter().position(|&s| s == c) {
                Some(k) => map.push(count + k as u32),
                None => map.push(c),
            }
        }
        let mut ops = vec![old, val];
        ops.extend_from_slice(&map);
        self.emit_inst(spirv::OP_VECTOR_SHUFFLE, spv, ops)
    }

    pub fn emit_ctor(&mut self, ts: &TypeSpec, args: &[Expr], sp: Span) -> Val {
        let q = crate::ast::Qualifiers::default();
        let ty = self.resolve_type_spec(ts, &[], &q);
        match &ty {
            SemType::SampledImage { .. } if args.len() == 2 => {
                let img = self.emit_rvalue(&args[0]);
                let smp = self.emit_rvalue(&args[1]);
                let spv = self.lower_type(&ty, None);
                let id = self.emit_inst(spirv::OP_SAMPLED_IMAGE, spv, vec![img.id, smp.id]);
                // What is read from counts, not only where it came from. AMD's driver takes one image for all pixels without it.
                if img.non_uniform || smp.non_uniform {
                    self.mark_non_uniform(id, spirv::SC_UNIFORM_CONSTANT);
                }
                let mut out = Val::rvalue(ty, id);
                out.non_uniform = img.non_uniform || smp.non_uniform;
                return out;
            }
            SemType::AccelStruct if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_RAY_QUERY_KHR);
                self.module.add_ext("SPV_KHR_ray_query");
                let v = self.emit_rvalue(&args[0]);
                let u64_ty = self.module.ty_int(64, false);
                let addr = if matches!(v.ty, SemType::Vec { scalar: ScalarKind::U32, count: 2 }) {
                    self.emit_inst(spirv::OP_BITCAST, u64_ty, vec![v.id])
                } else {
                    self.coerce_to(v, &SemType::Scalar(ScalarKind::U64))
                };
                let as_ty = self.lower_type(&ty, None);
                let id = self.emit_inst(spirv::OP_CONVERT_U_TO_ACCELERATION_STRUCTURE_KHR, as_ty, vec![addr]);
                return Val::rvalue(ty, id);
            }
            SemType::BufferRef(_) if args.len() == 1 => {
                let v = self.emit_rvalue(&args[0]);
                let id = self.coerce_to(v, &ty);
                return Val::rvalue(ty, id);
            }
            SemType::Scalar(_) if args.len() == 1 => {
                let v = self.emit_rvalue(&args[0]);
                let id = self.coerce_to(v, &ty);
                return Val::rvalue(ty, id);
            }
            SemType::Vec { scalar, count } => {
                if args.len() == 1 {
                    let v = self.emit_rvalue(&args[0]);
                    if v.ty.component_count() == *count {
                        let id = self.coerce_to(v, &ty);
                        return Val::rvalue(ty, id);
                    }
                    if matches!(v.ty, SemType::Scalar(_)) {
                        let id = self.coerce_to(v, &ty);
                        return Val::rvalue(ty, id);
                    }
                }
                let mut comps = Vec::new();
                for a in args {
                    let av = self.emit_rvalue(a);
                    let cnt = av.ty.component_count();
                    if cnt == 1 {
                        comps.push(self.coerce_to(av, &SemType::Scalar(*scalar)));
                    } else {
                        let av_sk = av.ty.scalar_kind().unwrap_or(*scalar);
                        let elem_spv = self.lower_type(&SemType::Scalar(av_sk), None);
                        for k in 0..cnt {
                            let c = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, elem_spv, vec![av.id, k]);
                            let coerced = self.coerce_to(Val::rvalue(SemType::Scalar(av_sk), c), &SemType::Scalar(*scalar));
                            comps.push(coerced);
                        }
                    }
                }
                comps.truncate(*count as usize);
                while comps.len() < *count as usize {
                    comps.push(self.zero_of(SemType::Scalar(*scalar)));
                }
                let spv = self.lower_type(&ty, None);
                let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, spv, comps);
                return Val::rvalue(ty, id);
            }
            SemType::Mat { scalar, cols, rows } => {
                let col_ty = SemType::Vec { scalar: *scalar, count: *rows };
                let scalar_ty = SemType::Scalar(*scalar);
                let col_spv = self.lower_type(&col_ty, None);
                let mat_spv = self.lower_type(&ty, None);
                let s_spv = self.lower_type(&scalar_ty, None);
                if args.len() == 1 {
                    let v = self.emit_rvalue(&args[0]);
                    if matches!(v.ty, SemType::Scalar(_)) {
                        let diag = self.coerce_to(v, &scalar_ty);
                        let zero = self.zero_of(scalar_ty);
                        let mut col_ids = Vec::new();
                        for c in 0..*cols {
                            let mut els = vec![zero; *rows as usize];
                            if (c as usize) < els.len() {
                                els[c as usize] = diag;
                            }
                            col_ids.push(self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, col_spv, els));
                        }
                        let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, mat_spv, col_ids);
                        return Val::rvalue(ty, id);
                    }
                    if let SemType::Mat { scalar: src_s, cols: sc, rows: sr } = v.ty {
                        let src_col = self.lower_type(&SemType::Vec { scalar: src_s, count: sr }, None);
                        let src_es = self.lower_type(&SemType::Scalar(src_s), None);
                        let zero = self.zero_of(scalar_ty.clone());
                        let one = self.const_one(&scalar_ty).id;
                        let mut col_ids = Vec::with_capacity(*cols as usize);
                        for c in 0..*cols {
                            let mut els = Vec::with_capacity(*rows as usize);
                            if c < sc {
                                let sc_id = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, src_col, vec![v.id, c]);
                                for r in 0..*rows {
                                    if r < sr {
                                        let e = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, src_es, vec![sc_id, r]);
                                        els.push(self.coerce_to(Val::rvalue(SemType::Scalar(src_s), e), &scalar_ty));
                                    } else {
                                        els.push(if c == r { one } else { zero });
                                    }
                                }
                            } else {
                                for r in 0..*rows {
                                    els.push(if c == r { one } else { zero });
                                }
                            }
                            col_ids.push(self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, col_spv, els));
                        }
                        let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, mat_spv, col_ids);
                        return Val::rvalue(ty, id);
                    }
                }
                let mut flat = Vec::new();
                for a in args {
                    let av = self.emit_rvalue(a);
                    if av.ty.component_count() == 1 {
                        flat.push(self.coerce_to(av, &scalar_ty));
                    } else {
                        let av_sk = av.ty.scalar_kind().unwrap_or(*scalar);
                        let e_spv = self.lower_type(&SemType::Scalar(av_sk), None);
                        for k in 0..av.ty.component_count() {
                            let e = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, e_spv, vec![av.id, k]);
                            flat.push(self.coerce_to(Val::rvalue(SemType::Scalar(av_sk), e), &scalar_ty));
                        }
                    }
                }
                let zero = self.zero_of(scalar_ty);
                let _ = s_spv;
                while flat.len() < (*cols * *rows) as usize {
                    flat.push(zero);
                }
                let mut col_ids = Vec::with_capacity(*cols as usize);
                for c in 0..*cols as usize {
                    let start = c * (*rows as usize);
                    col_ids.push(self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, col_spv, flat[start..start + *rows as usize].to_vec()));
                }
                let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, mat_spv, col_ids);
                return Val::rvalue(ty, id);
            }
            SemType::Struct(idx) => {
                let fields = self.structs[*idx].fields.clone();
                let mut ids = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    let av = self.emit_rvalue(a);
                    let fty = fields.get(i).map(|f| f.ty.clone()).unwrap_or(av.ty.clone());
                    ids.push(self.coerce_to(av, &fty));
                }
                let spv = self.lower_type(&ty, None);
                let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, spv, ids);
                return Val::rvalue(ty, id);
            }
            SemType::Array { elem, len } => {
                let mut ids = Vec::with_capacity(args.len());
                for a in args {
                    let av = self.emit_rvalue(a);
                    ids.push(self.coerce_to(av, elem));
                }
                let actual_ty = if len.is_none() {
                    SemType::Array { elem: elem.clone(), len: Some(args.len() as u32) }
                } else {
                    ty.clone()
                };
                let spv = self.lower_type(&actual_ty, None);
                let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, spv, ids);
                return Val::rvalue(actual_ty, id);
            }
            _ => {
                self.err(sp, format!("unsupported constructor for '{}'", ts.name));
                Val::rvalue(ty, self.module.const_u32(0))
            }
        }
    }
}

fn promote_scalar(a: ScalarKind, b: ScalarKind) -> ScalarKind {
    use ScalarKind::*;
    let rank = |s: ScalarKind| match s {
        Bool => 0,
        I8 => 1,
        U8 => 2,
        I16 => 3,
        U16 => 4,
        I32 => 5,
        U32 => 6,
        I64 => 7,
        U64 => 8,
        F16 => 9,
        F32 => 10,
        F64 => 11,
    };
    if rank(a) >= rank(b) { a } else { b }
}

trait ScalarIntExt {
    fn is_int_kind(&self) -> bool;
}
impl ScalarIntExt for ScalarKind {
    fn is_int_kind(&self) -> bool {
        matches!(
            self,
            ScalarKind::I8 | ScalarKind::U8 | ScalarKind::I16 | ScalarKind::U16
                | ScalarKind::I32 | ScalarKind::U32 | ScalarKind::I64 | ScalarKind::U64
        )
    }
}
