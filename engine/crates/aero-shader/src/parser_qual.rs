//! Qualifier, `layout(...)`, and built-in type-name parsing helpers for `parser`.
use crate::ast::{Qualifiers, Storage};
use crate::lexer::TokKind;
use crate::parser::Parser;
use crate::reflect::MemLayout;

impl<'a> Parser<'a> {
    pub(crate) fn parse_qualifiers(&mut self) -> Qualifiers {
        let mut q = Qualifiers::default();
        loop {
            let Some(TokKind::Ident(word)) = self.peek().cloned() else { break };
            match word.as_str() {
                "layout" => {
                    self.bump();
                    self.parse_layout_args(&mut q);
                }
                "in" => { self.bump(); q.storage = Some(Storage::In); }
                "out" => { self.bump(); q.storage = Some(Storage::Out); }
                "inout" => { self.bump(); q.storage = Some(Storage::InOut); }
                "uniform" => { self.bump(); q.storage = Some(Storage::Uniform); }
                "buffer" => { self.bump(); q.storage = Some(Storage::Buffer); }
                "shared" => { self.bump(); q.storage = Some(Storage::Shared); }
                "taskPayloadSharedEXT" => {
                    self.bump();
                    q.storage = Some(Storage::TaskPayloadShared);
                }
                "const" => { self.bump(); q.is_const = true; }
                "readonly" => { self.bump(); q.readonly = true; }
                "writeonly" => { self.bump(); q.writeonly = true; }
                "coherent" => { self.bump(); q.coherent = true; }
                "volatile" => { self.bump(); q.volatile = true; }
                "restrict" => { self.bump(); q.restrict = true; }
                "flat" => { self.bump(); q.flat = true; }
                "noperspective" => { self.bump(); q.noperspective = true; }
                "centroid" => { self.bump(); q.centroid = true; }
                "sample" => { self.bump(); q.sample = true; }
                "patch" => { self.bump(); q.patch = true; }
                "invariant" => { self.bump(); q.invariant = true; }
                "perprimitiveEXT" => { self.bump(); q.per_primitive = true; }
                "precise" | "smooth" | "highp" | "mediump" | "lowp" => { self.bump(); }
                _ => break,
            }
        }
        q
    }

    fn parse_layout_args(&mut self, q: &mut Qualifiers) {
        q.has_layout = true;
        if !self.expect(&TokKind::LParen, "'(' after layout") {
            return;
        }
        while !self.eof() && !self.at(&TokKind::RParen) {
            let sp = self.span();
            let key = self.expect_ident("layout qualifier");
            let val = if self.eat(&TokKind::Eq) {
                match self.peek().cloned() {
                    Some(TokKind::IntLit(v, _)) => {
                        self.bump();
                        Some(v as u32)
                    }
                    Some(TokKind::Ident(s)) => {
                        self.bump();
                        self.err(sp, format!("expected integer for layout '{key}', got '{s}'"));
                        None
                    }
                    _ => {
                        self.err(sp, format!("expected integer for layout '{key}'"));
                        None
                    }
                }
            } else {
                None
            };
            match key.as_str() {
                "set" => q.set = val,
                "binding" => q.binding = val,
                "location" => q.location = val,
                "component" => q.component = val,
                "index" => q.index = val,
                "offset" => q.offset = val,
                "align" => q.align = val,
                "constant_id" => q.constant_id = val,
                "input_attachment_index" => q.input_attachment_index = val,
                "push_constant" => q.push_constant = true,
                "buffer_reference" => q.buffer_reference = true,
                "buffer_reference_align" => q.buffer_reference_align = val,
                "std140" => q.mem_layout = Some(MemLayout::Std140),
                "std430" => q.mem_layout = Some(MemLayout::Std430),
                "scalar" => q.mem_layout = Some(MemLayout::Scalar),
                "row_major" => q.row_major = true,
                "column_major" => q.column_major = true,
                "local_size_x" => q.local_size[0] = val,
                "local_size_y" => q.local_size[1] = val,
                "local_size_z" => q.local_size[2] = val,
                "local_size_x_id" => q.local_size_id[0] = val,
                "local_size_y_id" => q.local_size_id[1] = val,
                "local_size_z_id" => q.local_size_id[2] = val,
                "max_vertices" => q.max_vertices = val,
                "max_primitives" => q.max_primitives = val,
                "triangles" | "lines" | "points" => q.topology = Some(key),
                "early_fragment_tests" => q.early_fragment_tests = true,
                "origin_upper_left" => q.origin_upper_left = true,
                "depth_any" | "depth_greater" | "depth_less" | "depth_unchanged" => {
                    q.depth_mode = Some(key);
                }
                _ if is_image_format_qual(&key) => q.image_format = Some(key),
                "shared" | "packed" | "pixel_center_integer" | "invocations" | "vertices" => {}
                other => {
                    let msg = format!("unknown layout qualifier '{other}'");
                    self.diags.push_warning(self.sources, sp, msg);
                }
            }
            if !self.eat(&TokKind::Comma) {
                break;
            }
        }
        self.expect(&TokKind::RParen, "')' closing layout");
    }
}

fn is_image_format_qual(s: &str) -> bool {
    matches!(
        s,
        "rgba32f" | "rgba16f" | "rg32f" | "rg16f" | "r11f_g11f_b10f" | "r32f" | "r16f"
        | "rgba16" | "rgb10_a2" | "rgba8" | "rg16" | "rg8" | "r16" | "r8"
        | "rgba16_snorm" | "rgba8_snorm" | "rg16_snorm" | "rg8_snorm" | "r16_snorm" | "r8_snorm"
        | "rgba32i" | "rgba16i" | "rgba8i" | "rg32i" | "rg16i" | "rg8i" | "r32i" | "r16i" | "r8i"
        | "rgba32ui" | "rgba16ui" | "rgba8ui" | "rgb10_a2ui" | "rg32ui" | "rg16ui" | "rg8ui"
        | "r32ui" | "r16ui" | "r8ui" | "r64ui" | "r64i"
    )
}

pub(crate) fn is_builtin_type(s: &str) -> bool {
    matches!(
        s,
        "void" | "bool" | "int" | "uint" | "float" | "double"
        | "int8_t" | "uint8_t" | "int16_t" | "uint16_t" | "int64_t" | "uint64_t" | "float16_t"
        | "bvec2" | "bvec3" | "bvec4" | "ivec2" | "ivec3" | "ivec4" | "uvec2" | "uvec3" | "uvec4"
        | "vec2" | "vec3" | "vec4" | "dvec2" | "dvec3" | "dvec4"
        | "i8vec2" | "i8vec3" | "i8vec4" | "u8vec2" | "u8vec3" | "u8vec4"
        | "i16vec2" | "i16vec3" | "i16vec4" | "u16vec2" | "u16vec3" | "u16vec4"
        | "i64vec2" | "i64vec3" | "i64vec4" | "u64vec2" | "u64vec3" | "u64vec4"
        | "f16vec2" | "f16vec3" | "f16vec4"
        | "mat2" | "mat3" | "mat4" | "mat2x2" | "mat2x3" | "mat2x4"
        | "mat3x2" | "mat3x3" | "mat3x4" | "mat4x2" | "mat4x3" | "mat4x4"
        | "dmat2" | "dmat3" | "dmat4" | "dmat2x2" | "dmat2x3" | "dmat2x4"
        | "dmat3x2" | "dmat3x3" | "dmat3x4" | "dmat4x2" | "dmat4x3" | "dmat4x4"
        | "f16mat2" | "f16mat3" | "f16mat4"
        | "f16mat2x2" | "f16mat2x3" | "f16mat2x4"
        | "f16mat3x2" | "f16mat3x3" | "f16mat3x4"
        | "f16mat4x2" | "f16mat4x3" | "f16mat4x4"
        | "sampler" | "samplerShadow"
        | "sampler1D" | "sampler2D" | "sampler3D" | "samplerCube"
        | "sampler1DArray" | "sampler2DArray" | "samplerCubeArray"
        | "sampler2DMS" | "sampler2DMSArray" | "samplerBuffer"
        | "sampler1DShadow" | "sampler2DShadow" | "samplerCubeShadow"
        | "sampler1DArrayShadow" | "sampler2DArrayShadow" | "samplerCubeArrayShadow"
        | "isampler1D" | "isampler2D" | "isampler3D" | "isamplerCube"
        | "isampler1DArray" | "isampler2DArray" | "isamplerCubeArray" | "isamplerBuffer"
        | "isampler2DMS" | "isampler2DMSArray"
        | "usampler1D" | "usampler2D" | "usampler3D" | "usamplerCube"
        | "usampler1DArray" | "usampler2DArray" | "usamplerCubeArray" | "usamplerBuffer"
        | "usampler2DMS" | "usampler2DMSArray"
        | "texture1D" | "texture2D" | "texture3D" | "textureCube"
        | "texture1DArray" | "texture2DArray" | "textureCubeArray" | "textureBuffer"
        | "texture2DMS" | "texture2DMSArray"
        | "itexture1D" | "itexture2D" | "itexture3D" | "itextureCube"
        | "itexture1DArray" | "itexture2DArray" | "itextureCubeArray" | "itextureBuffer"
        | "utexture1D" | "utexture2D" | "utexture3D" | "utextureCube"
        | "utexture1DArray" | "utexture2DArray" | "utextureCubeArray" | "utextureBuffer"
        | "image1D" | "image2D" | "image3D" | "imageCube"
        | "image1DArray" | "image2DArray" | "imageCubeArray" | "imageBuffer"
        | "image2DMS" | "image2DMSArray"
        | "iimage1D" | "iimage2D" | "iimage3D" | "iimageCube"
        | "iimage1DArray" | "iimage2DArray" | "iimageCubeArray" | "iimageBuffer"
        | "iimage2DMS" | "iimage2DMSArray"
        | "uimage1D" | "uimage2D" | "uimage3D" | "uimageCube"
        | "uimage1DArray" | "uimage2DArray" | "uimageCubeArray" | "uimageBuffer"
        | "uimage2DMS" | "uimage2DMSArray"
        | "i64image1D" | "u64image1D" | "i64image2D" | "u64image2D"
        | "i64image3D" | "u64image3D" | "i64imageCube" | "u64imageCube"
        | "i64image1DArray" | "u64image1DArray" | "i64image2DArray" | "u64image2DArray"
        | "i64imageCubeArray" | "u64imageCubeArray" | "i64imageBuffer" | "u64imageBuffer"
        | "i64image2DMS" | "u64image2DMS" | "i64image2DMSArray" | "u64image2DMSArray"
        | "subpassInput" | "isubpassInput" | "usubpassInput"
        | "accelerationStructureEXT" | "rayQueryEXT"
    )
}
