//! Texture sampling, fetch, gather, query, image load/store, and image atomic built-ins.
use crate::ast::Expr;
use crate::diag::Span;
use crate::emit::{Emitter, Val};
use crate::reflect::ScalarKind;
use crate::spirv;
use crate::types::SemType;

impl<'a> Emitter<'a> {
    pub fn try_emit_tex_call(&mut self, name: &str, args: &[Expr], sp: Span) -> Option<Val> {
        match name {
            "texture" | "textureOffset" | "textureLod" | "textureLodOffset"
            | "textureGrad" | "textureGradOffset" | "textureProj" | "textureProjLod"
            | "textureGather" | "textureGatherOffset" | "texelFetch" | "texelFetchOffset"
            | "textureSize" | "textureQueryLevels" | "textureQueryLod"
            | "imageLoad" | "imageStore" | "imageSize" | "subpassLoad" => {
                Some(self.emit_tex_or_image(name, args, sp))
            }
            "imageAtomicAdd" | "imageAtomicMin" | "imageAtomicMax" | "imageAtomicAnd"
            | "imageAtomicOr" | "imageAtomicXor" | "imageAtomicExchange"
            | "imageAtomicCompSwap" => Some(self.emit_image_atomic(name, args, sp)),
            _ => None,
        }
    }

    fn emit_tex_or_image(&mut self, name: &str, args: &[Expr], sp: Span) -> Val {
        if args.is_empty() {
            self.err(sp, format!("{name} requires arguments"));
            return Val::rvalue(SemType::Vec { scalar: ScalarKind::F32, count: 4 }, self.module.const_f32(0.0));
        }
        let target = self.emit_rvalue(&args[0]);
        let (sampled_sk, dim, depth, arrayed) = match &target.ty {
            SemType::SampledImage { sampled, dim, depth, arrayed, .. } => (*sampled, *dim, *depth, *arrayed),
            SemType::Image { sampled, dim, depth, arrayed, .. } => (*sampled, *dim, *depth, *arrayed),
            _ => (ScalarKind::F32, spirv::DIM_2D, 0, 0),
        };
        let vec4_ty = SemType::Vec { scalar: sampled_sk, count: 4 };
        let f32_ty = SemType::Scalar(ScalarKind::F32);
        match name {
            "subpassLoad" => {
                let zero = self.module.const_i32(0);
                let i32_ty = self.module.ty_int(32, true);
                let v2_ty = self.module.ty_vec(i32_ty, 2);
                let z2 = self.module.const_composite(v2_ty, vec![zero, zero]);
                let spv = self.lower_type(&vec4_ty, None);
                let id = self.emit_inst(spirv::OP_IMAGE_READ, spv, vec![target.id, z2]);
                Val::rvalue(vec4_ty, id)
            }
            "imageSize" => {
                self.module.add_cap(spirv::CAP_IMAGE_QUERY);
                let ret = size_return_type(dim, arrayed);
                let spv = self.lower_type(&ret, None);
                let id = self.emit_inst(spirv::OP_IMAGE_QUERY_SIZE, spv, vec![target.id]);
                Val::rvalue(ret, id)
            }
            "imageLoad" if args.len() >= 2 => {
                let coord = self.emit_rvalue(&args[1]);
                let coord_ty = int_coord_type(coord.ty.component_count());
                let cid = self.coerce_to(coord, &coord_ty);
                let spv = self.lower_type(&vec4_ty, None);
                let id = self.emit_inst(spirv::OP_IMAGE_READ, spv, vec![target.id, cid]);
                Val::rvalue(vec4_ty, id)
            }
            "imageStore" if args.len() >= 3 => {
                let coord = self.emit_rvalue(&args[1]);
                let coord_ty = int_coord_type(coord.ty.component_count());
                let cid = self.coerce_to(coord, &coord_ty);
                let data = self.emit_rvalue(&args[2]);
                let did = self.coerce_to(data, &vec4_ty);
                self.emit_void(spirv::OP_IMAGE_WRITE, vec![target.id, cid, did]);
                Val::rvalue(SemType::Void, 0)
            }
            "textureSize" => {
                self.module.add_cap(spirv::CAP_IMAGE_QUERY);
                let img = self.extract_image_id(&target);
                let ret = size_return_type(dim, arrayed);
                let spv = self.lower_type(&ret, None);
                let id = if args.len() >= 2 && dim != spirv::DIM_BUFFER {
                    let lod = self.emit_rvalue(&args[1]);
                    let lod_id = self.coerce_to(lod, &SemType::Scalar(ScalarKind::I32));
                    self.emit_inst(spirv::OP_IMAGE_QUERY_SIZE_LOD, spv, vec![img, lod_id])
                } else {
                    self.emit_inst(spirv::OP_IMAGE_QUERY_SIZE, spv, vec![img])
                };
                Val::rvalue(ret, id)
            }
            "textureQueryLevels" => {
                self.module.add_cap(spirv::CAP_IMAGE_QUERY);
                let img = self.extract_image_id(&target);
                let ity = self.module.ty_int(32, true);
                let id = self.emit_inst(spirv::OP_IMAGE_QUERY_LEVELS, ity, vec![img]);
                Val::rvalue(SemType::Scalar(ScalarKind::I32), id)
            }
            "textureQueryLod" if args.len() >= 2 => {
                self.module.add_cap(spirv::CAP_IMAGE_QUERY);
                let coord = self.emit_rvalue(&args[1]);
                let ret = SemType::Vec { scalar: ScalarKind::F32, count: 2 };
                let spv = self.lower_type(&ret, None);
                let id = self.emit_inst(spirv::OP_IMAGE_QUERY_LOD, spv, vec![target.id, coord.id]);
                Val::rvalue(ret, id)
            }
            "texelFetch" | "texelFetchOffset" if args.len() >= 2 => {
                let img = self.extract_image_id(&target);
                let coord = self.emit_rvalue(&args[1]);
                let c_ty = int_coord_type(coord.ty.component_count());
                let cid = self.coerce_to(coord, &c_ty);
                let mut ops = vec![img, cid];
                if name == "texelFetch" && args.len() >= 3 && dim != spirv::DIM_BUFFER {
                    let lod = self.emit_rvalue(&args[2]);
                    let lod_id = self.coerce_to(lod, &SemType::Scalar(ScalarKind::I32));
                    ops.push(spirv::IMG_OP_LOD);
                    ops.push(lod_id);
                } else if name == "texelFetchOffset" && args.len() >= 4 {
                    let lod = self.emit_rvalue(&args[2]);
                    let lod_id = self.coerce_to(lod, &SemType::Scalar(ScalarKind::I32));
                    let off_id = self.emit_const_tex_offset(&args[3], dim);
                    ops.push(spirv::IMG_OP_LOD | spirv::IMG_OP_CONST_OFFSET);
                    ops.push(lod_id);
                    ops.push(off_id);
                }
                let spv = self.lower_type(&vec4_ty, None);
                let id = self.emit_inst(spirv::OP_IMAGE_FETCH, spv, ops);
                Val::rvalue(vec4_ty, id)
            }
            "textureGather" | "textureGatherOffset" if args.len() >= 2 => {
                let coord = self.emit_rvalue(&args[1]);
                if depth != 0 && args.len() >= 3 {
                    let dref = self.emit_rvalue(&args[2]);
                    let dref_id = self.coerce_to(dref, &f32_ty);
                    let mut ops = vec![target.id, coord.id, dref_id];
                    if name == "textureGatherOffset" && args.len() >= 4 {
                        let off_id = self.emit_const_tex_offset(&args[3], dim);
                        ops.push(spirv::IMG_OP_CONST_OFFSET);
                        ops.push(off_id);
                    }
                    let spv = self.lower_type(&vec4_ty, None);
                    let id = self.emit_inst(spirv::OP_IMAGE_DREF_GATHER, spv, ops);
                    Val::rvalue(vec4_ty, id)
                } else {
                    let comp = if name == "textureGather" && args.len() >= 3 {
                        let c = self.emit_rvalue(&args[2]);
                        self.coerce_to(c, &SemType::Scalar(ScalarKind::I32))
                    } else if name == "textureGatherOffset" && args.len() >= 4 {
                        let c = self.emit_rvalue(&args[3]);
                        self.coerce_to(c, &SemType::Scalar(ScalarKind::I32))
                    } else {
                        self.module.const_i32(0)
                    };
                    let mut ops = vec![target.id, coord.id, comp];
                    if name == "textureGatherOffset" && args.len() >= 3 {
                        let off = self.emit_rvalue(&args[2]);
                        ops.push(spirv::IMG_OP_OFFSET);
                        ops.push(off.id);
                        self.module.add_cap(spirv::CAP_IMAGE_GATHER_EXTENDED);
                    }
                    let spv = self.lower_type(&vec4_ty, None);
                    let id = self.emit_inst(spirv::OP_IMAGE_GATHER, spv, ops);
                    Val::rvalue(vec4_ty, id)
                }
            }
            "texture" | "textureOffset" if args.len() >= 2 => {
                let coord = self.emit_rvalue(&args[1]);
                if depth != 0 {
                    let dref_e = self.extract_shadow_dref(&coord);
                    let mut ops = vec![target.id, coord.id, dref_e];
                    if name == "textureOffset" && args.len() >= 3 {
                        let off_id = self.emit_const_tex_offset(&args[2], dim);
                        ops.push(spirv::IMG_OP_CONST_OFFSET);
                        ops.push(off_id);
                    }
                    let spv = self.lower_type(&f32_ty, None);
                    let id = self.emit_inst(spirv::OP_IMAGE_SAMPLE_DREF_IMPLICIT_LOD, spv, ops);
                    Val::rvalue(f32_ty, id)
                } else {
                    let mut ops = vec![target.id, coord.id];
                    let mut mask = 0u32;
                    let mut extra = Vec::new();
                    if name == "textureOffset" && args.len() >= 3 {
                        let off_id = self.emit_const_tex_offset(&args[2], dim);
                        mask |= spirv::IMG_OP_CONST_OFFSET;
                        extra.push(off_id);
                        if args.len() >= 4 {
                            let bias = self.emit_rvalue(&args[3]);
                            let bias_id = self.coerce_to(bias, &f32_ty);
                            mask = spirv::IMG_OP_BIAS | spirv::IMG_OP_CONST_OFFSET;
                            extra.insert(0, bias_id);
                        }
                    } else if args.len() >= 3 {
                        let bias = self.emit_rvalue(&args[2]);
                        let bias_id = self.coerce_to(bias, &f32_ty);
                        mask |= spirv::IMG_OP_BIAS;
                        extra.push(bias_id);
                    }
                    if mask != 0 {
                        ops.push(mask);
                        ops.extend_from_slice(&extra);
                    }
                    let spv = self.lower_type(&vec4_ty, None);
                    let id = self.emit_inst(spirv::OP_IMAGE_SAMPLE_IMPLICIT_LOD, spv, ops);
                    Val::rvalue(vec4_ty, id)
                }
            }
            "textureLod" | "textureLodOffset" if args.len() >= 3 => {
                let coord = self.emit_rvalue(&args[1]);
                let lod = self.emit_rvalue(&args[2]);
                let lod_id = self.coerce_to(lod, &f32_ty);
                let mut mask = spirv::IMG_OP_LOD;
                let mut extra = vec![lod_id];
                if name == "textureLodOffset" && args.len() >= 4 {
                    let off_id = self.emit_const_tex_offset(&args[3], dim);
                    mask |= spirv::IMG_OP_CONST_OFFSET;
                    extra.push(off_id);
                }
                if depth != 0 {
                    let dref = self.extract_shadow_dref(&coord);
                    let mut ops = vec![target.id, coord.id, dref, mask];
                    ops.extend_from_slice(&extra);
                    let spv = self.lower_type(&f32_ty, None);
                    let id = self.emit_inst(spirv::OP_IMAGE_SAMPLE_DREF_EXPLICIT_LOD, spv, ops);
                    Val::rvalue(f32_ty, id)
                } else {
                    let mut ops = vec![target.id, coord.id, mask];
                    ops.extend_from_slice(&extra);
                    let spv = self.lower_type(&vec4_ty, None);
                    let id = self.emit_inst(spirv::OP_IMAGE_SAMPLE_EXPLICIT_LOD, spv, ops);
                    Val::rvalue(vec4_ty, id)
                }
            }
            "textureGrad" | "textureGradOffset" if args.len() >= 4 => {
                let coord = self.emit_rvalue(&args[1]);
                let ddx = self.emit_rvalue(&args[2]);
                let ddy = self.emit_rvalue(&args[3]);
                let mut mask = spirv::IMG_OP_GRAD;
                let mut extra = vec![ddx.id, ddy.id];
                if name == "textureGradOffset" && args.len() >= 5 {
                    let off_id = self.emit_const_tex_offset(&args[4], dim);
                    mask |= spirv::IMG_OP_CONST_OFFSET;
                    extra.push(off_id);
                }
                let mut ops = vec![target.id, coord.id, mask];
                ops.extend_from_slice(&extra);
                let spv = self.lower_type(&vec4_ty, None);
                let id = self.emit_inst(spirv::OP_IMAGE_SAMPLE_EXPLICIT_LOD, spv, ops);
                Val::rvalue(vec4_ty, id)
            }
            "textureProj" | "textureProjLod" if args.len() >= 2 => {
                let coord = self.emit_rvalue(&args[1]);
                let spv = self.lower_type(&vec4_ty, None);
                let id = if name == "textureProjLod" && args.len() >= 3 {
                    let lod = self.emit_rvalue(&args[2]);
                    let lod_id = self.coerce_to(lod, &f32_ty);
                    self.emit_inst(
                        spirv::OP_IMAGE_SAMPLE_PROJ_EXPLICIT_LOD,
                        spv,
                        vec![target.id, coord.id, spirv::IMG_OP_LOD, lod_id],
                    )
                } else {
                    self.emit_inst(spirv::OP_IMAGE_SAMPLE_PROJ_IMPLICIT_LOD, spv, vec![target.id, coord.id])
                };
                Val::rvalue(vec4_ty, id)
            }
            _ => {
                self.err(sp, format!("invalid arguments for '{name}'"));
                Val::rvalue(vec4_ty, self.module.const_f32(0.0))
            }
        }
    }

    fn emit_image_atomic(&mut self, name: &str, args: &[Expr], sp: Span) -> Val {
        if args.len() < 3 {
            self.err(sp, format!("{name} requires at least 3 arguments"));
            return Val::rvalue(SemType::Scalar(ScalarKind::U32), self.module.const_u32(0));
        }
        let img = self.emit_expr(&args[0]);
        let Some(img_ptr) = img.ptr_id else {
            self.err(sp, "imageAtomic target must be a storage image variable".into());
            return Val::rvalue(SemType::Scalar(ScalarKind::U32), self.module.const_u32(0));
        };
        let sk = match &img.ty {
            SemType::Image { sampled, .. } => *sampled,
            _ => ScalarKind::U32,
        };
        if sk.byte_size() == 8 {
            self.module.add_cap(spirv::CAP_INT64_ATOMICS);
            self.module.add_cap(spirv::CAP_INT64_IMAGE_EXT);
            self.module.add_ext("SPV_EXT_shader_image_int64");
        }
        let coord = self.emit_rvalue(&args[1]);
        let zero = self.module.const_i32(0);
        let elem_spv = self.lower_type(&SemType::Scalar(sk), None);
        let texel_ptr_ty = self.module.ty_ptr(spirv::SC_IMAGE, elem_spv);
        let texel_ptr = self.emit_inst(
            spirv::OP_IMAGE_TEXEL_POINTER,
            texel_ptr_ty,
            vec![img_ptr, coord.id, zero],
        );
        let scope = self.module.const_u32(spirv::SCOPE_DEVICE);
        let sem = self.module.const_u32(spirv::SEM_NONE);
        if name == "imageAtomicCompSwap" && args.len() >= 4 {
            let cmp = self.emit_rvalue(&args[2]);
            let data = self.emit_rvalue(&args[3]);
            let cid = self.coerce_to(cmp, &SemType::Scalar(sk));
            let did = self.coerce_to(data, &SemType::Scalar(sk));
            let id = self.emit_inst(
                spirv::OP_ATOMIC_COMPARE_EXCHANGE,
                elem_spv,
                vec![texel_ptr, scope, sem, sem, did, cid],
            );
            return Val::rvalue(SemType::Scalar(sk), id);
        }
        let val = self.emit_rvalue(&args[2]);
        let vid = self.coerce_to(val, &SemType::Scalar(sk));
        let signed = matches!(sk, ScalarKind::I32 | ScalarKind::I64);
        let op = match name {
            "imageAtomicAdd" => spirv::OP_ATOMIC_I_ADD,
            "imageAtomicMin" => if signed { spirv::OP_ATOMIC_S_MIN } else { spirv::OP_ATOMIC_U_MIN },
            "imageAtomicMax" => if signed { spirv::OP_ATOMIC_S_MAX } else { spirv::OP_ATOMIC_U_MAX },
            "imageAtomicAnd" => spirv::OP_ATOMIC_AND,
            "imageAtomicOr" => spirv::OP_ATOMIC_OR,
            "imageAtomicXor" => spirv::OP_ATOMIC_XOR,
            _ => spirv::OP_ATOMIC_EXCHANGE,
        };
        let id = self.emit_inst(op, elem_spv, vec![texel_ptr, scope, sem, vid]);
        Val::rvalue(SemType::Scalar(sk), id)
    }

    fn extract_image_id(&mut self, v: &Val) -> u32 {
        match &v.ty {
            SemType::SampledImage { dim, .. } if *dim == spirv::DIM_BUFFER => v.id,
            SemType::SampledImage { sampled, dim, depth, arrayed, ms } => {
                let sty = self.lower_type(&SemType::Scalar(*sampled), false_opt());
                let img_ty = self.module.intern_type(crate::ir::TypeDef::Image {
                    sampled_ty: sty,
                    dim: *dim,
                    depth: *depth,
                    arrayed: *arrayed,
                    ms: *ms,
                    sampled: 1,
                    format: spirv::FMT_UNKNOWN,
                });
                self.emit_inst(spirv::OP_IMAGE, img_ty, vec![v.id])
            }
            _ => v.id,
        }
    }

    fn emit_const_tex_offset(&mut self, expr: &Expr, dim: u32) -> u32 {
        let count = match dim {
            spirv::DIM_1D => 1,
            spirv::DIM_3D => 3,
            _ => 2,
        };
        let off_ty = int_coord_type(count);
        if let Some(cid) = self.try_emit_const_expr(&off_ty, expr) {
            return cid;
        }
        let off = self.emit_rvalue(expr);
        self.coerce_to(off, &off_ty)
    }

    fn extract_shadow_dref(&mut self, coord: &Val) -> u32 {
        let cnt = coord.ty.component_count();
        if cnt <= 1 {
            return coord.id;
        }
        let fty = self.module.ty_float(32);
        self.emit_inst(spirv::OP_COMPOSITE_EXTRACT, fty, vec![coord.id, cnt - 1])
    }
}

fn false_opt() -> Option<crate::reflect::MemLayout> {
    None
}

fn int_coord_type(n: u32) -> SemType {
    if n <= 1 {
        SemType::Scalar(ScalarKind::I32)
    } else {
        SemType::Vec { scalar: ScalarKind::I32, count: n }
    }
}

fn size_return_type(dim: u32, arrayed: u32) -> SemType {
    let base = match dim {
        spirv::DIM_1D | spirv::DIM_BUFFER => 1,
        spirv::DIM_3D => 3,
        _ => 2,
    };
    let n = base + arrayed;
    if n == 1 {
        SemType::Scalar(ScalarKind::I32)
    } else {
        SemType::Vec { scalar: ScalarKind::I32, count: n }
    }
}
