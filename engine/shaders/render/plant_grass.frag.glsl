#version 460
#extension GL_EXT_mesh_shader : require

layout(location = 0) in vec3 in_color;
layout(location = 1) in vec3 in_normal;
layout(location = 2) in vec2 in_motion;
layout(location = 3) in vec3 in_backlit;

layout(location = 0) out vec4 out_color;
layout(location = 1) out vec4 out_normal;
layout(location = 2) out vec4 out_motion;
layout(location = 3) out vec4 out_glow;

void main() {
    // Matches `surface.comp.glsl` G-buffer layout bit-for-bit.
    out_color = vec4(sqrt(clamp(in_color, vec3(0.0), vec3(1.0))), 0.0);
    out_normal = vec4(normalize(in_normal), 0.90);
    out_motion = vec4(in_motion, 0.015, 0.0);
    out_glow = vec4(in_backlit, 0.85);
}
