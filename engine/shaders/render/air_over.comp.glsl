#version 460
// Puts smoke in front of everything.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint seen; uint to; } push;

float away(Frame f, float depth) {
    vec4 clip = f.inverse_matrix * vec4(0, 0, max(depth, 1e-7), 1);
    return distance(clip.xyz / clip.w, f.eye);
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    ivec2 shift = ivec2(f.number & 1u, (f.number >> 1) & 1u), end = (ivec2(f.size) + 1) / 2 - 1;
    vec2 where = (vec2(pixel) - vec2(shift)) * 0.5;
    ivec2 base = ivec2(floor(where));
    vec2 share = where - vec2(base);
    float own = away(f, texelFetch(textures[f.depth], pixel, 0).r), sum = 0.0;
    vec4 air = vec4(0);
    for (int i = 0; i < 4; i++) {
        ivec2 e = ivec2(i & 1, i >> 1), p = clamp(base + e, ivec2(0), end);
        float other = away(f, texelFetch(textures[f.depth], min(p * 2 + shift, ivec2(f.size) - 1), 0).r);
        vec2 w2 = mix(1.0 - share, share, vec2(e));
        float w = (w2.x * w2.y + 0.01) / (0.02 + abs(other - own) / min(other, own));
        air += texelFetch(textures[push.seen], p, 0) * w;
        sum += w;
    }
    air /= sum;
    vec4 behind = imageLoad(images[push.to], pixel);
    imageStore(images[push.to], pixel, vec4(min(behind.rgb * air.a + air.rgb, vec3(6e4)), behind.a));
}
