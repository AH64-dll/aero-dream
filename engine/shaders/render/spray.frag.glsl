#version 460
#include "render/spray.glsl"
layout(location = 0) in vec2 at;
layout(location = 1) flat in vec4 what;
layout(location = 2) flat in vec4 grain;
layout(location = 0) out vec4 result;            // all times metres of water: 1, white, depth, speed up

float hashed(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hashed(i), hashed(i + vec2(1, 0)), f.x), mix(hashed(i + vec2(0, 1)), hashed(i + vec2(1, 1)), f.x), f.y);
}

void main() {
    Frame f = push.frame;
    float solid = texelFetch(textures[f.depth], ivec2(gl_FragCoord.xy * COARSE), 0).r;
    if (gl_FragCoord.z < solid) discard;
    float round = max(1.0 - dot(at, at), 0.0);
    if (round <= 0.0) discard;
    float thick = what.x * round;
    if (what.w > 0.0) {
        // Torn into threads and grains, which hold the same water.
        vec2 p = grain.xy + at * grain.zw;
        thick *= mix(1.0, smoothstep(0.38, 0.8, noise(p * 1.4)) * 3.2, what.w);
    }
    result = vec4(thick, thick * what.y, thick * gl_FragCoord.z, thick * what.z);
}
