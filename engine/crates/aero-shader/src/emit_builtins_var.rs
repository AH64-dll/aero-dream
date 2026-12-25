//! Lazy creation of Vulkan GLSL built-in stage variables and ray-query constants.
use crate::emit::{Emitter, VarSym};
use crate::reflect::ScalarKind;
use crate::spirv;
use crate::types::SemType;

impl<'a> Emitter<'a> {
    pub fn lookup_builtin_const(&mut self, name: &str) -> Option<crate::emit::Val> {
        let u32_ty = ScalarKind::U32;
        let val = match name {
            "gl_RayFlagsNoneEXT" => 0u32,
            "gl_RayFlagsOpaqueEXT" => 1,
            "gl_RayFlagsNoOpaqueEXT" => 2,
            "gl_RayFlagsTerminateOnFirstHitEXT" => 4,
            "gl_RayFlagsSkipClosestHitShaderEXT" => 8,
            "gl_RayFlagsCullBackFacingTrianglesEXT" => 16,
            "gl_RayFlagsCullFrontFacingTrianglesEXT" => 32,
            "gl_RayFlagsCullOpaqueEXT" => 64,
            "gl_RayFlagsCullNoOpaqueEXT" => 128,
            "gl_RayFlagsSkipTrianglesEXT" => 256,
            "gl_RayFlagsSkipAABBEXT" => 512,
            "gl_RayQueryCandidateIntersectionTriangleEXT" => 0,
            "gl_RayQueryCandidateIntersectionAABBEXT" => 1,
            "gl_RayQueryCommittedIntersectionNoneEXT" => 0,
            "gl_RayQueryCommittedIntersectionTriangleEXT" => 1,
            "gl_RayQueryCommittedIntersectionGeneratedEXT" => 2,
            _ => return None,
        };
        let cid = self.module.const_u32(val);
        Some(crate::emit::Val::rvalue(SemType::Scalar(u32_ty), cid))
    }

    pub fn get_or_create_builtin(&mut self, name: &str) -> Option<VarSym> {
        if let Some(v) = self.builtin_vars.get(name) {
            return Some(v.clone());
        }
        use ScalarKind::*;
        let (sem, sc, bi, cap) = match name {
            "gl_GlobalInvocationID" => {
                (SemType::Vec { scalar: U32, count: 3 }, spirv::SC_INPUT, spirv::BI_GLOBAL_INVOCATION_ID, None)
            }
            "gl_LocalInvocationID" => {
                (SemType::Vec { scalar: U32, count: 3 }, spirv::SC_INPUT, spirv::BI_LOCAL_INVOCATION_ID, None)
            }
            "gl_WorkGroupID" => {
                (SemType::Vec { scalar: U32, count: 3 }, spirv::SC_INPUT, spirv::BI_WORKGROUP_ID, None)
            }
            "gl_NumWorkGroups" => {
                (SemType::Vec { scalar: U32, count: 3 }, spirv::SC_INPUT, spirv::BI_NUM_WORKGROUPS, None)
            }
            "gl_LocalInvocationIndex" => {
                (SemType::Scalar(U32), spirv::SC_INPUT, spirv::BI_LOCAL_INVOCATION_INDEX, None)
            }
            "gl_WorkGroupSize" => {
                let u32_ty = self.module.ty_int(32, false);
                let vty = self.module.ty_vec(u32_ty, 3);
                let mut ids = [0u32; 3];
                let any_spec = self.local_size_ids.iter().any(|x| x.is_some());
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
                let cid = if any_spec {
                    self.module.intern_const(crate::ir::ConstDef::SpecComposite {
                        ty: vty,
                        elems: ids.to_vec(),
                    })
                } else {
                    self.module.const_composite(vty, ids.to_vec())
                };
                let sym = VarSym {
                    ty: SemType::Vec { scalar: U32, count: 3 },
                    ptr_id: 0,
                    ptr_ty: 0,
                    storage: spirv::SC_INPUT,
                    const_id: Some(cid),
                    align: 0,
                    non_uniform: false,
                };
                self.builtin_vars.insert(name.to_string(), sym.clone());
                return Some(sym);
            }
            "gl_Position" => {
                (SemType::Vec { scalar: F32, count: 4 }, spirv::SC_OUTPUT, spirv::BI_POSITION, None)
            }
            "gl_PointSize" => {
                (SemType::Scalar(F32), spirv::SC_OUTPUT, spirv::BI_POINT_SIZE, None)
            }
            "gl_VertexIndex" => {
                (SemType::Scalar(I32), spirv::SC_INPUT, spirv::BI_VERTEX_INDEX, None)
            }
            "gl_InstanceIndex" => {
                (SemType::Scalar(I32), spirv::SC_INPUT, spirv::BI_INSTANCE_INDEX, None)
            }
            "gl_BaseVertex" => {
                (SemType::Scalar(I32), spirv::SC_INPUT, spirv::BI_BASE_VERTEX, None)
            }
            "gl_BaseInstance" => {
                (SemType::Scalar(I32), spirv::SC_INPUT, spirv::BI_BASE_INSTANCE, None)
            }
            "gl_DrawID" => {
                (SemType::Scalar(I32), spirv::SC_INPUT, spirv::BI_DRAW_INDEX, None)
            }
            "gl_FragCoord" => {
                (SemType::Vec { scalar: F32, count: 4 }, spirv::SC_INPUT, spirv::BI_FRAG_COORD, None)
            }
            "gl_FrontFacing" => {
                (SemType::Scalar(Bool), spirv::SC_INPUT, spirv::BI_FRONT_FACING, None)
            }
            "gl_HelperInvocation" => {
                (SemType::Scalar(Bool), spirv::SC_INPUT, 23, None)
            }
            "gl_PointCoord" => {
                (SemType::Vec { scalar: F32, count: 2 }, spirv::SC_INPUT, spirv::BI_POINT_COORD, None)
            }
            "gl_FragDepth" => {
                (SemType::Scalar(F32), spirv::SC_OUTPUT, spirv::BI_FRAG_DEPTH, None)
            }
            "gl_SampleID" => {
                (SemType::Scalar(I32), spirv::SC_INPUT, spirv::BI_SAMPLE_ID, None)
            }
            "gl_SamplePosition" => {
                (SemType::Vec { scalar: F32, count: 2 }, spirv::SC_INPUT, spirv::BI_SAMPLE_POS, None)
            }
            "gl_PrimitiveID" => {
                let sc = if self.stage == crate::Stage::Fragment { spirv::SC_INPUT } else { spirv::SC_OUTPUT };
                (SemType::Scalar(I32), sc, spirv::BI_PRIMITIVE_ID, None)
            }
            "gl_Layer" => {
                let sc = if self.stage == crate::Stage::Fragment { spirv::SC_INPUT } else { spirv::SC_OUTPUT };
                let cap = if self.stage == crate::Stage::Mesh { None } else { Some(spirv::CAP_SHADER_LAYER) };
                (SemType::Scalar(I32), sc, spirv::BI_LAYER, cap)
            }
            "gl_ViewportIndex" => {
                let sc = if self.stage == crate::Stage::Fragment { spirv::SC_INPUT } else { spirv::SC_OUTPUT };
                let cap = if self.stage == crate::Stage::Mesh { None } else { Some(spirv::CAP_SHADER_VIEWPORT_INDEX) };
                (SemType::Scalar(I32), sc, spirv::BI_VIEWPORT_INDEX, cap)
            }
            "gl_SubgroupSize" => {
                (SemType::Scalar(U32), spirv::SC_INPUT, spirv::BI_SUBGROUP_SIZE, Some(spirv::CAP_GROUP_NON_UNIFORM))
            }
            "gl_SubgroupInvocationID" => {
                (SemType::Scalar(U32), spirv::SC_INPUT, spirv::BI_SUBGROUP_LOCAL_INVOCATION_ID, Some(spirv::CAP_GROUP_NON_UNIFORM))
            }
            "gl_NumSubgroups" => {
                (SemType::Scalar(U32), spirv::SC_INPUT, spirv::BI_NUM_SUBGROUPS, Some(spirv::CAP_GROUP_NON_UNIFORM))
            }
            "gl_SubgroupID" => {
                (SemType::Scalar(U32), spirv::SC_INPUT, spirv::BI_SUBGROUP_ID, Some(spirv::CAP_GROUP_NON_UNIFORM))
            }
            "gl_SubgroupEqMask" => {
                (SemType::Vec { scalar: U32, count: 4 }, spirv::SC_INPUT, spirv::BI_SUBGROUP_EQ_MASK, Some(spirv::CAP_GROUP_NON_UNIFORM_BALLOT))
            }
            "gl_SubgroupGeMask" => {
                (SemType::Vec { scalar: U32, count: 4 }, spirv::SC_INPUT, spirv::BI_SUBGROUP_GE_MASK, Some(spirv::CAP_GROUP_NON_UNIFORM_BALLOT))
            }
            "gl_SubgroupGtMask" => {
                (SemType::Vec { scalar: U32, count: 4 }, spirv::SC_INPUT, spirv::BI_SUBGROUP_GT_MASK, Some(spirv::CAP_GROUP_NON_UNIFORM_BALLOT))
            }
            "gl_SubgroupLeMask" => {
                (SemType::Vec { scalar: U32, count: 4 }, spirv::SC_INPUT, spirv::BI_SUBGROUP_LE_MASK, Some(spirv::CAP_GROUP_NON_UNIFORM_BALLOT))
            }
            "gl_SubgroupLtMask" => {
                (SemType::Vec { scalar: U32, count: 4 }, spirv::SC_INPUT, spirv::BI_SUBGROUP_LT_MASK, Some(spirv::CAP_GROUP_NON_UNIFORM_BALLOT))
            }
            "gl_PrimitiveTriangleIndicesEXT" => {
                let len = self.mesh_max_prims.unwrap_or(64);
                let arr = SemType::Array {
                    elem: Box::new(SemType::Vec { scalar: U32, count: 3 }),
                    len: Some(len),
                };
                (arr, spirv::SC_OUTPUT, spirv::BI_PRIMITIVE_TRIANGLE_INDICES_EXT, Some(spirv::CAP_MESH_SHADING_EXT))
            }
            "gl_PrimitiveLineIndicesEXT" => {
                let len = self.mesh_max_prims.unwrap_or(64);
                let arr = SemType::Array {
                    elem: Box::new(SemType::Vec { scalar: U32, count: 2 }),
                    len: Some(len),
                };
                (arr, spirv::SC_OUTPUT, spirv::BI_PRIMITIVE_LINE_INDICES_EXT, Some(spirv::CAP_MESH_SHADING_EXT))
            }
            "gl_PrimitivePointIndicesEXT" => {
                let len = self.mesh_max_prims.unwrap_or(64);
                let arr = SemType::Array { elem: Box::new(SemType::Scalar(U32)), len: Some(len) };
                (arr, spirv::SC_OUTPUT, spirv::BI_PRIMITIVE_POINT_INDICES_EXT, Some(spirv::CAP_MESH_SHADING_EXT))
            }
            "gl_MeshVerticesEXT" => {
                return Some(self.create_mesh_vertices_builtin());
            }
            "gl_MeshPrimitivesEXT" => {
                return Some(self.create_mesh_primitives_builtin());
            }
            _ => return None,
        };
        if let Some(c) = cap {
            self.module.add_cap(c);
        }
        let spv_ty = self.lower_type(&sem, None);
        let ptr_ty = self.module.ty_ptr(sc, spv_ty);
        let var_id = self.module.add_global(ptr_ty, sc, None);
        self.module.decorate(var_id, spirv::DEC_BUILTIN, vec![bi]);
        if self.opts.debug_info {
            self.module.add_name(var_id, name);
        }
        self.interface_vars.push(var_id);
        let sym = VarSym {
            ty: sem,
            ptr_id: var_id,
            ptr_ty,
            storage: sc,
            const_id: None,
            align: 0,
            non_uniform: false,
        };
        self.builtin_vars.insert(name.to_string(), sym.clone());
        Some(sym)
    }

    fn create_mesh_vertices_builtin(&mut self) -> VarSym {
        self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
        self.module.add_ext("SPV_EXT_mesh_shader");
        let len = self.mesh_max_verts.unwrap_or(64);
        let fields = vec![
            crate::types::StructFieldInfo {
                name: "gl_Position".into(),
                ty: SemType::Vec { scalar: ScalarKind::F32, count: 4 },
                row_major: false,
                explicit_offset: None,
            },
            crate::types::StructFieldInfo {
                name: "gl_PointSize".into(),
                ty: SemType::Scalar(ScalarKind::F32),
                row_major: false,
                explicit_offset: None,
            },
        ];
        let s_idx = self.structs.len();
        self.structs.push(crate::types::StructInfo { name: "gl_MeshPerVertexEXT".into(), fields });
        let st_id = self.lower_struct(s_idx, false, crate::reflect::MemLayout::Std430);
        self.module.decorate(st_id, spirv::DEC_BLOCK, Vec::new());
        self.module.member_decorate(st_id, 0, spirv::DEC_BUILTIN, vec![spirv::BI_POSITION]);
        self.module.member_decorate(st_id, 1, spirv::DEC_BUILTIN, vec![spirv::BI_POINT_SIZE]);
        let arr_ty = SemType::Array { elem: Box::new(SemType::Struct(s_idx)), len: Some(len) };
        let spv_arr = self.lower_type(&arr_ty, None);
        let ptr_ty = self.module.ty_ptr(spirv::SC_OUTPUT, spv_arr);
        let var_id = self.module.add_global(ptr_ty, spirv::SC_OUTPUT, None);
        self.interface_vars.push(var_id);
        self.mesh_verts_var = Some(var_id);
        let sym = VarSym {
            ty: arr_ty,
            ptr_id: var_id,
            ptr_ty,
            storage: spirv::SC_OUTPUT,
            const_id: None,
            align: 0,
            non_uniform: false,
        };
        self.builtin_vars.insert("gl_MeshVerticesEXT".into(), sym.clone());
        sym
    }

    fn create_mesh_primitives_builtin(&mut self) -> VarSym {
        self.module.add_cap(spirv::CAP_MESH_SHADING_EXT);
        self.module.add_ext("SPV_EXT_mesh_shader");
        let len = self.mesh_max_prims.unwrap_or(64);
        let fields = vec![
            crate::types::StructFieldInfo {
                name: "gl_PrimitiveID".into(),
                ty: SemType::Scalar(ScalarKind::I32),
                row_major: false,
                explicit_offset: None,
            },
            crate::types::StructFieldInfo {
                name: "gl_CullPrimitiveEXT".into(),
                ty: SemType::Scalar(ScalarKind::Bool),
                row_major: false,
                explicit_offset: None,
            },
            crate::types::StructFieldInfo {
                name: "gl_Layer".into(),
                ty: SemType::Scalar(ScalarKind::I32),
                row_major: false,
                explicit_offset: None,
            },
            crate::types::StructFieldInfo {
                name: "gl_ViewportIndex".into(),
                ty: SemType::Scalar(ScalarKind::I32),
                row_major: false,
                explicit_offset: None,
            },
        ];
        let s_idx = self.structs.len();
        self.structs.push(crate::types::StructInfo { name: "gl_MeshPerPrimitiveEXT".into(), fields });
        let st_id = self.lower_struct(s_idx, false, crate::reflect::MemLayout::Std430);
        self.module.decorate(st_id, spirv::DEC_BLOCK, Vec::new());
        self.module.member_decorate(st_id, 0, spirv::DEC_BUILTIN, vec![spirv::BI_PRIMITIVE_ID]);
        self.module.member_decorate(st_id, 0, spirv::DEC_PER_PRIMITIVE_EXT, Vec::new());
        self.module.member_decorate(st_id, 1, spirv::DEC_BUILTIN, vec![spirv::BI_CULL_PRIMITIVE_EXT]);
        self.module.member_decorate(st_id, 1, spirv::DEC_PER_PRIMITIVE_EXT, Vec::new());
        self.module.member_decorate(st_id, 2, spirv::DEC_BUILTIN, vec![spirv::BI_LAYER]);
        self.module.member_decorate(st_id, 2, spirv::DEC_PER_PRIMITIVE_EXT, Vec::new());
        self.module.member_decorate(st_id, 3, spirv::DEC_BUILTIN, vec![spirv::BI_VIEWPORT_INDEX]);
        self.module.member_decorate(st_id, 3, spirv::DEC_PER_PRIMITIVE_EXT, Vec::new());
        let arr_ty = SemType::Array { elem: Box::new(SemType::Struct(s_idx)), len: Some(len) };
        let spv_arr = self.lower_type(&arr_ty, None);
        let ptr_ty = self.module.ty_ptr(spirv::SC_OUTPUT, spv_arr);
        let var_id = self.module.add_global(ptr_ty, spirv::SC_OUTPUT, None);
        self.interface_vars.push(var_id);
        self.mesh_prims_var = Some(var_id);
        let sym = VarSym {
            ty: arr_ty,
            ptr_id: var_id,
            ptr_ty,
            storage: spirv::SC_OUTPUT,
            const_id: None,
            align: 0,
            non_uniform: false,
        };
        self.builtin_vars.insert("gl_MeshPrimitivesEXT".into(), sym.clone());
        sym
    }
}
