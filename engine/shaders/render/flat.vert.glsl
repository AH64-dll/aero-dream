#version 460
#include "render/flat.glsl"
layout(location = 0) out vec2 out_uv;
layout(location = 1) flat out uint out_number;
void main() {
    Flat q = push.flats.at[gl_InstanceIndex];
    uint i = uint(gl_VertexIndex);
    vec2 at = vec2(i == 1u || i == 2u || i == 4u ? 1.0 : 0.0, i == 2u || i == 4u || i == 5u ? 1.0 : 0.0);
    vec3 p = q.corner + q.across * at.x + q.down * at.y;
    out_uv = mix(q.uv.xy, q.uv.zw, at);
    out_number = uint(gl_InstanceIndex);
    gl_Position = (q.how & ON_SCREEN) != 0u ? vec4(p.xy * 2.0 - 1.0, 1, 1) : push.frame.steady * vec4(p, 1);
}
