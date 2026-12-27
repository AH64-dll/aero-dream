#version 460
#include "render/flame.glsl"

// The rectangle of the screen that holds the whole fire.
void main() {
    vec2 least = vec2(1), most = vec2(-1);
    vec3 a = push.foot + min(push.lean, vec3(0)) - vec3(push.wide * ROOM, push.wide * 0.3, push.wide * ROOM);
    vec3 b = push.foot + max(push.lean, vec3(0)) + vec3(push.wide * ROOM, push.high, push.wide * ROOM);
    bool is_near = false;
    float own = 1.0;
    for (int i = 0; i < 8; i++) {
        vec4 p = push.frame.steady * vec4(mix(a, b, vec3(i & 1, i >> 1 & 1, i >> 2)), 1);
        if (p.w < 0.05) { is_near = true; continue; }
        least = min(least, p.xy / p.w);
        most = max(most, p.xy / p.w);
    }
    if (is_near) { least = vec2(-1); most = vec2(1); }
    least = clamp(least, vec2(-1), vec2(1));
    most = clamp(most, vec2(-1), vec2(1));
    int i = gl_VertexIndex;
    vec2 at = vec2(i == 1 || i == 2 || i == 4, i == 2 || i == 4 || i == 5);
    gl_Position = vec4(mix(least, most, at), 0.5, 1);
}
