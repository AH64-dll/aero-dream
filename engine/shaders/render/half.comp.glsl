#version 460
// The next smaller level of an image, softly.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { uint from; uint level; uint to; uvec2 size; uint wraps; float limit; float grey; } push;
vec3 pick(vec2 uv) {
    return min(textureLod(sampler2D(textures[push.from], samplers[push.wraps != 0u ? SMOOTH_REPEAT : SMOOTH_CLAMP]), uv, float(push.level)).rgb, vec3(push.limit));
}
void main() {
    uvec2 p = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(p, push.size))) return;
    vec2 one = 1.0 / vec2(push.size), uv = (vec2(p) + 0.5) * one;
    vec2 o = one * 0.5;
    // A tent over 4 by 4 pixels, so that small bright things don't flicker.
    vec3 sum = pick(uv) * 0.25;
    sum += (pick(uv + vec2(o.x, 0)) + pick(uv - vec2(o.x, 0)) + pick(uv + vec2(0, o.y)) + pick(uv - vec2(0, o.y))) * 0.125;
    sum += (pick(uv + o) + pick(uv - o) + pick(uv + vec2(o.x, -o.y)) + pick(uv + vec2(-o.x, o.y))) * 0.0625;
    if (push.grey > 0.0) sum = mix(sum, vec3(luminance(sum)), push.grey);
    imageStore(images[push.to], ivec2(p), vec4(sum, 1));
}
