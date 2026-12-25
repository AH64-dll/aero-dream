#version 460
// Adds a smaller, softer level to a larger one.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { uint image; uint level; uint to; uvec2 size; float part; } push;
void main() {
    uvec2 p = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(p, push.size))) return;
    vec2 uv = (vec2(p) + 0.5) / vec2(push.size), o = 1.0 / vec2(push.size);
    vec3 sum = look_level(push.image, SMOOTH_CLAMP, uv, float(push.level)).rgb * 4.0;
    for (int i = 0; i < 4; i++) {
        vec2 a = vec2((i & 1) != 0 ? 1.0 : -1.0, (i & 2) != 0 ? 1.0 : -1.0);
        sum += look_level(push.image, SMOOTH_CLAMP, uv + a * o, float(push.level)).rgb;
        vec2 b = i < 2 ? vec2(a.x, 0) : vec2(0, (i & 1) != 0 ? 1.0 : -1.0);
        sum += look_level(push.image, SMOOTH_CLAMP, uv + b * o * 1.4, float(push.level)).rgb * 2.0;
    }
    vec3 now = imageLoad(images[push.to], ivec2(p)).rgb;
    imageStore(images[push.to], ivec2(p), vec4(mix(now, sum / 16.0, push.part), 1));
}
