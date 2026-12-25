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
        if let (SemType::BufferRef(bi), SemType::Scalar(ScalarKind::U64)) = (&val.ty, target) {
            let _ = bi;
            let u64_ty = self.module.ty_int(64, false);
            return self.emit_inst(spirv::OP_CONVERT_PTR_TO_U, u64_ty, vec![val.id]);
        }
        if let (SemType::Scalar(ScalarKind::U64), SemType::BufferRef(bi)) = (&val.ty, target) {
            let ptr_ty = self.brefs[*bi].spv_ptr_ty;
            return self.emit_inst(spirv::OP_CONVERT_U_TO_PTR, ptr_ty, vec![val.id]);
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
        if op == BinOp::Mul {
            if let Some(m) = self.try_mat_vec_mul(&lhs, &rhs) {
                return m;
            }
        }
        if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
            let ct = self.common_type(&lhs.ty, &rhs.ty);
            let a = self.coerce_to(lhs, &ct);
            let b = self.coerce_to(rhs, &ct);
            let res_ty = match &ct {
                SemType::Vec { count, .. } => SemType::Vec { scalar: ScalarKind::Bool, count: *count },
                _ => SemType::Scalar(ScalarKind::Bool),
            };
            let spv_ty = self.lower_type(&res_ty, None);
            let opcode = if ct.is_float() {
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
            return Val::rvalue(res_ty, id);
        }
        if matches!(op, BinOp::LogAnd | BinOp::LogOr | BinOp::LogXor) {
            let a = self.coerce_to(lhs, &SemType::Scalar(ScalarKind::Bool));
            let b = self.coerce_to(rhs, &SemType::Scalar(ScalarKind::Bool));
            let bty = self.module.ty_bool();
            let opcode = match op {
                BinOp::LogAnd => spirv::OP_LOGICAL_AND,
                BinOp::LogOr => spirv::OP_LOGICAL_OR,
                _ => spirv::OP_I_NOT_EQUAL,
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
        if op == BinOp::Mul {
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
        let b = if matches!(op, BinOp::Shl | BinOp::Shr) { rhs.id } else { self.coerce_to(rhs, &ct) };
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
                let mut out = Val::rvalue(ty, id);
                out.non_uniform = img.non_uniform || smp.non_uniform;
                return out;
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
                let col_spv = self.lower_type(&col_ty, None);
                let mat_spv = self.lower_type(&ty, None);
                if args.len() == 1 {
                    let v = self.emit_rvalue(&args[0]);
                    if matches!(v.ty, SemType::Scalar(_)) {
                        let diag = self.coerce_to(v, &SemType::Scalar(*scalar));
                        let zero = self.zero_of(SemType::Scalar(*scalar));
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
                }
                let mut col_ids = Vec::new();
                for a in args {
                    let av = self.emit_rvalue(a);
                    col_ids.push(self.coerce_to(av, &col_ty));
                }
                col_ids.truncate(*cols as usize);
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
            SemType::Array { elem, .. } => {
                let mut ids = Vec::with_capacity(args.len());
                for a in args {
                    let av = self.emit_rvalue(a);
                    ids.push(self.coerce_to(av, elem));
                }
                let spv = self.lower_type(&ty, None);
                let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, spv, ids);
                return Val::rvalue(ty, id);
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
