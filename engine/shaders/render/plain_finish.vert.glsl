#version 460
layout(location = 0) out vec2 uv;
void main() {
    vec2 at = vec2(gl_VertexIndex == 1 ? 3.0 : -1.0, gl_VertexIndex == 2 ? 3.0 : -1.0);
    uv = at * 0.5 + 0.5;
    gl_Position = vec4(at, 0, 1);
}
