//! In-memory typed SPIR-V 1.6 SSA IR with deduplicated types, constants, and capability tracking.
use crate::spirv;
use std::collections::BTreeMap;

/// Structural key describing a unique SPIR-V type definition.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TypeDef {
    Void,
    Bool,
    Int { width: u32, signed: bool },
    Float { width: u32 },
    Vector { elem: u32, count: u32 },
    Matrix { col_ty: u32, cols: u32 },
    Image {
        sampled_ty: u32,
        dim: u32,
        depth: u32,
        arrayed: u32,
        ms: u32,
        sampled: u32,
        format: u32,
    },
    Sampler,
    SampledImage { image_ty: u32 },
    Array { elem: u32, len_id: u32, stride: Option<u32> },
    RuntimeArray { elem: u32, stride: Option<u32> },
    Struct { id_tag: u32, members: Vec<u32> },
    Pointer { storage: u32, pointee: u32 },
    Function { ret: u32, params: Vec<u32> },
    AccelStruct,
    RayQuery,
}

/// Structural key describing a unique SPIR-V constant or specialization constant.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConstDef {
    Bool { ty: u32, val: bool },
    Scalar { ty: u32, lo: u32, hi: u32, wide: bool },
    Composite { ty: u32, elems: Vec<u32> },
    Null { ty: u32 },
    SpecBool { ty: u32, val: bool, spec_id: u32 },
    SpecScalar { ty: u32, lo: u32, hi: u32, wide: bool, spec_id: u32 },
    SpecComposite { ty: u32, elems: Vec<u32> },
    SpecOp { ty: u32, op: u32, args: Vec<u32> },
}

/// Global variable living at module scope.
#[derive(Clone, Debug)]
pub struct GlobalVar {
    pub id: u32,
    pub ptr_ty: u32,
    pub storage: u32,
    pub init: Option<u32>,
}

/// One instruction inside a basic block.
#[derive(Clone, Debug)]
pub struct Inst {
    pub op: u16,
    pub ty: u32,
    pub id: u32,
    pub ops: Vec<u32>,
}

/// Basic block starting with `OpLabel` (implicit in `id`) and ending in a terminator.
#[derive(Clone, Debug)]
pub struct Block {
    pub id: u32,
    pub insts: Vec<Inst>,
}

/// Function definition with parameter `(id, type_id)` pairs and structured basic blocks.
#[derive(Clone, Debug)]
pub struct Func {
    pub id: u32,
    pub ret_ty: u32,
    pub func_ty: u32,
    pub params: Vec<(u32, u32)>,
    pub blocks: Vec<Block>,
}

/// Entry point declaration binding a function ID to an execution model and interface vars.
#[derive(Clone, Debug)]
pub struct EntryPoint {
    pub exec_model: u32,
    pub func_id: u32,
    pub name: String,
    pub interface: Vec<u32>,
}

/// Execution mode attached to an entry point.
#[derive(Clone, Debug)]
pub struct ExecMode {
    pub func_id: u32,
    pub mode: u32,
    pub args: Vec<u32>,
    pub is_id: bool,
}

/// Decoration attached to a type, variable, or SSA result ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoration {
    pub target: u32,
    pub dec: u32,
    pub args: Vec<u32>,
}

/// Decoration attached to one struct member index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberDec {
    pub struct_id: u32,
    pub member: u32,
    pub dec: u32,
    pub args: Vec<u32>,
}

/// Full SPIR-V module IR used by the emitter, optimizer, and binary encoder.
#[derive(Clone, Debug)]
pub struct Module {
    pub next_id: u32,
    pub capabilities: Vec<u32>,
    pub extensions: Vec<String>,
    pub glsl_ext_id: u32,
    pub addr_model: u32,
    pub mem_model: u32,
    pub entry_points: Vec<EntryPoint>,
    pub exec_modes: Vec<ExecMode>,
    pub strings: Vec<(u32, String)>,
    pub source_info: Option<(u32, u32, u32)>,
    pub names: Vec<(u32, String)>,
    pub member_names: Vec<(u32, u32, String)>,
    pub decorations: Vec<Decoration>,
    pub member_decorations: Vec<MemberDec>,
    pub forward_ptrs: Vec<(u32, u32)>,
    pub types: Vec<(u32, TypeDef)>,
    pub type_map: BTreeMap<TypeDef, u32>,
    pub type_by_id: BTreeMap<u32, TypeDef>,
    pub consts: Vec<(u32, ConstDef)>,
    pub const_map: BTreeMap<ConstDef, u32>,
    pub globals: Vec<GlobalVar>,
    pub functions: Vec<Func>,
}

impl Module {
    pub fn new() -> Self {
        let mut m = Self {
            next_id: 1,
            capabilities: Vec::new(),
            extensions: Vec::new(),
            glsl_ext_id: 0,
            addr_model: spirv::ADDR_LOGICAL,
            mem_model: spirv::MEM_GLSL450,
            entry_points: Vec::new(),
            exec_modes: Vec::new(),
            strings: Vec::new(),
            source_info: None,
            names: Vec::new(),
            member_names: Vec::new(),
            decorations: Vec::new(),
            member_decorations: Vec::new(),
            forward_ptrs: Vec::new(),
            types: Vec::new(),
            type_map: BTreeMap::new(),
            type_by_id: BTreeMap::new(),
            consts: Vec::new(),
            const_map: BTreeMap::new(),
            globals: Vec::new(),
            functions: Vec::new(),
        };
        m.add_cap(spirv::CAP_SHADER);
        m.glsl_ext_id = m.alloc_id();
        m
    }

    pub fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_cap(&mut self, cap: u32) {
        if !self.capabilities.contains(&cap) {
            self.capabilities.push(cap);
        }
    }

    pub fn add_ext(&mut self, ext: &str) {
        if !self.extensions.iter().any(|e| e == ext) {
            self.extensions.push(ext.to_string());
        }
    }

    pub fn add_name(&mut self, id: u32, name: &str) {
        if !name.is_empty() {
            self.names.push((id, name.to_string()));
        }
    }

    pub fn add_member_name(&mut self, struct_id: u32, member: u32, name: &str) {
        if !name.is_empty() {
            self.member_names.push((struct_id, member, name.to_string()));
        }
    }

    pub fn decorate(&mut self, target: u32, dec: u32, args: Vec<u32>) {
        let item = Decoration { target, dec, args };
        if !self.decorations.contains(&item) {
            self.decorations.push(item);
        }
    }

    pub fn member_decorate(&mut self, struct_id: u32, member: u32, dec: u32, args: Vec<u32>) {
        let item = MemberDec { struct_id, member, dec, args };
        if !self.member_decorations.contains(&item) {
            self.member_decorations.push(item);
        }
    }

    pub fn intern_type(&mut self, def: TypeDef) -> u32 {
        if let Some(&id) = self.type_map.get(&def) {
            return id;
        }
        let id = self.alloc_id();
        match &def {
            TypeDef::Array { stride: Some(s), .. } => {
                self.decorate(id, spirv::DEC_ARRAY_STRIDE, vec![*s]);
            }
            TypeDef::RuntimeArray { stride: Some(s), .. } => {
                self.decorate(id, spirv::DEC_ARRAY_STRIDE, vec![*s]);
            }
            TypeDef::Int { width: 8, .. } => self.add_cap(spirv::CAP_INT8),
            TypeDef::Int { width: 16, .. } => self.add_cap(spirv::CAP_INT16),
            TypeDef::Int { width: 64, .. } => self.add_cap(spirv::CAP_INT64),
            TypeDef::Float { width: 16 } => self.add_cap(spirv::CAP_FLOAT16),
            TypeDef::Float { width: 64 } => self.add_cap(spirv::CAP_FLOAT64),
            TypeDef::Image { dim, arrayed, sampled, format, .. } => {
                if *dim == spirv::DIM_1D {
                    let cap = if *sampled == 1 { spirv::CAP_SAMPLED_1D } else { spirv::CAP_IMAGE_1D };
                    self.add_cap(cap);
                } else if *dim == spirv::DIM_BUFFER {
                    let cap = if *sampled == 1 {
                        spirv::CAP_SAMPLED_BUFFER
                    } else {
                        spirv::CAP_IMAGE_BUFFER
                    };
                    self.add_cap(cap);
                } else if *dim == spirv::DIM_CUBE && *arrayed == 1 {
                    let cap = if *sampled == 1 {
                        spirv::CAP_SAMPLED_CUBE_ARRAY
                    } else {
                        spirv::CAP_IMAGE_CUBE_ARRAY
                    };
                    self.add_cap(cap);
                } else if *dim == spirv::DIM_SUBPASS_DATA {
                    self.add_cap(spirv::CAP_INPUT_ATTACHMENT);
                }
                if *format == spirv::FMT_R64UI || *format == spirv::FMT_R64I {
                    self.add_cap(spirv::CAP_INT64_ATOMICS);
                }
            }
            TypeDef::AccelStruct | TypeDef::RayQuery => {
                self.add_cap(spirv::CAP_RAY_QUERY_KHR);
                self.add_ext("SPV_KHR_ray_query");
            }
            _ => {}
        }
        self.type_map.insert(def.clone(), id);
        self.type_by_id.insert(id, def.clone());
        self.types.push((id, def));
        id
    }

    /// Pre-register a struct ID before its fields (needed for recursive `buffer_reference`).
    pub fn add_struct_type(&mut self, id: u32, members: Vec<u32>) {
        let def = TypeDef::Struct { id_tag: id, members };
        self.type_map.insert(def.clone(), id);
        self.type_by_id.insert(id, def.clone());
        self.types.push((id, def));
    }

    pub fn ty_void(&mut self) -> u32 {
        self.intern_type(TypeDef::Void)
    }
    pub fn ty_bool(&mut self) -> u32 {
        self.intern_type(TypeDef::Bool)
    }
    pub fn ty_int(&mut self, width: u32, signed: bool) -> u32 {
        self.intern_type(TypeDef::Int { width, signed })
    }
    pub fn ty_float(&mut self, width: u32) -> u32 {
        self.intern_type(TypeDef::Float { width })
    }
    pub fn ty_vec(&mut self, elem: u32, count: u32) -> u32 {
        self.intern_type(TypeDef::Vector { elem, count })
    }
    pub fn ty_mat(&mut self, col_ty: u32, cols: u32) -> u32 {
        self.intern_type(TypeDef::Matrix { col_ty, cols })
    }
    pub fn ty_ptr(&mut self, storage: u32, pointee: u32) -> u32 {
        if storage == spirv::SC_PHYSICAL_STORAGE_BUFFER {
            self.addr_model = spirv::ADDR_PHYSICAL_STORAGE_BUFFER_64;
            self.add_cap(spirv::CAP_PHYSICAL_STORAGE_BUFFER_ADDR);
            self.add_ext("SPV_KHR_physical_storage_buffer");
        }
        self.intern_type(TypeDef::Pointer { storage, pointee })
    }
    pub fn ty_fn(&mut self, ret: u32, params: Vec<u32>) -> u32 {
        self.intern_type(TypeDef::Function { ret, params })
    }

    pub fn intern_const(&mut self, def: ConstDef) -> u32 {
        if let Some(&id) = self.const_map.get(&def) {
            return id;
        }
        let id = self.alloc_id();
        self.const_map.insert(def.clone(), id);
        self.consts.push((id, def));
        id
    }

    pub fn const_bool(&mut self, val: bool) -> u32 {
        let ty = self.ty_bool();
        self.intern_const(ConstDef::Bool { ty, val })
    }
    pub fn const_u32(&mut self, val: u32) -> u32 {
        let ty = self.ty_int(32, false);
        self.intern_const(ConstDef::Scalar { ty, lo: val, hi: 0, wide: false })
    }
    pub fn const_i32(&mut self, val: i32) -> u32 {
        let ty = self.ty_int(32, true);
        self.intern_const(ConstDef::Scalar { ty, lo: val as u32, hi: 0, wide: false })
    }
    pub fn const_f32(&mut self, val: f32) -> u32 {
        let ty = self.ty_float(32);
        self.intern_const(ConstDef::Scalar { ty, lo: val.to_bits(), hi: 0, wide: false })
    }
    pub fn const_scalar_bits(&mut self, ty: u32, bits: u64, wide: bool) -> u32 {
        let lo = bits as u32;
        let hi = (bits >> 32) as u32;
        self.intern_const(ConstDef::Scalar { ty, lo, hi, wide })
    }
    pub fn const_composite(&mut self, ty: u32, elems: Vec<u32>) -> u32 {
        self.intern_const(ConstDef::Composite { ty, elems })
    }
    pub fn const_null(&mut self, ty: u32) -> u32 {
        self.intern_const(ConstDef::Null { ty })
    }

    pub fn add_global(&mut self, ptr_ty: u32, storage: u32, init: Option<u32>) -> u32 {
        let id = self.alloc_id();
        self.globals.push(GlobalVar { id, ptr_ty, storage, init });
        id
    }

    pub fn add_string(&mut self, s: &str) -> u32 {
        let id = self.alloc_id();
        self.strings.push((id, s.to_string()));
        id
    }

    pub fn const_value_u32(&self, id: u32) -> Option<u32> {
        for (cid, def) in &self.consts {
            if *cid == id {
                if let ConstDef::Scalar { lo, wide: false, .. } = def {
                    return Some(*lo);
                }
            }
        }
        None
    }

    pub fn const_value_bool(&self, id: u32) -> Option<bool> {
        for (cid, def) in &self.consts {
            if *cid == id {
                if let ConstDef::Bool { val, .. } = def {
                    return Some(*val);
                }
            }
        }
        None
    }

    pub fn type_of_ptr_pointee(&self, ptr_ty: u32) -> Option<u32> {
        match self.type_by_id.get(&ptr_ty) {
            Some(TypeDef::Pointer { pointee, .. }) => Some(*pointee),
            _ => None,
        }
    }

    pub fn member_offset(&self, struct_id: u32, member: u32) -> Option<u32> {
        let is_it = |d: &&MemberDec| d.struct_id == struct_id && d.member == member && d.dec == spirv::DEC_OFFSET;
        self.member_decorations.iter().find(is_it).and_then(|d| d.args.first().copied())
    }

    pub fn ptr_storage(&self, ptr_ty: u32) -> Option<u32> {
        match self.type_by_id.get(&ptr_ty) {
            Some(TypeDef::Pointer { storage, .. }) => Some(*storage),
            _ => None,
        }
    }
}

/// Returns `true` when an instruction opcode ends a basic block.
pub fn is_terminator(op: u16) -> bool {
    matches!(
        op,
        spirv::OP_BRANCH
            | spirv::OP_BRANCH_CONDITIONAL
            | spirv::OP_SWITCH
            | spirv::OP_KILL
            | spirv::OP_RETURN
            | spirv::OP_RETURN_VALUE
            | spirv::OP_UNREACHABLE
            | spirv::OP_EMIT_MESH_TASKS_EXT
    )
}
