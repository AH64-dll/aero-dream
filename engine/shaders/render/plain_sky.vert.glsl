#version 460
// One triangle over the whole picture, as far away as anything can be.
#include "render/plain.glsl"
layout(location = 0) out vec3 way;
void main() {
    vec2 at = vec2(gl_VertexIndex == 1 ? 3.0 : -1.0, gl_VertexIndex == 2 ? 3.0 : -1.0);
    gl_Position = vec4(at, 0, 1);
    vec4 there = push.frame.inverse_matrix * vec4(at, 1e-4, 1);
    way = there.xyz / there.w - push.lit.eye;
}
