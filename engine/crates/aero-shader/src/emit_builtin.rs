//! GLSL built-in functions: GLSL.std.450 math, matrix, pack/unpack, bit ops, barriers, atomics, mesh.
use crate::ast::Expr;
use crate::diag::Span;
use crate::emit::{Emitter, Val};
use crate::reflect::ScalarKind;
use crate::spirv;
use crate::types::SemType;

impl<'a> Emitter<'a> {
    pub fn emit_builtin_call(&mut self, name: &str, args: &[Expr], sp: Span) -> Val {
        if let Some(v) = self.try_emit_tex_call(name, args, sp) {
            return v;
        }
        if let Some(v) = self.try_emit_subgroup_call(name, args, sp) {
            return v;
        }
        if let Some(v) = self.try_emit_ray_query_call(name, args, sp) {
            return v;
        }
        if let Some(v) = self.try_emit_sync_atomic_mesh(name, args, sp) {
            return v;
        }
        if let Some(v) = self.try_emit_math_and_pack(name, args) {
            return v;
        }
        self.err(sp, format!("unknown function '{name}'"));
        Val::rvalue(SemType::Scalar(ScalarKind::F32), self.module.const_f32(0.0))
    }

    fn glsl_ext(&mut self, ext_op: u32, ret_ty: SemType, arg_ids: Vec<u32>) -> Val {
        let spv_ty = self.lower_type(&ret_ty, None);
        let mut ops = vec![self.module.glsl_ext_id, ext_op];
        ops.extend_from_slice(&arg_ids);
        let id = self.emit_inst(spirv::OP_EXT_INST, spv_ty, ops);
        Val::rvalue(ret_ty, id)
    }

    fn try_emit_sync_atomic_mesh(&mut self, name: &str, args: &[Expr], sp: Span) -> Option<Val> {
        match name {
            "barrier" => {
                let exec = self.module.const_u32(spirv::SCOPE_WORKGROUP);
                let mem = self.module.const_u32(spirv::SCOPE_WORKGROUP);
                let sem = self.module.const_u32(spirv::SEM_ACQUIRE_RELEASE | spirv::SEM_WORKGROUP_MEM);
                self.emit_void(spirv::OP_CONTROL_BARRIER, vec![exec, mem, sem]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "groupMemoryBarrier" | "memoryBarrierShared" | "memoryBarrier" | "memoryBarrierBuffer"
            | "memoryBarrierImage" => {
                let (scope, bits) = match name {
                    "memoryBarrierShared" => (spirv::SCOPE_WORKGROUP, spirv::SEM_WORKGROUP_MEM),
                    "groupMemoryBarrier" => (
                        spirv::SCOPE_WORKGROUP,
                        spirv::SEM_WORKGROUP_MEM | spirv::SEM_UNIFORM_MEM | spirv::SEM_IMAGE_MEM,
                    ),
                    "memoryBarrierBuffer" => (spirv::SCOPE_DEVICE, spirv::SEM_UNIFORM_MEM),
                    "memoryBarrierImage" => (spirv::SCOPE_DEVICE, spirv::SEM_IMAGE_MEM),
                    _ => (spirv::SCOPE_DEVICE, spirv::SEM_UNIFORM_MEM | spirv::SEM_WORKGROUP_MEM | spirv::SEM_IMAGE_MEM),
                };
                let sc = self.module.const_u32(scope);
                let sem = self.module.const_u32(spirv::SEM_ACQUIRE_RELEASE | bits);
                self.emit_void(spirv::OP_MEMORY_BARRIER, vec![sc, sem]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "SetMeshOutputsEXT" if args.len() == 2 => {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                let v = self.emit_rvalue(&args[0]);
                let p = self.emit_rvalue(&args[1]);
                let vid = self.coerce_to(v, &SemType::Scalar(ScalarKind::U32));
                let pid = self.coerce_to(p, &SemType::Scalar(ScalarKind::U32));
                self.emit_void(spirv::OP_SET_MESH_OUTPUTS_EXT, vec![vid, pid]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "EmitMeshTasksEXT" if args.len() == 3 => {
                self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
                self.module.add_ext("SPV_EXT_mesh_shader");
                let x = self.emit_rvalue(&args[0]);
                let y = self.emit_rvalue(&args[1]);
                let z = self.emit_rvalue(&args[2]);
                let xid = self.coerce_to(x, &SemType::Scalar(ScalarKind::U32));
                let yid = self.coerce_to(y, &SemType::Scalar(ScalarKind::U32));
                let zid = self.coerce_to(z, &SemType::Scalar(ScalarKind::U32));
                self.emit_void(spirv::OP_EMIT_MESH_TASKS_EXT, vec![xid, yid, zid]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "atomicAdd" | "atomicMin" | "atomicMax" | "atomicAnd" | "atomicOr" | "atomicXor"
            | "atomicExchange" if args.len() == 2 => {
                let dst = self.emit_place(&args[0]);
                let Some(ptr) = dst.ptr_id else {
                    self.err(sp, "atomic target must be an addressable variable".into());
                    return Some(Val::rvalue(dst.ty, self.module.const_u32(0)));
                };
                let val = self.emit_rvalue(&args[1]);
                let vid = self.coerce_to(val, &dst.ty);
                let signed = dst.ty.is_signed_int();
                if dst.ty.scalar_kind().map(|s| s.byte_size()).unwrap_or(4) == 8 {
                    self.module.add_cap(spirv::CAP_INT64_ATOMICS);
                }
                let scope_val = if dst.storage == spirv::SC_WORKGROUP {
                    spirv::SCOPE_WORKGROUP
                } else {
                    spirv::SCOPE_DEVICE
                };
                let scope = self.module.const_u32(scope_val);
                let sem = self.module.const_u32(spirv::SEM_NONE);
                let op = match name {
                    "atomicAdd" => spirv::OP_ATOMIC_I_ADD,
                    "atomicMin" => if signed { spirv::OP_ATOMIC_S_MIN } else { spirv::OP_ATOMIC_U_MIN },
                    "atomicMax" => if signed { spirv::OP_ATOMIC_S_MAX } else { spirv::OP_ATOMIC_U_MAX },
                    "atomicAnd" => spirv::OP_ATOMIC_AND,
                    "atomicOr" => spirv::OP_ATOMIC_OR,
                    "atomicXor" => spirv::OP_ATOMIC_XOR,
                    _ => spirv::OP_ATOMIC_EXCHANGE,
                };
                let res_ty = self.lower_type(&dst.ty, None);
                let id = self.emit_inst(op, res_ty, vec![ptr, scope, sem, vid]);
                Some(Val::rvalue(dst.ty, id))
            }
            "atomicCompSwap" if args.len() == 3 => {
                let dst = self.emit_place(&args[0]);
                let Some(ptr) = dst.ptr_id else {
                    self.err(sp, "atomicCompSwap target must be addressable".into());
                    return Some(Val::rvalue(dst.ty, self.module.const_u32(0)));
                };
                let cmp = self.emit_rvalue(&args[1]);
                let data = self.emit_rvalue(&args[2]);
                let cmp_id = self.coerce_to(cmp, &dst.ty);
                let data_id = self.coerce_to(data, &dst.ty);
                if dst.ty.scalar_kind().map(|s| s.byte_size()).unwrap_or(4) == 8 {
                    self.module.add_cap(spirv::CAP_INT64_ATOMICS);
                }
                let scope_val = if dst.storage == spirv::SC_WORKGROUP {
                    spirv::SCOPE_WORKGROUP
                } else {
                    spirv::SCOPE_DEVICE
                };
                let scope = self.module.const_u32(scope_val);
                let sem = self.module.const_u32(spirv::SEM_NONE);
                let res_ty = self.lower_type(&dst.ty, None);
                let id = self.emit_inst(
                    spirv::OP_ATOMIC_COMPARE_EXCHANGE,
                    res_ty,
                    vec![ptr, scope, sem, sem, data_id, cmp_id],
                );
                Some(Val::rvalue(dst.ty, id))
            }
            _ => None,
        }
    }

    fn try_emit_math_and_pack(&mut self, name: &str, args: &[Expr]) -> Option<Val> {
        let single_ext = match name {
            "round" => Some(spirv::GLSL_ROUND),
            "roundEven" => Some(spirv::GLSL_ROUND_EVEN),
            "trunc" => Some(spirv::GLSL_TRUNC),
            "floor" => Some(spirv::GLSL_FLOOR),
            "ceil" => Some(spirv::GLSL_CEIL),
            "fract" => Some(spirv::GLSL_FRACT),
            "radians" => Some(spirv::GLSL_RADIANS),
            "degrees" => Some(spirv::GLSL_DEGREES),
            "sin" => Some(spirv::GLSL_SIN),
            "cos" => Some(spirv::GLSL_COS),
            "tan" => Some(spirv::GLSL_TAN),
            "asin" => Some(spirv::GLSL_ASIN),
            "acos" => Some(spirv::GLSL_ACOS),
            "sinh" => Some(spirv::GLSL_SINH),
            "cosh" => Some(spirv::GLSL_COSH),
            "tanh" => Some(spirv::GLSL_TANH),
            "asinh" => Some(spirv::GLSL_ASINH),
            "acosh" => Some(spirv::GLSL_ACOSH),
            "atanh" => Some(spirv::GLSL_ATANH),
            "exp" => Some(spirv::GLSL_EXP),
            "log" => Some(spirv::GLSL_LOG),
            "exp2" => Some(spirv::GLSL_EXP2),
            "log2" => Some(spirv::GLSL_LOG2),
            "sqrt" => Some(spirv::GLSL_SQRT),
            "inversesqrt" => Some(spirv::GLSL_INVERSE_SQRT),
            "normalize" => Some(spirv::GLSL_NORMALIZE),
            "determinant" => Some(spirv::GLSL_DETERMINANT),
            "inverse" => Some(spirv::GLSL_MATRIX_INVERSE),
            _ => None,
        };
        if let Some(op) = single_ext {
            if args.len() == 1 {
                let a = self.emit_rvalue(&args[0]);
                let ret = if name == "determinant" {
                    SemType::Scalar(a.ty.scalar_kind().unwrap_or(ScalarKind::F32))
                } else {
                    a.ty.clone()
                };
                return Some(self.glsl_ext(op, ret, vec![a.id]));
            }
        }
        match name {
            "abs" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                let op = if a.ty.is_float() { spirv::GLSL_F_ABS } else { spirv::GLSL_S_ABS };
                Some(self.glsl_ext(op, a.ty, vec![a.id]))
            }
            "sign" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                let op = if a.ty.is_float() { spirv::GLSL_F_SIGN } else { spirv::GLSL_S_SIGN };
                Some(self.glsl_ext(op, a.ty, vec![a.id]))
            }
            "atan" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                Some(self.glsl_ext(spirv::GLSL_ATAN, a.ty, vec![a.id]))
            }
            "atan" if args.len() == 2 => {
                let y = self.emit_rvalue(&args[0]);
                let x = self.emit_rvalue(&args[1]);
                let ct = self.common_type(&y.ty, &x.ty);
                let yid = self.coerce_to(y, &ct);
                let xid = self.coerce_to(x, &ct);
                Some(self.glsl_ext(spirv::GLSL_ATAN2, ct, vec![yid, xid]))
            }
            "pow" if args.len() == 2 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                let ct = self.common_type(&a.ty, &b.ty);
                let aid = self.coerce_to(a, &ct);
                let bid = self.coerce_to(b, &ct);
                Some(self.glsl_ext(spirv::GLSL_POW, ct, vec![aid, bid]))
            }
            "min" | "max" if args.len() == 2 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                let ct = self.common_type(&a.ty, &b.ty);
                let aid = self.coerce_to(a, &ct);
                let bid = self.coerce_to(b, &ct);
                let op = if name == "min" {
                    if ct.is_float() {
                        spirv::GLSL_F_MIN
                    } else if ct.is_signed_int() {
                        spirv::GLSL_S_MIN
                    } else {
                        spirv::GLSL_U_MIN
                    }
                } else if ct.is_float() {
                    spirv::GLSL_F_MAX
                } else if ct.is_signed_int() {
                    spirv::GLSL_S_MAX
                } else {
                    spirv::GLSL_U_MAX
                };
                Some(self.glsl_ext(op, ct, vec![aid, bid]))
            }
            "clamp" if args.len() == 3 => {
                let x = self.emit_rvalue(&args[0]);
                let lo = self.emit_rvalue(&args[1]);
                let hi = self.emit_rvalue(&args[2]);
                let ct = x.ty.clone();
                let xid = x.id;
                let lid = self.coerce_to(lo, &ct);
                let hid = self.coerce_to(hi, &ct);
                let op = if ct.is_float() {
                    spirv::GLSL_F_CLAMP
                } else if ct.is_signed_int() {
                    spirv::GLSL_S_CLAMP
                } else {
                    spirv::GLSL_U_CLAMP
                };
                Some(self.glsl_ext(op, ct, vec![xid, lid, hid]))
            }
            "mix" if args.len() == 3 => {
                let x = self.emit_rvalue(&args[0]);
                let y = self.emit_rvalue(&args[1]);
                let a = self.emit_rvalue(&args[2]);
                let ct = x.ty.clone();
                if a.ty.is_bool() {
                    let spv = self.lower_type(&ct, None);
                    let id = self.emit_inst(spirv::OP_SELECT, spv, vec![a.id, y.id, x.id]);
                    Some(Val::rvalue(ct, id))
                } else {
                    let aid = self.coerce_to(a, &ct);
                    Some(self.glsl_ext(spirv::GLSL_F_MIX, ct, vec![x.id, y.id, aid]))
                }
            }
            "step" if args.len() == 2 => {
                let edge = self.emit_rvalue(&args[0]);
                let x = self.emit_rvalue(&args[1]);
                let ct = x.ty.clone();
                let eid = self.coerce_to(edge, &ct);
                Some(self.glsl_ext(spirv::GLSL_STEP, ct, vec![eid, x.id]))
            }
            "smoothstep" if args.len() == 3 => {
                let e0 = self.emit_rvalue(&args[0]);
                let e1 = self.emit_rvalue(&args[1]);
                let x = self.emit_rvalue(&args[2]);
                let ct = x.ty.clone();
                let e0i = self.coerce_to(e0, &ct);
                let e1i = self.coerce_to(e1, &ct);
                Some(self.glsl_ext(spirv::GLSL_SMOOTH_STEP, ct, vec![e0i, e1i, x.id]))
            }
            "fma" if args.len() == 3 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                let c = self.emit_rvalue(&args[2]);
                Some(self.glsl_ext(spirv::GLSL_FMA, a.ty, vec![a.id, b.id, c.id]))
            }
            "length" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                let ret = SemType::Scalar(a.ty.scalar_kind().unwrap_or(ScalarKind::F32));
                Some(self.glsl_ext(spirv::GLSL_LENGTH, ret, vec![a.id]))
            }
            "distance" if args.len() == 2 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                let ret = SemType::Scalar(a.ty.scalar_kind().unwrap_or(ScalarKind::F32));
                Some(self.glsl_ext(spirv::GLSL_DISTANCE, ret, vec![a.id, b.id]))
            }
            "dot" if args.len() == 2 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                let ret = SemType::Scalar(a.ty.scalar_kind().unwrap_or(ScalarKind::F32));
                let spv = self.lower_type(&ret, None);
                let id = if matches!(a.ty, SemType::Scalar(_)) {
                    self.emit_inst(spirv::OP_F_MUL, spv, vec![a.id, b.id])
                } else {
                    self.emit_inst(spirv::OP_DOT, spv, vec![a.id, b.id])
                };
                Some(Val::rvalue(ret, id))
            }
            "cross" if args.len() == 2 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                Some(self.glsl_ext(spirv::GLSL_CROSS, a.ty, vec![a.id, b.id]))
            }
            "reflect" if args.len() == 2 => {
                let i = self.emit_rvalue(&args[0]);
                let n = self.emit_rvalue(&args[1]);
                Some(self.glsl_ext(spirv::GLSL_REFLECT, i.ty, vec![i.id, n.id]))
            }
            "refract" if args.len() == 3 => {
                let i = self.emit_rvalue(&args[0]);
                let n = self.emit_rvalue(&args[1]);
                let eta = self.emit_rvalue(&args[2]);
                Some(self.glsl_ext(spirv::GLSL_REFRACT, i.ty, vec![i.id, n.id, eta.id]))
            }
            "faceforward" if args.len() == 3 => {
                let n = self.emit_rvalue(&args[0]);
                let i = self.emit_rvalue(&args[1]);
                let nref = self.emit_rvalue(&args[2]);
                Some(self.glsl_ext(spirv::GLSL_FACE_FORWARD, n.ty, vec![n.id, i.id, nref.id]))
            }
            "transpose" if args.len() == 1 => {
                let m = self.emit_rvalue(&args[0]);
                let ret = match m.ty {
                    SemType::Mat { scalar, cols, rows } => {
                        SemType::Mat { scalar, cols: rows, rows: cols }
                    }
                    other => other,
                };
                let spv = self.lower_type(&ret, None);
                let id = self.emit_inst(spirv::OP_TRANSPOSE, spv, vec![m.id]);
                Some(Val::rvalue(ret, id))
            }
            "outerProduct" if args.len() == 2 => {
                let c = self.emit_rvalue(&args[0]);
                let r = self.emit_rvalue(&args[1]);
                let sk = c.ty.scalar_kind().unwrap_or(ScalarKind::F32);
                let rows = c.ty.component_count();
                let cols = r.ty.component_count();
                let ret = SemType::Mat { scalar: sk, cols, rows };
                let spv = self.lower_type(&ret, None);
                let id = self.emit_inst(spirv::OP_OUTER_PRODUCT, spv, vec![c.id, r.id]);
                Some(Val::rvalue(ret, id))
            }
            "mod" if args.len() == 2 => {
                let x = self.emit_rvalue(&args[0]);
                let y = self.emit_rvalue(&args[1]);
                let ct = x.ty.clone();
                let yid = self.coerce_to(y, &ct);
                let spv = self.lower_type(&ct, None);
                let id = self.emit_inst(spirv::OP_F_MOD, spv, vec![x.id, yid]);
                Some(Val::rvalue(ct, id))
            }
            "any" | "all" | "isnan" | "isinf" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                let (op, ret) = match name {
                    "any" => (spirv::OP_ANY, SemType::Scalar(ScalarKind::Bool)),
                    "all" => (spirv::OP_ALL, SemType::Scalar(ScalarKind::Bool)),
                    "isnan" => (spirv::OP_IS_NAN, a.ty.with_scalar(ScalarKind::Bool)),
                    _ => (spirv::OP_IS_INF, a.ty.with_scalar(ScalarKind::Bool)),
                };
                let spv = self.lower_type(&ret, None);
                let id = self.emit_inst(op, spv, vec![a.id]);
                Some(Val::rvalue(ret, id))
            }
            "dFdx" | "dFdy" | "fwidth" | "dFdxFine" | "dFdyFine" | "fwidthFine"
            | "dFdxCoarse" | "dFdyCoarse" | "fwidthCoarse" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                let op = match name {
                    "dFdx" => spirv::OP_DPDX,
                    "dFdy" => spirv::OP_DPDY,
                    "dFdxFine" => { self.module.add_cap(spirv::CAP_DERIVATIVE_CONTROL); spirv::OP_DPDX_FINE }
                    "dFdyFine" => { self.module.add_cap(spirv::CAP_DERIVATIVE_CONTROL); spirv::OP_DPDY_FINE }
                    "fwidthFine" => { self.module.add_cap(spirv::CAP_DERIVATIVE_CONTROL); spirv::OP_FWIDTH_FINE }
                    "dFdxCoarse" => { self.module.add_cap(spirv::CAP_DERIVATIVE_CONTROL); spirv::OP_DPDX_COARSE }
                    "dFdyCoarse" => { self.module.add_cap(spirv::CAP_DERIVATIVE_CONTROL); spirv::OP_DPDY_COARSE }
                    "fwidthCoarse" => { self.module.add_cap(spirv::CAP_DERIVATIVE_CONTROL); spirv::OP_FWIDTH_COARSE }
                    _ => spirv::OP_FWIDTH,
                };
                let spv = self.lower_type(&a.ty, None);
                let id = self.emit_inst(op, spv, vec![a.id]);
                Some(Val::rvalue(a.ty, id))
            }
            "interpolateAtCentroid" if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_INTERPOLATION_FUNCTION);
                let v = self.emit_expr(&args[0]);
                let ptr = v.ptr_id?;
                Some(self.glsl_ext(spirv::GLSL_INTERPOLATE_AT_CENTROID, v.ty, vec![ptr]))
            }
            "interpolateAtSample" | "interpolateAtOffset" if args.len() == 2 => {
                self.module.add_cap(spirv::CAP_INTERPOLATION_FUNCTION);
                let v = self.emit_expr(&args[0]);
                let ptr = v.ptr_id?;
                let p = self.emit_rvalue(&args[1]);
                let op = if name == "interpolateAtSample" {
                    spirv::GLSL_INTERPOLATE_AT_SAMPLE
                } else {
                    spirv::GLSL_INTERPOLATE_AT_OFFSET
                };
                Some(self.glsl_ext(op, v.ty, vec![ptr, p.id]))
            }
            "ldexp" if args.len() == 2 => {
                let x = self.emit_rvalue(&args[0]);
                let e = self.emit_rvalue(&args[1]);
                Some(self.glsl_ext(spirv::GLSL_LDEXP, x.ty, vec![x.id, e.id]))
            }
            "frexp" if args.len() == 2 => {
                let x = self.emit_rvalue(&args[0]);
                let out_e = self.emit_expr(&args[1]);
                let exp_ty = out_e.ty.clone();
                let x_spv = self.lower_type(&x.ty, None);
                let e_spv = self.lower_type(&exp_ty, None);
                let s_idx = self.structs.len();
                self.structs.push(crate::types::StructInfo { name: "__frexp".into(), fields: Vec::new() });
                let tag = self.module.alloc_id();
                let st_ty = self.module.intern_type(crate::ir::TypeDef::Struct {
                    id_tag: tag,
                    members: vec![x_spv, e_spv],
                });
                let _ = s_idx;
                let res = self.emit_inst(spirv::OP_EXT_INST, st_ty, vec![self.module.glsl_ext_id, spirv::GLSL_FREXP_STRUCT, x.id]);
                let frac = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, x_spv, vec![res, 0]);
                let exp = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, e_spv, vec![res, 1]);
                self.emit_store(&out_e, exp);
                Some(Val::rvalue(x.ty, frac))
            }
            "modf" if args.len() == 2 => {
                let x = self.emit_rvalue(&args[0]);
                let out_i = self.emit_expr(&args[1]);
                let x_spv = self.lower_type(&x.ty, None);
                let tag = self.module.alloc_id();
                let st_ty = self.module.intern_type(crate::ir::TypeDef::Struct {
                    id_tag: tag,
                    members: vec![x_spv, x_spv],
                });
                let res = self.emit_inst(spirv::OP_EXT_INST, st_ty, vec![self.module.glsl_ext_id, spirv::GLSL_MODF_STRUCT, x.id]);
                let frac = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, x_spv, vec![res, 0]);
                let whole = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, x_spv, vec![res, 1]);
                self.emit_store(&out_i, whole);
                Some(Val::rvalue(x.ty, frac))
            }
            "matrixCompMult" if args.len() == 2 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                let SemType::Mat { scalar, cols, rows } = a.ty else { return None };
                let col_spv = self.lower_type(&SemType::Vec { scalar, count: rows }, None);
                let mat_spv = self.lower_type(&a.ty, None);
                let mut cs = Vec::with_capacity(cols as usize);
                for c in 0..cols {
                    let ca = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, col_spv, vec![a.id, c]);
                    let cb = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, col_spv, vec![b.id, c]);
                    cs.push(self.emit_inst(spirv::OP_F_MUL, col_spv, vec![ca, cb]));
                }
                let id = self.emit_inst(spirv::OP_COMPOSITE_CONSTRUCT, mat_spv, cs);
                Some(Val::rvalue(a.ty, id))
            }
            "uaddCarry" | "usubBorrow" | "umulExtended" | "imulExtended" if args.len() >= 3 => {
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                let a_spv = self.lower_type(&a.ty, None);
                let tag = self.module.alloc_id();
                let st_ty = self.module.intern_type(crate::ir::TypeDef::Struct {
                    id_tag: tag,
                    members: vec![a_spv, a_spv],
                });
                if name == "umulExtended" || name == "imulExtended" {
                    if args.len() < 4 { return None; }
                    let out_msb = self.emit_expr(&args[2]);
                    let out_lsb = self.emit_expr(&args[3]);
                    let op = if name == "umulExtended" { spirv::OP_U_MUL_EXTENDED } else { spirv::OP_S_MUL_EXTENDED };
                    let res = self.emit_inst(op, st_ty, vec![a.id, b.id]);
                    let lsb = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, a_spv, vec![res, 0]);
                    let msb = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, a_spv, vec![res, 1]);
                    self.emit_store(&out_msb, msb);
                    self.emit_store(&out_lsb, lsb);
                    return Some(Val::rvalue(SemType::Void, 0));
                }
                let out_c = self.emit_expr(&args[2]);
                let op = if name == "uaddCarry" { spirv::OP_I_ADD_CARRY } else { spirv::OP_I_SUB_BORROW };
                let res = self.emit_inst(op, st_ty, vec![a.id, b.id]);
                let val = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, a_spv, vec![res, 0]);
                let carry = self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, a_spv, vec![res, 1]);
                self.emit_store(&out_c, carry);
                Some(Val::rvalue(a.ty, val))
            }
            "packUint2x32" | "packInt2x32" | "unpackUint2x32" | "unpackInt2x32" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                let ret = match name {
                    "packUint2x32" => SemType::Scalar(ScalarKind::U64),
                    "packInt2x32" => SemType::Scalar(ScalarKind::I64),
                    "unpackUint2x32" => SemType::Vec { scalar: ScalarKind::U32, count: 2 },
                    _ => SemType::Vec { scalar: ScalarKind::I32, count: 2 },
                };
                let spv = self.lower_type(&ret, None);
                let id = self.emit_inst(spirv::OP_BITCAST, spv, vec![a.id]);
                Some(Val::rvalue(ret, id))
            }
            "floatBitsToInt" | "floatBitsToUint" | "intBitsToFloat" | "uintBitsToFloat"
            | "uint64BitsToDouble" | "doubleBitsToUint64" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                let sk = match name {
                    "floatBitsToInt" => ScalarKind::I32,
                    "floatBitsToUint" => ScalarKind::U32,
                    "uint64BitsToDouble" => ScalarKind::F64,
                    "doubleBitsToUint64" => ScalarKind::U64,
                    _ => ScalarKind::F32,
                };
                let ret = a.ty.with_scalar(sk);
                let spv = self.lower_type(&ret, None);
                let id = self.emit_inst(spirv::OP_BITCAST, spv, vec![a.id]);
                Some(Val::rvalue(ret, id))
            }
            "packHalf2x16" | "packUnorm2x16" | "packSnorm2x16" | "packUnorm4x8"
            | "packSnorm4x8" | "unpackHalf2x16" | "unpackUnorm2x16" | "unpackSnorm2x16"
            | "unpackUnorm4x8" | "unpackSnorm4x8" | "packDouble2x32" | "unpackDouble2x32"
                if args.len() == 1 =>
            {
                let a = self.emit_rvalue(&args[0]);
                let (op, ret) = match name {
                    "packHalf2x16" => (spirv::GLSL_PACK_HALF_2X16, SemType::Scalar(ScalarKind::U32)),
                    "packUnorm2x16" => (spirv::GLSL_PACK_UNORM_2X16, SemType::Scalar(ScalarKind::U32)),
                    "packSnorm2x16" => (spirv::GLSL_PACK_SNORM_2X16, SemType::Scalar(ScalarKind::U32)),
                    "packUnorm4x8" => (spirv::GLSL_PACK_UNORM_4X8, SemType::Scalar(ScalarKind::U32)),
                    "packSnorm4x8" => (spirv::GLSL_PACK_SNORM_4X8, SemType::Scalar(ScalarKind::U32)),
                    "unpackHalf2x16" => (spirv::GLSL_UNPACK_HALF_2X16, SemType::Vec { scalar: ScalarKind::F32, count: 2 }),
                    "unpackUnorm2x16" => (spirv::GLSL_UNPACK_UNORM_2X16, SemType::Vec { scalar: ScalarKind::F32, count: 2 }),
                    "unpackSnorm2x16" => (spirv::GLSL_UNPACK_SNORM_2X16, SemType::Vec { scalar: ScalarKind::F32, count: 2 }),
                    "unpackUnorm4x8" => (spirv::GLSL_UNPACK_UNORM_4X8, SemType::Vec { scalar: ScalarKind::F32, count: 4 }),
                    "unpackSnorm4x8" => (spirv::GLSL_UNPACK_SNORM_4X8, SemType::Vec { scalar: ScalarKind::F32, count: 4 }),
                    "packDouble2x32" => (spirv::GLSL_PACK_DOUBLE_2X32, SemType::Scalar(ScalarKind::F64)),
                    _ => (spirv::GLSL_UNPACK_DOUBLE_2X32, SemType::Vec { scalar: ScalarKind::U32, count: 2 }),
                };
                Some(self.glsl_ext(op, ret, vec![a.id]))
            }
            "bitCount" | "bitfieldReverse" | "findLSB" | "findMSB" if args.len() == 1 => {
                let a = self.emit_rvalue(&args[0]);
                match name {
                    "bitCount" => {
                        let ret = a.ty.with_scalar(ScalarKind::I32);
                        let spv = self.lower_type(&ret, None);
                        let id = self.emit_inst(spirv::OP_BIT_COUNT, spv, vec![a.id]);
                        Some(Val::rvalue(ret, id))
                    }
                    "bitfieldReverse" => {
                        let spv = self.lower_type(&a.ty, None);
                        let id = self.emit_inst(spirv::OP_BIT_REVERSE, spv, vec![a.id]);
                        Some(Val::rvalue(a.ty, id))
                    }
                    "findLSB" => {
                        let ret = a.ty.with_scalar(ScalarKind::I32);
                        Some(self.glsl_ext(spirv::GLSL_FIND_I_LSB, ret, vec![a.id]))
                    }
                    _ => {
                        let op = if a.ty.is_signed_int() {
                            spirv::GLSL_FIND_S_MSB
                        } else {
                            spirv::GLSL_FIND_U_MSB
                        };
                        let ret = a.ty.with_scalar(ScalarKind::I32);
                        Some(self.glsl_ext(op, ret, vec![a.id]))
                    }
                }
            }
            "bitfieldExtract" if args.len() == 3 => {
                let v = self.emit_rvalue(&args[0]);
                let off = self.emit_rvalue(&args[1]);
                let cnt = self.emit_rvalue(&args[2]);
                let op = if v.ty.is_signed_int() {
                    spirv::OP_BIT_FIELD_S_EXTRACT
                } else {
                    spirv::OP_BIT_FIELD_U_EXTRACT
                };
                let spv = self.lower_type(&v.ty, None);
                let id = self.emit_inst(op, spv, vec![v.id, off.id, cnt.id]);
                Some(Val::rvalue(v.ty, id))
            }
            "bitfieldInsert" if args.len() == 4 => {
                let base = self.emit_rvalue(&args[0]);
                let ins = self.emit_rvalue(&args[1]);
                let off = self.emit_rvalue(&args[2]);
                let cnt = self.emit_rvalue(&args[3]);
                let spv = self.lower_type(&base.ty, None);
                let id = self.emit_inst(spirv::OP_BIT_FIELD_INSERT, spv, vec![base.id, ins.id, off.id, cnt.id]);
                Some(Val::rvalue(base.ty, id))
            }
            "equal" | "notEqual" | "lessThan" | "lessThanEqual" | "greaterThan"
            | "greaterThanEqual" if args.len() == 2 => {
                let bop = match name {
                    "equal" => crate::ast::BinOp::Eq,
                    "notEqual" => crate::ast::BinOp::Ne,
                    "lessThan" => crate::ast::BinOp::Lt,
                    "lessThanEqual" => crate::ast::BinOp::Le,
                    "greaterThan" => crate::ast::BinOp::Gt,
                    _ => crate::ast::BinOp::Ge,
                };
                let a = self.emit_rvalue(&args[0]);
                let b = self.emit_rvalue(&args[1]);
                Some(self.emit_comp_compare(bop, a, b))
            }
            _ => None,
        }
    }
}
