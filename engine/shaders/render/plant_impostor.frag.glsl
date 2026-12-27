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
    vec2 wind;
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

    // Impostor atlas is uploaded fully resident at mip 0 inside `Plants`; no feedback stall.
    vec4 tex_c = texture(sampler2D(textures[nonuniformEXT(push.color_tex)], samplers[SMOOTH_REPEAT]), in_uv);
    if (tex_c.a < 0.34) discard;
    vec4 tex_n = texture(sampler2D(textures[nonuniformEXT(push.normal_tex)], samplers[SMOOTH_REPEAT]), in_uv);
    vec3 n_obj = normalize(tex_n.rgb * 2.0 - 1.0);
    float sy = sin(in_yaw), cy = cos(in_yaw);
    vec3 n_world = normalize(vec3(n_obj.x * cy + n_obj.z * sy, max(n_obj.y, 0.35), -n_obj.x * sy + n_obj.z * cy) + vec3(0.0, 0.48, 0.0));
    // Matches `surface.comp.glsl` G-buffer layout bit-for-bit, with sunlit crown translucency glow.
    vec3 col = clamp(tex_c.rgb * in_tint, vec3(0.0), vec3(1.0));
    float sun_back = pow(max(dot(n_world, -push.frame.sun), 0.0), 2.5) * max(push.frame.sun.y, 0.0);
    vec3 backlit = col * push.frame.sun_color * (0.34 * sun_back);
    out_color = vec4(sqrt(col), 0.0);
    out_normal = vec4(n_world, 0.97);
    out_motion = vec4(in_motion, 0.04, 0.0);
    out_glow = vec4(backlit, 0.80);
}
