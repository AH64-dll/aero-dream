#version 460
#extension GL_EXT_mesh_shader : require
#include "render/frame.glsl"

layout(buffer_reference, scalar) readonly buffer Unused { uint x; };
layout(push_constant, scalar) uniform Push {
    Frame frame;
    uint64_t trees;
    uint64_t vis;
    uint64_t args;
    uint64_t frames;
    uint color_tex;
    uint normal_tex;
    float time;
    float time_before;
    float near_start;
    float near_end;
    float far_start;
    float far_end;
} push;

layout(location = 0) in vec2 in_uv;
layout(location = 1) in vec2 in_motion;
layout(location = 2) flat in float in_yaw;
layout(location = 3) flat in float in_fade;
layout(location = 4) flat in float in_tint;

layout(location = 0) out vec4 out_color;
layout(location = 1) out vec4 out_normal;
layout(location = 2) out vec4 out_motion;
layout(location = 3) out vec4 out_glow;

void main() {
    if (in_fade <= 0.01) discard;
    float threshold = dither(uvec2(gl_FragCoord.xy), push.frame.number);
    if (in_fade < threshold) discard;

    // Request full mip 0 for both impostor albedo and normal atlases via the GPU streaming feedback buffer.
    uint fb_tex = (push.frame.number & 1u) == 0u ? push.color_tex : push.normal_tex;
    float cur = tex_current_mip(push.frame, fb_tex);
    uint rel = uint(clamp(16 - int(cur), 0, 31));
    write_feedback(push.frame, ivec2(gl_FragCoord.xy), (fb_tex << 8u) | rel);

    vec4 tex_c = texture(sampler2D(textures[nonuniformEXT(push.color_tex)], samplers[SMOOTH_REPEAT]), in_uv);
    if (tex_c.a < 0.36) discard;
    vec4 tex_n = texture(sampler2D(textures[nonuniformEXT(push.normal_tex)], samplers[SMOOTH_REPEAT]), in_uv);
    vec3 n_obj = normalize(tex_n.rgb * 2.0 - 1.0);
    float sy = sin(in_yaw), cy = cos(in_yaw);
    vec3 n_world = normalize(vec3(n_obj.x * cy + n_obj.z * sy, max(n_obj.y, 0.25), -n_obj.x * sy + n_obj.z * cy) + vec3(0.0, 0.32, 0.0));
    // Matches `surface.comp.glsl` G-buffer layout bit-for-bit.
    vec3 col = clamp(tex_c.rgb * in_tint, vec3(0.0), vec3(1.0));
    out_color = vec4(sqrt(col), 0.0);
    out_normal = vec4(n_world, 0.78);
    out_motion = vec4(in_motion, 0.04, 0.0);
    out_glow = vec4(vec3(0.0), 0.78);
}
