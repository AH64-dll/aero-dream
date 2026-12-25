#version 460
// Takes the noise out of the lamps' light: joins each pixel with its past and, as long as that is short, with
// neighbours on the same surface.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push {
    Frame frame;
    uint came, whole;           // of this frame
    uint old_came, old_whole;   // joined ones of the last frame
    uint to_came, to_whole;
    uint sun, old_sun, to_sun;
} push;

const float LONGEST = 20.0;

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    vec4 came = texelFetch(textures[push.came], pixel, 0), whole = texelFetch(textures[push.whole], pixel, 0);
    float far = came.a;
    if (far <= 0.0) {
        imageStore(images[push.to_came], pixel, vec4(0));
        imageStore(images[push.to_whole], pixel, vec4(0));
        imageStore(images[push.to_sun], pixel, vec4(1));
        return;
    }
    // What this pixel was.
    vec2 motion = texelFetch(textures[f.motion], pixel, 0).xy;
    vec2 at = ((vec2(pixel) + 0.5) / f.size - motion) * f.size_before - 0.5;
    ivec2 base = ivec2(floor(at));
    vec2 share = at - vec2(base);
    vec4 old_came = vec4(0), old_whole = vec4(0);
    float sum = 0.0, sun = texelFetch(textures[push.sun], pixel, 0).r, old_sun = 0.0;
    if ((f.flags & FIRST_FRAME) == 0u) {
        for (int i = 0; i < 4; i++) {
            ivec2 step = ivec2(i & 1, i >> 1), p = base + step;
            if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, ivec2(f.size_before)))) continue;
            vec4 c = texelFetch(textures[push.old_came], p, 0);
            if (abs(c.a - far) > 0.08 * far) continue;
            vec2 w2 = mix(1.0 - share, share, vec2(step));
            float w = w2.x * w2.y;
            old_came += c * w;
            old_whole += texelFetch(textures[push.old_whole], p, 0) * w;
            old_sun += texelFetch(textures[push.old_sun], p, 0).r * w;
            sum += w;
        }
    }
    float count = 0.0;
    if (sum > 0.05) {
        old_came /= sum;
        old_whole /= sum;
        old_sun /= sum;
        count = old_whole.a;
    }
    vec3 n = texelFetch(textures[f.normal], pixel, 0).xyz;
    // Fewer past frames, wider search.
    float radius = max(18.0 / (1.0 + count), 2.2) * clamp(f.size.y / 1080.0, 0.7, 2.0) + 0.8;
    float turned = dither(uvec2(pixel), f.number);
    float weights = 1.0;
    for (uint i = 0u; i < 8u; i++) {
        ivec2 p = pixel + ivec2(round(disc(i, 8u, turned) * radius));
        if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, ivec2(f.size)))) continue;
        vec4 c = texelFetch(textures[push.came], p, 0);
        float facing = dot(texelFetch(textures[f.normal], p, 0).xyz, n);
        float w = exp(-abs(c.a - far) / (0.01 * far) * 0.7) * smoothstep(0.8, 0.98, facing);
        if (c.a <= 0.0 || w < 0.01) continue;
        if (f.light_count != 0u) {
            came.rgb += c.rgb * w;
            whole.rgb += texelFetch(textures[push.whole], p, 0).rgb * w;
        }
        sun += texelFetch(textures[push.sun], p, 0).r * w;
        weights += w;
    }
    came.rgb /= weights;
    whole.rgb /= weights;
    sun /= weights;
    // Something moved: the past is worth less.
    float now_lit = luminance(came.rgb) / max(luminance(whole.rgb), 1e-6), was_lit = luminance(old_came.rgb) / max(luminance(old_whole.rgb), 1e-6);
    float change = max(abs(now_lit - was_lit), abs(sun - old_sun)) - 1.2 / sqrt(weights);
    if (change > 0.0) count *= 1.0 - clamp(change * 3.0, 0.0, 0.8);
    count = min(count, LONGEST - 1.0);
    float part = 1.0 / (count + 1.0);
    imageStore(images[push.to_sun], pixel, vec4(mix(old_sun, sun, part)));
    imageStore(images[push.to_came], pixel, vec4(mix(old_came.rgb, came.rgb, part), far));
    imageStore(images[push.to_whole], pixel, vec4(mix(old_whole.rgb, whole.rgb, part), count + 1.0));
}
