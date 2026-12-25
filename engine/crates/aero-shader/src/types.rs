//! Semantic type system, GLSL name parsing, and `std140`/`std430`/`scalar` layout calculation.
use crate::reflect::{FieldLayout, FieldType, ImageDim, ImageInfo, MemLayout, ScalarKind, StructLayout};
use crate::spirv;

/// Semantic type of a GLSL expression, variable, field, or parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemType {
    Void,
    Scalar(ScalarKind),
    Vec { scalar: ScalarKind, count: u32 },
    Mat { scalar: ScalarKind, cols: u32, rows: u32 },
    Array { elem: Box<SemType>, len: Option<u32> },
    Struct(usize),
    BufferRef(usize),
    Image {
        sampled: ScalarKind,
        dim: u32,
        depth: u32,
        arrayed: u32,
        ms: u32,
        sampled_flag: u32,
        format: u32,
    },
    Sampler { shadow: bool },
    SampledImage {
        sampled: ScalarKind,
        dim: u32,
        depth: u32,
        arrayed: u32,
        ms: u32,
    },
    AccelStruct,
    RayQuery,
}

impl SemType {
    pub fn scalar_kind(&self) -> Option<ScalarKind> {
        match self {
            SemType::Scalar(s) | SemType::Vec { scalar: s, .. } | SemType::Mat { scalar: s, .. } => {
                Some(*s)
            }
            _ => None,
        }
    }

    pub fn is_float(&self) -> bool {
        matches!(self.scalar_kind(), Some(ScalarKind::F16 | ScalarKind::F32 | ScalarKind::F64))
    }

    pub fn is_signed_int(&self) -> bool {
        matches!(
            self.scalar_kind(),
            Some(ScalarKind::I8 | ScalarKind::I16 | ScalarKind::I32 | ScalarKind::I64)
        )
    }

    pub fn is_unsigned_int(&self) -> bool {
        matches!(
            self.scalar_kind(),
            Some(ScalarKind::U8 | ScalarKind::U16 | ScalarKind::U32 | ScalarKind::U64)
        )
    }

    pub fn is_int(&self) -> bool {
        self.is_signed_int() || self.is_unsigned_int()
    }

    pub fn is_bool(&self) -> bool {
        self.scalar_kind() == Some(ScalarKind::Bool)
    }

    pub fn component_count(&self) -> u32 {
        match self {
            SemType::Scalar(_) => 1,
            SemType::Vec { count, .. } => *count,
            SemType::Mat { cols, rows, .. } => cols * rows,
            _ => 0,
        }
    }

    pub fn with_scalar(&self, scalar: ScalarKind) -> SemType {
        match self {
            SemType::Scalar(_) => SemType::Scalar(scalar),
            SemType::Vec { count, .. } => SemType::Vec { scalar, count: *count },
            SemType::Mat { cols, rows, .. } => SemType::Mat { scalar, cols: *cols, rows: *rows },
            other => other.clone(),
        }
    }

    pub fn is_opaque_descriptor(&self) -> bool {
        matches!(
            self,
            SemType::Image { .. }
                | SemType::Sampler { .. }
                | SemType::SampledImage { .. }
                | SemType::AccelStruct
        )
    }

    /// Resolve a built-in GLSL type name with an optional image format qualifier.
    pub fn from_builtin(name: &str, format_qual: Option<&str>) -> Option<SemType> {
        use ScalarKind::*;
        let ty = match name {
            "void" => SemType::Void,
            "bool" => SemType::Scalar(Bool),
            "int" => SemType::Scalar(I32),
            "uint" => SemType::Scalar(U32),
            "float" => SemType::Scalar(F32),
            "double" => SemType::Scalar(F64),
            "float16_t" => SemType::Scalar(F16),
            "int8_t" => SemType::Scalar(I8),
            "uint8_t" => SemType::Scalar(U8),
            "int16_t" => SemType::Scalar(I16),
            "uint16_t" => SemType::Scalar(U16),
            "int64_t" => SemType::Scalar(I64),
            "uint64_t" => SemType::Scalar(U64),
            "bvec2" => SemType::Vec { scalar: Bool, count: 2 },
            "bvec3" => SemType::Vec { scalar: Bool, count: 3 },
            "bvec4" => SemType::Vec { scalar: Bool, count: 4 },
            "ivec2" => SemType::Vec { scalar: I32, count: 2 },
            "ivec3" => SemType::Vec { scalar: I32, count: 3 },
            "ivec4" => SemType::Vec { scalar: I32, count: 4 },
            "uvec2" => SemType::Vec { scalar: U32, count: 2 },
            "uvec3" => SemType::Vec { scalar: U32, count: 3 },
            "uvec4" => SemType::Vec { scalar: U32, count: 4 },
            "vec2" => SemType::Vec { scalar: F32, count: 2 },
            "vec3" => SemType::Vec { scalar: F32, count: 3 },
            "vec4" => SemType::Vec { scalar: F32, count: 4 },
            "dvec2" => SemType::Vec { scalar: F64, count: 2 },
            "dvec3" => SemType::Vec { scalar: F64, count: 3 },
            "dvec4" => SemType::Vec { scalar: F64, count: 4 },
            "f16vec2" => SemType::Vec { scalar: F16, count: 2 },
            "f16vec3" => SemType::Vec { scalar: F16, count: 3 },
            "f16vec4" => SemType::Vec { scalar: F16, count: 4 },
            "i8vec2" => SemType::Vec { scalar: I8, count: 2 },
            "i8vec3" => SemType::Vec { scalar: I8, count: 3 },
            "i8vec4" => SemType::Vec { scalar: I8, count: 4 },
            "u8vec2" => SemType::Vec { scalar: U8, count: 2 },
            "u8vec3" => SemType::Vec { scalar: U8, count: 3 },
            "u8vec4" => SemType::Vec { scalar: U8, count: 4 },
            "i16vec2" => SemType::Vec { scalar: I16, count: 2 },
            "i16vec3" => SemType::Vec { scalar: I16, count: 3 },
            "i16vec4" => SemType::Vec { scalar: I16, count: 4 },
            "u16vec2" => SemType::Vec { scalar: U16, count: 2 },
            "u16vec3" => SemType::Vec { scalar: U16, count: 3 },
            "u16vec4" => SemType::Vec { scalar: U16, count: 4 },
            "i64vec2" => SemType::Vec { scalar: I64, count: 2 },
            "i64vec3" => SemType::Vec { scalar: I64, count: 3 },
            "i64vec4" => SemType::Vec { scalar: I64, count: 4 },
            "u64vec2" => SemType::Vec { scalar: U64, count: 2 },
            "u64vec3" => SemType::Vec { scalar: U64, count: 3 },
            "u64vec4" => SemType::Vec { scalar: U64, count: 4 },
            "mat2" | "mat2x2" => SemType::Mat { scalar: F32, cols: 2, rows: 2 },
            "mat2x3" => SemType::Mat { scalar: F32, cols: 2, rows: 3 },
            "mat2x4" => SemType::Mat { scalar: F32, cols: 2, rows: 4 },
            "mat3x2" => SemType::Mat { scalar: F32, cols: 3, rows: 2 },
            "mat3" | "mat3x3" => SemType::Mat { scalar: F32, cols: 3, rows: 3 },
            "mat3x4" => SemType::Mat { scalar: F32, cols: 3, rows: 4 },
            "mat4x2" => SemType::Mat { scalar: F32, cols: 4, rows: 2 },
            "mat4x3" => SemType::Mat { scalar: F32, cols: 4, rows: 3 },
            "mat4" | "mat4x4" => SemType::Mat { scalar: F32, cols: 4, rows: 4 },
            "dmat2" | "dmat2x2" => SemType::Mat { scalar: F64, cols: 2, rows: 2 },
            "dmat2x3" => SemType::Mat { scalar: F64, cols: 2, rows: 3 },
            "dmat2x4" => SemType::Mat { scalar: F64, cols: 2, rows: 4 },
            "dmat3x2" => SemType::Mat { scalar: F64, cols: 3, rows: 2 },
            "dmat3" | "dmat3x3" => SemType::Mat { scalar: F64, cols: 3, rows: 3 },
            "dmat3x4" => SemType::Mat { scalar: F64, cols: 3, rows: 4 },
            "dmat4x2" => SemType::Mat { scalar: F64, cols: 4, rows: 2 },
            "dmat4x3" => SemType::Mat { scalar: F64, cols: 4, rows: 3 },
            "dmat4" | "dmat4x4" => SemType::Mat { scalar: F64, cols: 4, rows: 4 },
            "f16mat2" => SemType::Mat { scalar: F16, cols: 2, rows: 2 },
            "f16mat3" => SemType::Mat { scalar: F16, cols: 3, rows: 3 },
            "f16mat4" => SemType::Mat { scalar: F16, cols: 4, rows: 4 },
            "sampler" => SemType::Sampler { shadow: false },
            "samplerShadow" => SemType::Sampler { shadow: true },
            "accelerationStructureEXT" => SemType::AccelStruct,
            "rayQueryEXT" => SemType::RayQuery,
            other => return parse_image_type(other, format_qual),
        };
        Some(ty)
    }

    /// Build reflection `ImageInfo` for sampled or storage image types.
    pub fn image_info(&self, format_name: Option<String>) -> Option<ImageInfo> {
        let (sampled, dim, depth, arrayed, ms) = match self {
            SemType::Image { sampled, dim, depth, arrayed, ms, .. } => {
                (*sampled, *dim, *depth != 0, *arrayed != 0, *ms != 0)
            }
            SemType::SampledImage { sampled, dim, depth, arrayed, ms } => {
                (*sampled, *dim, *depth != 0, *arrayed != 0, *ms != 0)
            }
            _ => return None,
        };
        let dim = match dim {
            spirv::DIM_1D => ImageDim::Dim1D,
            spirv::DIM_2D => ImageDim::Dim2D,
            spirv::DIM_3D => ImageDim::Dim3D,
            spirv::DIM_CUBE => ImageDim::Cube,
            spirv::DIM_BUFFER => ImageDim::Buffer,
            _ => ImageDim::SubpassData,
        };
        Some(ImageInfo { dim, arrayed, multisampled: ms, depth, sampled_type: sampled, format: format_name })
    }
}

fn parse_image_type(name: &str, format_qual: Option<&str>) -> Option<SemType> {
    let (prefix_sampled, rest) = if let Some(r) = name.strip_prefix("i64") {
        (ScalarKind::I64, r)
    } else if let Some(r) = name.strip_prefix("u64") {
        (ScalarKind::U64, r)
    } else if let Some(r) = name.strip_prefix('i').filter(|_| !name.starts_with("image")) {
        (ScalarKind::I32, r)
    } else if let Some(r) = name.strip_prefix('u') {
        (ScalarKind::U32, r)
    } else {
        (ScalarKind::F32, name)
    };
    if let Some(tail) = rest.strip_prefix("sampler") {
        let (dim, depth, arrayed, ms) = parse_dim_suffix(tail)?;
        return Some(SemType::SampledImage { sampled: prefix_sampled, dim, depth, arrayed, ms });
    }
    if let Some(tail) = rest.strip_prefix("texture") {
        let (dim, depth, arrayed, ms) = parse_dim_suffix(tail)?;
        return Some(SemType::Image {
            sampled: prefix_sampled,
            dim,
            depth,
            arrayed,
            ms,
            sampled_flag: 1,
            format: spirv::FMT_UNKNOWN,
        });
    }
    if let Some(tail) = rest.strip_prefix("image") {
        let (dim, depth, arrayed, ms) = parse_dim_suffix(tail)?;
        let format = format_qual.map(parse_image_format).unwrap_or(spirv::FMT_UNKNOWN);
        return Some(SemType::Image {
            sampled: prefix_sampled,
            dim,
            depth,
            arrayed,
            ms,
            sampled_flag: 2,
            format,
        });
    }
    if rest == "subpassInput" {
        return Some(SemType::Image {
            sampled: prefix_sampled,
            dim: spirv::DIM_SUBPASS_DATA,
            depth: 0,
            arrayed: 0,
            ms: 0,
            sampled_flag: 2,
            format: spirv::FMT_UNKNOWN,
        });
    }
    None
}

fn parse_dim_suffix(s: &str) -> Option<(u32, u32, u32, u32)> {
    match s {
        "1D" => Some((spirv::DIM_1D, 0, 0, 0)),
        "2D" => Some((spirv::DIM_2D, 0, 0, 0)),
        "3D" => Some((spirv::DIM_3D, 0, 0, 0)),
        "Cube" => Some((spirv::DIM_CUBE, 0, 0, 0)),
        "Buffer" => Some((spirv::DIM_BUFFER, 0, 0, 0)),
        "1DArray" => Some((spirv::DIM_1D, 0, 1, 0)),
        "2DArray" => Some((spirv::DIM_2D, 0, 1, 0)),
        "CubeArray" => Some((spirv::DIM_CUBE, 0, 1, 0)),
        "2DMS" => Some((spirv::DIM_2D, 0, 0, 1)),
        "2DMSArray" => Some((spirv::DIM_2D, 0, 1, 1)),
        "1DShadow" => Some((spirv::DIM_1D, 1, 0, 0)),
        "2DShadow" => Some((spirv::DIM_2D, 1, 0, 0)),
        "CubeShadow" => Some((spirv::DIM_CUBE, 1, 0, 0)),
        "1DArrayShadow" => Some((spirv::DIM_1D, 1, 1, 0)),
        "2DArrayShadow" => Some((spirv::DIM_2D, 1, 1, 0)),
        "CubeArrayShadow" => Some((spirv::DIM_CUBE, 1, 1, 0)),
        _ => None,
    }
}

pub fn parse_image_format(s: &str) -> u32 {
    match s {
        "rgba32f" => spirv::FMT_RGBA32F,
        "rgba16f" => spirv::FMT_RGBA16F,
        "rg32f" => spirv::FMT_RG32F,
        "rg16f" => spirv::FMT_RG16F,
        "r11f_g11f_b10f" => spirv::FMT_R11F_G11F_B10F,
        "r32f" => spirv::FMT_R32F,
        "r16f" => spirv::FMT_R16F,
        "rgba16" => spirv::FMT_RGBA16,
        "rgb10_a2" => spirv::FMT_RGB10_A2,
        "rgba8" => spirv::FMT_RGBA8,
        "rg16" => spirv::FMT_RG16,
        "rg8" => spirv::FMT_RG8,
        "r16" => spirv::FMT_R16,
        "r8" => spirv::FMT_R8,
        "rgba16_snorm" => spirv::FMT_RGBA16_SNORM,
        "rgba8_snorm" => spirv::FMT_RGBA8_SNORM,
        "rg16_snorm" => spirv::FMT_RG16_SNORM,
        "rg8_snorm" => spirv::FMT_RG8_SNORM,
        "r16_snorm" => spirv::FMT_R16_SNORM,
        "r8_snorm" => spirv::FMT_R8_SNORM,
        "rgba32i" => spirv::FMT_RGBA32I,
        "rgba16i" => spirv::FMT_RGBA16I,
        "rgba8i" => spirv::FMT_RGBA8I,
        "rg32i" => spirv::FMT_RG32I,
        "rg16i" => spirv::FMT_RG16I,
        "rg8i" => spirv::FMT_RG8I,
        "r32i" => spirv::FMT_R32I,
        "r16i" => spirv::FMT_R16I,
        "r8i" => spirv::FMT_R8I,
        "rgba32ui" => spirv::FMT_RGBA32UI,
        "rgba16ui" => spirv::FMT_RGBA16UI,
        "rgba8ui" => spirv::FMT_RGBA8UI,
        "rgb10_a2ui" => spirv::FMT_RGB10_A2UI,
        "rg32ui" => spirv::FMT_RG32UI,
        "rg16ui" => spirv::FMT_RG16UI,
        "rg8ui" => spirv::FMT_RG8UI,
        "r32ui" => spirv::FMT_R32UI,
        "r16ui" => spirv::FMT_R16UI,
        "r8ui" => spirv::FMT_R8UI,
        "r64ui" => spirv::FMT_R64UI,
        "r64i" => spirv::FMT_R64I,
        _ => spirv::FMT_UNKNOWN,
    }
}

/// Definition of a user struct or buffer block field.
#[derive(Clone, Debug)]
pub struct StructFieldInfo {
    pub name: String,
    pub ty: SemType,
    pub row_major: bool,
    pub explicit_offset: Option<u32>,
}

/// Definition of a user struct registered during semantic analysis.
#[derive(Clone, Debug)]
pub struct StructInfo {
    pub name: String,
    pub fields: Vec<StructFieldInfo>,
}

/// Definition of a `buffer_reference` type (which may be forward-declared).
#[derive(Clone, Debug)]
pub struct BufferRefInfo {
    pub name: String,
    pub align: u32,
    pub mem_layout: MemLayout,
    pub readonly: bool,
    pub writeonly: bool,
    pub fields: Option<Vec<StructFieldInfo>>,
    pub spv_struct_id: u32,
    pub spv_ptr_ty: u32,
}

pub fn round_up(val: u32, align: u32) -> u32 {
    if align <= 1 {
        return val;
    }
    let rem = val % align;
    if rem == 0 { val } else { val + (align - rem) }
}

/// Compute `(size, align, array_stride, matrix_stride)` for a type under a memory layout.
pub fn type_layout(
    ty: &SemType,
    rule: MemLayout,
    row_major: bool,
    structs: &[StructInfo],
    brefs: &[BufferRefInfo],
    depth: usize,
) -> (u32, u32, Option<u32>, Option<u32>) {
    if depth > 32 {
        return (4, 4, None, None);
    }
    match ty {
        SemType::Scalar(sk) => {
            let s = sk.byte_size();
            (s, s, None, None)
        }
        SemType::Vec { scalar, count } => {
            let s = scalar.byte_size();
            let align = match rule {
                MemLayout::Scalar => s,
                MemLayout::Std140 | MemLayout::Std430 => {
                    if *count == 2 { 2 * s } else { 4 * s }
                }
            };
            (s * *count, align, None, None)
        }
        SemType::Mat { scalar, cols, rows } => {
            let vec_len = if row_major { *cols } else { *rows };
            let count = if row_major { *rows } else { *cols };
            let s = scalar.byte_size();
            let vec_align = match rule {
                MemLayout::Scalar => s,
                MemLayout::Std140 => {
                    let a = if vec_len == 2 { 2 * s } else { 4 * s };
                    round_up(a, 16)
                }
                MemLayout::Std430 => {
                    if vec_len == 2 { 2 * s } else { 4 * s }
                }
            };
            let stride = round_up(vec_len * s, vec_align);
            (stride * count, vec_align, None, Some(stride))
        }
        SemType::Array { elem, len } => {
            let (es, ea, _, _) = type_layout(elem, rule, row_major, structs, brefs, depth + 1);
            let align = if rule == MemLayout::Std140 { round_up(ea, 16) } else { ea };
            let stride = round_up(es, align);
            let size = match len {
                Some(n) => stride.saturating_mul(*n),
                None => 0,
            };
            (size, align, Some(stride), None)
        }
        SemType::Struct(idx) => {
            let layout = compute_struct_layout(&structs[*idx], rule, structs, brefs, depth + 1);
            (layout.size, layout.align, None, None)
        }
        SemType::BufferRef(_) => (8, 8, None, None),
        _ => (4, 4, None, None),
    }
}

/// Compute full reflected `StructLayout` for a struct or buffer block.
pub fn compute_struct_layout(
    info: &StructInfo,
    rule: MemLayout,
    structs: &[StructInfo],
    brefs: &[BufferRefInfo],
    depth: usize,
) -> StructLayout {
    let mut fields = Vec::with_capacity(info.fields.len());
    let mut offset = 0u32;
    let mut max_align = if rule == MemLayout::Std140 { 16 } else { 1 };
    for f in &info.fields {
        let (size, align, arr_stride, mat_stride) =
            type_layout(&f.ty, rule, f.row_major, structs, brefs, depth + 1);
        let f_align = if align == 0 { 1 } else { align };
        max_align = max_align.max(f_align);
        let field_off = match f.explicit_offset {
            Some(off) => off,
            None => round_up(offset, f_align),
        };
        offset = field_off.saturating_add(size);
        let fty = to_field_type(&f.ty, rule, structs, brefs, depth + 1);
        fields.push(FieldLayout {
            name: f.name.clone(),
            offset: field_off,
            size,
            align: f_align,
            array_stride: arr_stride,
            matrix_stride: mat_stride,
            row_major: f.row_major,
            ty: fty,
        });
    }
    let total = round_up(offset, max_align);
    StructLayout { name: info.name.clone(), mem_layout: rule, size: total, align: max_align, fields }
}

pub fn to_field_type(
    ty: &SemType,
    rule: MemLayout,
    structs: &[StructInfo],
    brefs: &[BufferRefInfo],
    depth: usize,
) -> FieldType {
    if depth > 32 {
        return FieldType::Scalar(ScalarKind::U32);
    }
    match ty {
        SemType::Scalar(s) => FieldType::Scalar(*s),
        SemType::Vec { scalar, count } => FieldType::Vector { scalar: *scalar, count: *count },
        SemType::Mat { scalar, cols, rows } => {
            FieldType::Matrix { scalar: *scalar, cols: *cols, rows: *rows }
        }
        SemType::Array { elem, len } => FieldType::Array {
            elem: Box::new(to_field_type(elem, rule, structs, brefs, depth + 1)),
            len: *len,
        },
        SemType::Struct(idx) => {
            let sl = compute_struct_layout(&structs[*idx], rule, structs, brefs, depth + 1);
            FieldType::Struct(Box::new(sl))
        }
        SemType::BufferRef(idx) => FieldType::BufferRef(brefs[*idx].name.clone()),
        _ => FieldType::Scalar(ScalarKind::U32),
    }
}
