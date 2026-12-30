#version 460
#include "render/flat.glsl"
// What is on the screen has no light and nothing in front of it. A processor that draws reads nothing for each pixel here
// but what is handed on.
layout(location = 0) out vec2 out_uv;
layout(location = 1) flat out uint out_image;
layout(location = 2) flat out vec4 out_color;
layout(location = 3) flat out vec4 out_edge;
layout(location = 4) flat out float out_soft;
layout(location = 5) flat out uint out_how;

void main() {
    Flat q = push.flats.at[gl_InstanceIndex];
    uint i = uint(gl_VertexIndex);
    vec2 at = vec2(i == 1u || i == 2u || i == 4u ? 1.0 : 0.0, i == 2u || i == 4u || i == 5u ? 1.0 : 0.0);
    vec3 p = q.corner + q.across * at.x + q.down * at.y;
    if ((q.how & BENT) != 0u) p += q.edge.xyz * (at.x * at.y);
    out_uv = mix(q.uv.xy, q.uv.zw, at);
    out_image = q.image;
    out_color = q.color;
    out_edge = q.edge;
    out_soft = q.soft;
    out_how = q.how;
    gl_Position = vec4(p.xy * 2.0 - 1.0, 1, 1);
}
