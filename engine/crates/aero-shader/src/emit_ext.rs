//! Subgroup (`GL_KHR_shader_subgroup_*`) and ray query (`GL_EXT_ray_query`) built-in lowering.
use crate::ast::Expr;
use crate::diag::Span;
use crate::emit::{Emitter, Val};
use crate::reflect::ScalarKind;
use crate::spirv;
use crate::types::SemType;

impl<'a> Emitter<'a> {
    pub fn try_emit_subgroup_call(&mut self, name: &str, args: &[Expr], _sp: Span) -> Option<Val> {
        let scope = spirv::SCOPE_SUBGROUP;
        match name {
            "subgroupBarrier" => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM);
                let s = self.module.const_u32(scope);
                let sem = self.module.const_u32(
                    spirv::SEM_ACQUIRE_RELEASE | spirv::SEM_SUBGROUP_MEM | spirv::SEM_WORKGROUP_MEM,
                );
                self.emit_void(spirv::OP_CONTROL_BARRIER, vec![s, s, sem]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "subgroupMemoryBarrier" | "subgroupMemoryBarrierBuffer"
            | "subgroupMemoryBarrierShared" | "subgroupMemoryBarrierImage" => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM);
                let s = self.module.const_u32(scope);
                let extra = match name {
                    "subgroupMemoryBarrierBuffer" => spirv::SEM_UNIFORM_MEM,
                    "subgroupMemoryBarrierShared" => spirv::SEM_WORKGROUP_MEM,
                    "subgroupMemoryBarrierImage" => spirv::SEM_IMAGE_MEM,
                    _ => spirv::SEM_UNIFORM_MEM | spirv::SEM_WORKGROUP_MEM | spirv::SEM_IMAGE_MEM,
                };
                let sem = self.module.const_u32(
                    spirv::SEM_ACQUIRE_RELEASE | spirv::SEM_SUBGROUP_MEM | extra,
                );
                self.emit_void(spirv::OP_MEMORY_BARRIER, vec![s, sem]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "subgroupElect" => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM);
                let s = self.module.const_u32(scope);
                let bty = self.module.ty_bool();
                let id = self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_ELECT, bty, vec![s]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), id))
            }
            "subgroupAll" | "subgroupAny" | "subgroupAllEqual" if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_VOTE);
                let a = self.emit_rvalue(&args[0]);
                let s = self.module.const_u32(scope);
                let bty = self.module.ty_bool();
                let op = match name {
                    "subgroupAll" => spirv::OP_GROUP_NON_UNIFORM_ALL,
                    "subgroupAny" => spirv::OP_GROUP_NON_UNIFORM_ANY,
                    _ => spirv::OP_GROUP_NON_UNIFORM_ALL_EQUAL,
                };
                let id = self.emit_inst(op, bty, vec![s, a.id]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), id))
            }
            "subgroupBroadcast" if args.len() == 2 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_BALLOT);
                let v = self.emit_rvalue(&args[0]);
                let idx = self.emit_rvalue(&args[1]);
                let s = self.module.const_u32(scope);
                let ty = self.lower_type(&v.ty, None);
                let id = self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_BROADCAST, ty, vec![s, v.id, idx.id]);
                Some(Val::rvalue(v.ty, id))
            }
            "subgroupBroadcastFirst" if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_BALLOT);
                let v = self.emit_rvalue(&args[0]);
                let s = self.module.const_u32(scope);
                let ty = self.lower_type(&v.ty, None);
                let id = self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_BROADCAST_FIRST, ty, vec![s, v.id]);
                Some(Val::rvalue(v.ty, id))
            }
            "subgroupBallot" if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_BALLOT);
                let p = self.emit_rvalue(&args[0]);
                let s = self.module.const_u32(scope);
                let ret = SemType::Vec { scalar: ScalarKind::U32, count: 4 };
                let ty = self.lower_type(&ret, None);
                let id = self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_BALLOT, ty, vec![s, p.id]);
                Some(Val::rvalue(ret, id))
            }
            "subgroupInverseBallot" if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_BALLOT);
                let v = self.emit_rvalue(&args[0]);
                let s = self.module.const_u32(scope);
                let ty = self.module.ty_bool();
                let id = self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_INVERSE_BALLOT, ty, vec![s, v.id]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), id))
            }
            "subgroupBallotBitExtract" if args.len() == 2 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_BALLOT);
                let v = self.emit_rvalue(&args[0]);
                let i = self.emit_rvalue(&args[1]);
                let s = self.module.const_u32(scope);
                let ty = self.module.ty_bool();
                let id = self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_BALLOT_BIT_EXTRACT, ty, vec![s, v.id, i.id]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), id))
            }
            "subgroupBallotBitCount" | "subgroupBallotInclusiveBitCount"
            | "subgroupBallotExclusiveBitCount" if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_BALLOT);
                let v = self.emit_rvalue(&args[0]);
                let s = self.module.const_u32(scope);
                let gop = match name {
                    "subgroupBallotInclusiveBitCount" => spirv::GROUP_OP_INCLUSIVE_SCAN,
                    "subgroupBallotExclusiveBitCount" => spirv::GROUP_OP_EXCLUSIVE_SCAN,
                    _ => spirv::GROUP_OP_REDUCE,
                };
                let ty = self.module.ty_int(32, false);
                let id = self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_BALLOT_BIT_COUNT, ty, vec![s, gop, v.id]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::U32), id))
            }
            "subgroupBallotFindLSB" | "subgroupBallotFindMSB" if args.len() == 1 => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_BALLOT);
                let v = self.emit_rvalue(&args[0]);
                let s = self.module.const_u32(scope);
                let op = if name == "subgroupBallotFindLSB" {
                    spirv::OP_GROUP_NON_UNIFORM_BALLOT_FIND_LSB
                } else {
                    spirv::OP_GROUP_NON_UNIFORM_BALLOT_FIND_MSB
                };
                let ty = self.module.ty_int(32, false);
                let id = self.emit_inst(op, ty, vec![s, v.id]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::U32), id))
            }
            "subgroupShuffle" | "subgroupShuffleXor" | "subgroupShuffleUp"
            | "subgroupShuffleDown" if args.len() == 2 => {
                let cap = if matches!(name, "subgroupShuffleUp" | "subgroupShuffleDown") {
                    spirv::CAP_GROUP_NON_UNIFORM_SHUFFLE_REL
                } else {
                    spirv::CAP_GROUP_NON_UNIFORM_SHUFFLE
                };
                self.module.add_cap(cap);
                let v = self.emit_rvalue(&args[0]);
                let i = self.emit_rvalue(&args[1]);
                let s = self.module.const_u32(scope);
                let op = match name {
                    "subgroupShuffle" => spirv::OP_GROUP_NON_UNIFORM_SHUFFLE,
                    "subgroupShuffleXor" => spirv::OP_GROUP_NON_UNIFORM_SHUFFLE_XOR,
                    "subgroupShuffleUp" => spirv::OP_GROUP_NON_UNIFORM_SHUFFLE_UP,
                    _ => spirv::OP_GROUP_NON_UNIFORM_SHUFFLE_DOWN,
                };
                let ty = self.lower_type(&v.ty, None);
                let id = self.emit_inst(op, ty, vec![s, v.id, i.id]);
                Some(Val::rvalue(v.ty, id))
            }
            "subgroupQuadBroadcast" | "subgroupQuadSwapHorizontal"
            | "subgroupQuadSwapVertical" | "subgroupQuadSwapDiagonal" => {
                self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_QUAD);
                let v = self.emit_rvalue(&args[0]);
                let s = self.module.const_u32(scope);
                let ty = self.lower_type(&v.ty, None);
                let id = if name == "subgroupQuadBroadcast" && args.len() == 2 {
                    let i = self.emit_rvalue(&args[1]);
                    self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_QUAD_BROADCAST, ty, vec![s, v.id, i.id])
                } else {
                    let dir = match name {
                        "subgroupQuadSwapHorizontal" => 0,
                        "subgroupQuadSwapVertical" => 1,
                        _ => 2,
                    };
                    let d = self.module.const_u32(dir);
                    self.emit_inst(spirv::OP_GROUP_NON_UNIFORM_QUAD_SWAP, ty, vec![s, v.id, d])
                };
                Some(Val::rvalue(v.ty, id))
            }
            _ => self.try_emit_subgroup_arith(name, args),
        }
    }

    fn try_emit_subgroup_arith(&mut self, name: &str, args: &[Expr]) -> Option<Val> {
        if args.len() != 1 {
            return None;
        }
        let (gop, base) = if let Some(b) = name.strip_prefix("subgroupInclusive") {
            (spirv::GROUP_OP_INCLUSIVE_SCAN, b)
        } else if let Some(b) = name.strip_prefix("subgroupExclusive") {
            (spirv::GROUP_OP_EXCLUSIVE_SCAN, b)
        } else if let Some(b) = name.strip_prefix("subgroup") {
            (spirv::GROUP_OP_REDUCE, b)
        } else {
            return None;
        };
        if !matches!(base, "Add" | "Mul" | "Min" | "Max" | "And" | "Or" | "Xor") {
            return None;
        }
        self.module.add_cap(spirv::CAP_GROUP_NON_UNIFORM_ARITHMETIC);
        let v = self.emit_rvalue(&args[0]);
        let is_f = v.ty.is_float();
        let is_s = v.ty.is_signed_int();
        let op = match base {
            "Add" => if is_f { spirv::OP_GROUP_NON_UNIFORM_F_ADD } else { spirv::OP_GROUP_NON_UNIFORM_I_ADD },
            "Mul" => if is_f { spirv::OP_GROUP_NON_UNIFORM_F_MUL } else { spirv::OP_GROUP_NON_UNIFORM_I_MUL },
            "Min" => if is_f {
                spirv::OP_GROUP_NON_UNIFORM_F_MIN
            } else if is_s {
                spirv::OP_GROUP_NON_UNIFORM_S_MIN
            } else {
                spirv::OP_GROUP_NON_UNIFORM_U_MIN
            },
            "Max" => if is_f {
                spirv::OP_GROUP_NON_UNIFORM_F_MAX
            } else if is_s {
                spirv::OP_GROUP_NON_UNIFORM_S_MAX
            } else {
                spirv::OP_GROUP_NON_UNIFORM_U_MAX
            },
            "And" => spirv::OP_GROUP_NON_UNIFORM_BITWISE_AND,
            "Or" => spirv::OP_GROUP_NON_UNIFORM_BITWISE_OR,
            _ => spirv::OP_GROUP_NON_UNIFORM_BITWISE_XOR,
        };
        let s = self.module.const_u32(spirv::SCOPE_SUBGROUP);
        let ty = self.lower_type(&v.ty, None);
        let id = self.emit_inst(op, ty, vec![s, gop, v.id]);
        Some(Val::rvalue(v.ty, id))
    }

    pub fn try_emit_ray_query_call(&mut self, name: &str, args: &[Expr], _sp: Span) -> Option<Val> {
        if !name.starts_with("rayQuery") {
            return None;
        }
        self.module.add_cap(spirv::CAP_RAY_QUERY_KHR);
        self.module.add_ext("SPV_KHR_ray_query");
        let rq = self.emit_expr(&args[0]);
        let rq_ptr = rq.ptr_id?;
        match name {
            "rayQueryInitializeEXT" if args.len() == 8 => {
                let accel = self.emit_rvalue(&args[1]);
                let flags = self.emit_rvalue(&args[2]);
                let mask = self.emit_rvalue(&args[3]);
                let origin = self.emit_rvalue(&args[4]);
                let tmin = self.emit_rvalue(&args[5]);
                let dir = self.emit_rvalue(&args[6]);
                let tmax = self.emit_rvalue(&args[7]);
                self.emit_void(
                    spirv::OP_RAY_QUERY_INITIALIZE_KHR,
                    vec![rq_ptr, accel.id, flags.id, mask.id, origin.id, tmin.id, dir.id, tmax.id],
                );
                Some(Val::rvalue(SemType::Void, 0))
            }
            "rayQueryProceedEXT" if args.len() == 1 => {
                let bty = self.module.ty_bool();
                let id = self.emit_inst(spirv::OP_RAY_QUERY_PROCEED_KHR, bty, vec![rq_ptr]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), id))
            }
            "rayQueryTerminateEXT" if args.len() == 1 => {
                self.emit_void(spirv::OP_RAY_QUERY_TERMINATE_KHR, vec![rq_ptr]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "rayQueryConfirmIntersectionEXT" if args.len() == 1 => {
                self.emit_void(spirv::OP_RAY_QUERY_CONFIRM_INTERSECTION_KHR, vec![rq_ptr]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "rayQueryGenerateIntersectionEXT" if args.len() == 2 => {
                let t = self.emit_rvalue(&args[1]);
                self.emit_void(spirv::OP_RAY_QUERY_GENERATE_INTERSECTION_KHR, vec![rq_ptr, t.id]);
                Some(Val::rvalue(SemType::Void, 0))
            }
            "rayQueryGetIntersectionTypeEXT" if args.len() == 2 => {
                let c_id = match crate::const_eval::eval_const(&args[1], &self.const_env) {
                    Some(crate::const_eval::ConstVal::Bool(b)) => self.module.const_u32(u32::from(b)),
                    _ => {
                        let committed = self.emit_rvalue(&args[1]);
                        self.coerce_to(committed, &SemType::Scalar(ScalarKind::U32))
                    }
                };
                let uty = self.module.ty_int(32, false);
                let id = self.emit_inst(
                    spirv::OP_RAY_QUERY_GET_INTERSECTION_TYPE_KHR,
                    uty,
                    vec![rq_ptr, c_id],
                );
                Some(Val::rvalue(SemType::Scalar(ScalarKind::U32), id))
            }
            "rayQueryGetRayTMinEXT" if args.len() == 1 => {
                let fty = self.module.ty_float(32);
                let id = self.emit_inst(spirv::OP_RAY_QUERY_GET_RAY_T_MIN_KHR, fty, vec![rq_ptr]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::F32), id))
            }
            "rayQueryGetRayFlagsEXT" if args.len() == 1 => {
                let uty = self.module.ty_int(32, false);
                let id = self.emit_inst(spirv::OP_RAY_QUERY_GET_RAY_FLAGS_KHR, uty, vec![rq_ptr]);
                Some(Val::rvalue(SemType::Scalar(ScalarKind::U32), id))
            }
            "rayQueryGetWorldRayDirectionEXT" | "rayQueryGetWorldRayOriginEXT" if args.len() == 1 => {
                let op = if name == "rayQueryGetWorldRayDirectionEXT" {
                    spirv::OP_RAY_QUERY_GET_WORLD_RAY_DIRECTION_KHR
                } else {
                    spirv::OP_RAY_QUERY_GET_WORLD_RAY_ORIGIN_KHR
                };
                let ret = SemType::Vec { scalar: ScalarKind::F32, count: 3 };
                let ty = self.lower_type(&ret, None);
                let id = self.emit_inst(op, ty, vec![rq_ptr]);
                Some(Val::rvalue(ret, id))
            }
            "rayQueryGetIntersectionCandidateAABBOpaqueEXT" if args.len() == 1 => {
                let bty = self.module.ty_bool();
                let id = self.emit_inst(
                    spirv::OP_RAY_QUERY_GET_INTERSECTION_CANDIDATE_AABB_OPAQUE_KHR,
                    bty,
                    vec![rq_ptr],
                );
                Some(Val::rvalue(SemType::Scalar(ScalarKind::Bool), id))
            }
            _ if args.len() == 2 => {
                let c_id = match crate::const_eval::eval_const(&args[1], &self.const_env) {
                    Some(crate::const_eval::ConstVal::Bool(b)) => self.module.const_u32(u32::from(b)),
                    _ => {
                        let committed = self.emit_rvalue(&args[1]);
                        self.coerce_to(committed, &SemType::Scalar(ScalarKind::U32))
                    }
                };
                let (op, ret) = match name {
                    "rayQueryGetIntersectionTEXT" => {
                        (spirv::OP_RAY_QUERY_GET_INTERSECTION_T_KHR, SemType::Scalar(ScalarKind::F32))
                    }
                    "rayQueryGetIntersectionInstanceCustomIndexEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_INSTANCE_CUSTOM_INDEX_KHR,
                        SemType::Scalar(ScalarKind::I32),
                    ),
                    "rayQueryGetIntersectionInstanceIdEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_INSTANCE_ID_KHR,
                        SemType::Scalar(ScalarKind::I32),
                    ),
                    "rayQueryGetIntersectionInstanceShaderBindingTableRecordOffsetEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_INSTANCE_SBT_OFFSET_KHR,
                        SemType::Scalar(ScalarKind::U32),
                    ),
                    "rayQueryGetIntersectionGeometryIndexEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_GEOMETRY_INDEX_KHR,
                        SemType::Scalar(ScalarKind::I32),
                    ),
                    "rayQueryGetIntersectionPrimitiveIndexEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_PRIMITIVE_INDEX_KHR,
                        SemType::Scalar(ScalarKind::I32),
                    ),
                    "rayQueryGetIntersectionBarycentricsEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_BARYCENTRICS_KHR,
                        SemType::Vec { scalar: ScalarKind::F32, count: 2 },
                    ),
                    "rayQueryGetIntersectionFrontFaceEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_FRONT_FACE_KHR,
                        SemType::Scalar(ScalarKind::Bool),
                    ),
                    "rayQueryGetIntersectionObjectRayDirectionEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_OBJECT_RAY_DIRECTION_KHR,
                        SemType::Vec { scalar: ScalarKind::F32, count: 3 },
                    ),
                    "rayQueryGetIntersectionObjectRayOriginEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_OBJECT_RAY_ORIGIN_KHR,
                        SemType::Vec { scalar: ScalarKind::F32, count: 3 },
                    ),
                    "rayQueryGetIntersectionObjectToWorldEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_OBJECT_TO_WORLD_KHR,
                        SemType::Mat { scalar: ScalarKind::F32, cols: 4, rows: 3 },
                    ),
                    "rayQueryGetIntersectionWorldToObjectEXT" => (
                        spirv::OP_RAY_QUERY_GET_INTERSECTION_WORLD_TO_OBJECT_KHR,
                        SemType::Mat { scalar: ScalarKind::F32, cols: 4, rows: 3 },
                    ),
                    _ => return None,
                };
                let ty = self.lower_type(&ret, None);
                let id = self.emit_inst(op, ty, vec![rq_ptr, c_id]);
                Some(Val::rvalue(ret, id))
            }
            _ => None,
        }
    }
}
