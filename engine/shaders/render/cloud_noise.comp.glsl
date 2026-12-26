#version 460
// A small volume of noise that repeats, from which clouds are made. Drawn once.
#include "render/frame.glsl"
layout(local_size_x = 4, local_size_y = 4, local_size_z = 4) in;
layout(push_constant, scalar) uniform Push { uint to; uint size; } push;

uvec3 lot(ivec3 at, int round, uint kind) {
    uvec3 v = uvec3((at % round + round) % round) + kind * 71u;
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> 16;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return v >> 8;
}
vec3 part(uvec3 v) { return vec3(v) / 16777216.0; }

float waves(vec3 p, int round, uint kind) {
    p *= float(round);
    vec3 i = floor(p), t = p - i, s = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    float sum = 0.0;
    for (int n = 0; n < 8; n++) {
        ivec3 o = ivec3(n & 1, (n >> 1) & 1, n >> 2);
        vec3 lean = part(lot(ivec3(i) + o, round, kind)) * 2.0 - 1.0, w = mix(1.0 - s, s, vec3(o));
        sum += dot(lean, t - vec3(o)) * w.x * w.y * w.z;
    }
    return sum;
}
// 1 in the middle of each ball, 0 between them.
float balls(vec3 p, int round, uint kind) {
    p *= float(round);
    vec3 i = floor(p), t = p - i;
    float near = 1.0;
    for (int n = 0; n < 27; n++) {
        ivec3 o = ivec3(n % 3, (n / 3) % 3, n / 9) - 1;
        vec3 to = vec3(o) + part(lot(ivec3(i) + o, round, kind)) - t;
        near = min(near, dot(to, to));
    }
    return 1.0 - sqrt(near);
}

void main() {
    uvec3 c = gl_GlobalInvocationID;
    if (any(greaterThanEqual(c, uvec3(push.size)))) return;
    vec3 p = (vec3(c) + 0.5) / float(push.size);
    float soft = waves(p, 4, 1u) + waves(p, 8, 2u) * 0.5 + waves(p, 16, 3u) * 0.25;
    float big = balls(p, 4, 4u) * 0.625 + balls(p, 8, 5u) * 0.25 + balls(p, 16, 6u) * 0.125;
    float small = balls(p, 6, 7u) * 0.6 + balls(p, 12, 8u) * 0.3 + balls(p, 20, 9u) * 0.1;
    float wide = waves(p, 3, 10u) + waves(p, 6, 11u) * 0.5 + waves(p, 12, 12u) * 0.25;
    float body = smoothstep(0.12, 0.88, 0.5 + soft * 0.55 + (big - 0.5) * 0.75);
    imageStore(image_volumes[push.to], ivec3(c), vec4(body, smoothstep(0.15, 0.85, big), smoothstep(0.15, 0.85, small), smoothstep(0.0, 1.0, 0.5 + wide * 0.9)));
}
