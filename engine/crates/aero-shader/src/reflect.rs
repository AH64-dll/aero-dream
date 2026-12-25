//! Public reflection data describing entry points, descriptors, and memory layouts.
use crate::Stage;

/// Scalar element kinds that appear in reflected structs, specialization constants, and I/O.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScalarKind {
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F16,
    F32,
    F64,
}

impl ScalarKind {
    /// Byte size of one scalar value in storage memory.
    pub fn byte_size(self) -> u32 {
        match self {
            ScalarKind::I8 | ScalarKind::U8 => 1,
            ScalarKind::I16 | ScalarKind::U16 | ScalarKind::F16 => 2,
            ScalarKind::Bool | ScalarKind::I32 | ScalarKind::U32 | ScalarKind::F32 => 4,
            ScalarKind::I64 | ScalarKind::U64 | ScalarKind::F64 => 8,
        }
    }
}

/// Memory packing rule applied to a uniform, storage, push-constant, or buffer-reference block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemLayout {
    Std140,
    Std430,
    Scalar,
}

/// Descriptor category matching Vulkan descriptor types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BindingKind {
    UniformBuffer,
    StorageBuffer,
    SampledImage,
    CombinedImageSampler,
    Sampler,
    StorageImage,
    AccelerationStructure,
    InputAttachment,
    UniformTexelBuffer,
    StorageTexelBuffer,
}

/// Image dimensionality and format metadata for sampled and storage images.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    pub dim: ImageDim,
    pub arrayed: bool,
    pub multisampled: bool,
    pub depth: bool,
    pub sampled_type: ScalarKind,
    pub format: Option<String>,
}

/// Reflected image dimensionality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageDim {
    Dim1D,
    Dim2D,
    Dim3D,
    Cube,
    Buffer,
    SubpassData,
}

/// Reflected mesh shader output primitive type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MeshTopology {
    Points,
    Lines,
    Triangles,
}

/// Reflected mesh shader output limits and topology.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshOutput {
    pub max_vertices: u32,
    pub max_primitives: u32,
    pub topology: MeshTopology,
}

/// Reflected field type inside a struct or interface variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldType {
    Scalar(ScalarKind),
    Vector { scalar: ScalarKind, count: u32 },
    Matrix { scalar: ScalarKind, cols: u32, rows: u32 },
    Array { elem: Box<FieldType>, len: Option<u32> },
    Struct(Box<StructLayout>),
    BufferRef(String),
}

/// Byte offset and stride metadata for one field in a block or struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldLayout {
    pub name: String,
    pub offset: u32,
    pub size: u32,
    pub align: u32,
    pub array_stride: Option<u32>,
    pub matrix_stride: Option<u32>,
    pub row_major: bool,
    pub ty: FieldType,
}

/// Complete layout description for a struct or buffer block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructLayout {
    pub name: String,
    pub mem_layout: MemLayout,
    pub size: u32,
    pub align: u32,
    pub fields: Vec<FieldLayout>,
}

/// Reflected descriptor binding; `count == None` means an unsized runtime array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub name: String,
    pub set: u32,
    pub binding: u32,
    pub kind: BindingKind,
    pub count: Option<u32>,
    pub readonly: bool,
    pub writeonly: bool,
    pub coherent: bool,
    pub layout: Option<StructLayout>,
    pub image: Option<ImageInfo>,
}

/// Reflected push-constant block layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushConstant {
    pub name: String,
    pub offset: u32,
    pub size: u32,
    pub layout: StructLayout,
}

/// Reflected specialization constant (`layout(constant_id = N)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecConstant {
    pub name: String,
    pub id: u32,
    pub ty: ScalarKind,
    pub default_bits: u64,
}

/// Reflected `buffer_reference` block layout and guaranteed alignment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferRefLayout {
    pub name: String,
    pub align: u32,
    pub layout: StructLayout,
}

/// Reflected stage input or output variable with location metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageVar {
    pub name: String,
    pub location: u32,
    pub component: u32,
    pub ty: FieldType,
    pub flat: bool,
}

/// Full reflection output emitted alongside SPIR-V words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reflection {
    pub stage: Stage,
    pub entry: String,
    pub local_size: [u32; 3],
    pub local_size_spec_ids: [Option<u32>; 3],
    pub mesh_output: Option<MeshOutput>,
    pub bindings: Vec<Binding>,
    pub push_constants: Option<PushConstant>,
    pub spec_constants: Vec<SpecConstant>,
    pub buffer_refs: Vec<BufferRefLayout>,
    pub inputs: Vec<StageVar>,
    pub outputs: Vec<StageVar>,
    pub structs: Vec<StructLayout>,
    pub capabilities: Vec<u32>,
    pub extensions: Vec<String>,
}

impl Reflection {
    pub fn empty(stage: Stage, entry: &str) -> Self {
        Self {
            stage,
            entry: entry.to_string(),
            local_size: [0, 0, 0],
            local_size_spec_ids: [None, None, None],
            mesh_output: None,
            bindings: Vec::new(),
            push_constants: None,
            spec_constants: Vec::new(),
            buffer_refs: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            structs: Vec::new(),
            capabilities: Vec::new(),
            extensions: Vec::new(),
        }
    }
}
