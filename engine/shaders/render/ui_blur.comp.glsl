#version 460
// Fast quarter-resolution Dual-Kawase backdrop blur for UI glass panels.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push {
    uint from;
    uint to;
    uvec2 size;
    float offset;
    uint mode; // 0 = downsample from full-res, 1 = Kawase blur step
} push;

vec3 tap(vec2 uv) {
    return look_level(push.from, SMOOTH_CLAMP, uv, 0.0).rgb;
}

void main() {
    uvec2 p = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(p, push.size))) return;
    vec2 one = 1.0 / vec2(push.size);
    vec2 uv = (vec2(p) + 0.5) * one;
    vec2 o = one * push.offset;
    vec3 sum;
    if (push.mode == 0u) {
        // 5-tap box/tent downsample covers a wide footprint with hardware bilinear filtering.
        sum = tap(uv) * 0.25;
        sum += (tap(uv + vec2(-o.x, -o.y)) + tap(uv + vec2(o.x, -o.y))
              + tap(uv + vec2(-o.x, o.y)) + tap(uv + vec2(o.x, o.y))) * 0.1875;
    } else {
        // 5-tap Kawase kernel: smooth isotropic blur at 4x lower bandwidth than Gaussian.
        sum = tap(uv) * 0.2;
        sum += (tap(uv + vec2(-o.x, -o.y)) + tap(uv + vec2(o.x, -o.y))
              + tap(uv + vec2(-o.x, o.y)) + tap(uv + vec2(o.x, o.y))) * 0.2;
    }
    imageStore(images[push.to], ivec2(p), vec4(sum, 1.0));
}
