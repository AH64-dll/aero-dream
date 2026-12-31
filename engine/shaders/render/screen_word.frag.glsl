#version 460
#include "render/flat.glsl"
// The same letters as in flat.frag.glsl.
layout(location = 0) in vec2 uv;
layout(location = 1) flat in uint image;
layout(location = 2) flat in vec4 color;
layout(location = 3) flat in vec4 edge;
layout(location = 4) flat in float soft;
layout(location = 0) out vec4 result;

void main() {
    float d = look_level(image, SMOOTH_CLAMP, uv, 0.0).r;
    float blur = max(fwidth(d) * 0.7, 0.004);
    float inside = smoothstep(0.5 - blur, 0.5 + blur, d);
    float around = soft > 0.0 ? smoothstep(0.5 - soft - blur, 0.5 - soft + blur, d) * edge.a : 0.0;
    result = vec4(color.rgb * inside + edge.rgb * max(around - inside, 0.0), max(inside, around)) * color.a;
}
