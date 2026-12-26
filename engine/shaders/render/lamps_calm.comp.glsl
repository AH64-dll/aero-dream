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
    bool has_lamps = f.light_count != 0u;
    vec3 old_came = vec3(0), old_whole = vec3(0);
    float sum = 0.0, sun = texelFetch(textures[push.sun], pixel, 0).r, old_sun = 0.0, old_count = 0.0;
    if ((f.flags & FIRST_FRAME) == 0u && all(greaterThanEqual(base, ivec2(-1))) && all(lessThan(base, ivec2(f.size_before)))) {
        // Four neighbours at once: below left, below right, above right, above left.
        vec2 uv = vec2(base + 1) / vec2(textureSize(textures[push.old_came], 0));
        const ivec2 steps[4] = ivec2[4](ivec2(0, 1), ivec2(1, 1), ivec2(1, 0), ivec2(0, 0));
        vec4 fars = textureGather(sampler2D(textures[push.old_came], samplers[SHARP_CLAMP]), uv, 3);
        vec4 counts = textureGather(sampler2D(textures[push.old_whole], samplers[SHARP_CLAMP]), uv, 3);
        vec4 suns = textureGather(sampler2D(textures[push.old_sun], samplers[SHARP_CLAMP]), uv, 0);
        for (int i = 0; i < 4; i++) {
            ivec2 p = base + steps[i];
            if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, ivec2(f.size_before))) || abs(fars[i] - far) > 0.08 * far) continue;
            vec2 w2 = mix(1.0 - share, share, vec2(steps[i]));
            float w = w2.x * w2.y;
            if (has_lamps) {
                old_came += texelFetch(textures[push.old_came], p, 0).rgb * w;
                old_whole += texelFetch(textures[push.old_whole], p, 0).rgb * w;
            }
            old_sun += suns[i] * w;
            old_count += counts[i] * w;
            sum += w;
        }
    }
    float count = 0.0;
    if (sum > 0.05) {
        old_came /= sum;
        old_whole /= sum;
        old_sun /= sum;
        count = old_count / sum;
    }
    vec3 n = texelFetch(textures[f.normal], pixel, 0).xyz;
    // Fewer past frames, wider search.
    float radius = max(18.0 / (1.0 + count), 2.2) * clamp(f.size.y / 1080.0, 0.7, 2.0) + 0.8;
    float turned = dither(uvec2(pixel), f.number);
    float weights = 1.0;
    if (spare_near(f, pixel) != pixel) {
        // It has no rays in this frame. The next pixel's stand in where no others are found.
        weights = 1e-3;
        ivec2 next = min(spare_near(f, pixel), ivec2(f.size) - 1);
        came.rgb = texelFetch(textures[push.came], next, 0).rgb * weights;
        whole.rgb = texelFetch(textures[push.whole], next, 0).rgb * weights;
        sun = texelFetch(textures[push.sun], next, 0).r * weights;
    }
    // What has been seen often needs less help.
    uint looks = count > 8.0 ? 4u : 8u;
    for (uint i = 0u; i < looks; i++) {
        ivec2 p = spare_near(f, pixel + ivec2(round(disc(i, looks, turned) * radius)));
        if (any(lessThan(p, ivec2(0))) || any(greaterThanEqual(p, ivec2(f.size)))) continue;
        vec4 c = texelFetch(textures[push.came], p, 0);
        float facing = dot(texelFetch(textures[f.normal], p, 0).xyz, n);
        float w = exp(-abs(c.a - far) / (0.01 * far) * 0.7) * smoothstep(0.8, 0.98, facing);
        if (c.a <= 0.0 || w < 0.01) continue;
        if (has_lamps) {
            came.rgb += c.rgb * w;
            whole.rgb += texelFetch(textures[push.whole], p, 0).rgb * w;
        }
        sun += texelFetch(textures[push.sun], p, 0).r * w;
        weights += w;
    }
    // What is hardly known changes little.
    float knows = min(weights, 1.0);
    came.rgb /= weights;
    whole.rgb /= weights;
    sun /= weights;
    // Something moved: the past is worth less.
    float now_lit = luminance(came.rgb) / max(luminance(whole.rgb), 1e-6), was_lit = luminance(old_came) / max(luminance(old_whole), 1e-6);
    float change = max(abs(now_lit - was_lit), abs(sun - old_sun)) - 1.2 / sqrt(weights);
    if (change > 0.0) count *= 1.0 - clamp(change * 3.0, 0.0, 0.8);
    count = min(count, LONGEST - 1.0);
    float part = count < 1.0 ? 1.0 / (count + 1.0) : knows / (count + 1.0);
    imageStore(images[push.to_sun], pixel, vec4(mix(old_sun, sun, part)));
    imageStore(images[push.to_came], pixel, vec4(mix(old_came, came.rgb, part), far));
    imageStore(images[push.to_whole], pixel, vec4(mix(old_whole, whole.rgb, part), count + knows));
}
