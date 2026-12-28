// Included by every shader. Matches crates/aero-gpu/src/resources.rs.
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference2 : require
#extension GL_EXT_scalar_block_layout : require
#extension GL_EXT_nonuniform_qualifier : require
#extension GL_EXT_shader_explicit_arithmetic_types : require
#extension GL_EXT_shader_image_load_formatted : require
#extension GL_EXT_samplerless_texture_functions : require

layout(set = 0, binding = 0) uniform texture2D textures[];
layout(set = 0, binding = 0) uniform texture2DArray texture_arrays[];
layout(set = 0, binding = 0) uniform texture3D texture_volumes[];
layout(set = 0, binding = 0) uniform textureCube texture_cubes[];
layout(set = 0, binding = 0) uniform utexture2D texture_ids[];
layout(set = 0, binding = 1) uniform image2D images[];
layout(set = 0, binding = 1) uniform image2DArray image_arrays[];
layout(set = 0, binding = 1) uniform image3D image_volumes[];
layout(set = 0, binding = 1) uniform uimage2D image_ids[];
layout(set = 0, binding = 2) uniform sampler samplers[];
layout(set = 0, binding = 2) uniform samplerShadow samplers_shadow[];

#define SMOOTH_REPEAT 0
#define SMOOTH_CLAMP 1
#define SHARP_CLAMP 2
#define SHARP_REPEAT 3
#define FARTHEST 4
#define SHADOW 5
// Without extra looks along slanted surfaces.
#define PLAIN_REPEAT 6

const float PI = 3.14159265358979;

vec4 look(uint texture_number, uint how, vec2 uv) {
    return texture(sampler2D(textures[nonuniformEXT(texture_number)], samplers[how]), uv);
}
vec4 look_level(uint texture_number, uint how, vec2 uv, float level) {
    return textureLod(sampler2D(textures[nonuniformEXT(texture_number)], samplers[how]), uv, level);
}
