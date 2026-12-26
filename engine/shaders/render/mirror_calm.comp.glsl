#version 460
// Takes the noise out of mirrored light. What a mirror shows moves like a thing behind it, not like its surface.
#include "render/frame.glsl"
#include "render/mirror.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint came, old, old_far, to; } push;


void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    vec4 came = texelFetch(textures[push.came], pixel, 0), normal_rough = texelFetch(textures[f.normal], pixel, 0);
    float rough = outer_rough(rich_at(f, pixel), normal_rough.w);
    if (came.a < 0.0) came = texelFetch(textures[push.came], picked_of(f, pixel), 0);
    if (came.a <= 0.0) {
        imageStore(images[push.to], pixel, vec4(0));
        return;
    }
    vec3 n = normal_rough.xyz;
    vec4 clip = f.inverse_matrix * vec4((vec2(pixel) + 0.5) / f.size * 2.0 - 1.0, texelFetch(textures[f.depth], pixel, 0).r, 1);
    vec3 at = clip.xyz / clip.w;
    bool is_shared = mirror_shared(f, pixel, rough, dot(normalize(f.eye - at), n));
    float eye = eye_now(f);
    // Rougher surfaces show wider parts of what is far, so their neighbours know the same.
    float radius = rough < 0.08 ? 0.0 : clamp(rough * rough * 220.0 * came.a / (came.a + 2.0), 1.0, 26.0) * clamp(f.size.y / 1080.0, 0.7, 2.0);
    if (rough > MIRROR_SHARED) radius = max(radius, 3.0);
    float turned = dither(uvec2(pixel), f.number + 5u), weights = 1.0, nearest = came.a;
    vec3 sum = calm(came.rgb, eye), mean = sum, square = sum * sum;
    for (uint i = 0u; i < 10u; i++) {
        // Even a perfect mirror looks around, to know which colours are possible here.
        vec2 off = disc(i, 10u, turned) * max(radius, is_shared ? 3.0 : 1.5);
        ivec2 p = clamp(pixel + ivec2(round(off)), ivec2(0), ivec2(f.size) - 1);
        if (is_shared) p = picked_of(f, p);
        vec4 c = texelFetch(textures[push.came], p, 0), other = texelFetch(textures[f.normal], p, 0);
        if (c.a <= 0.0) continue;
        float w = pow(max(dot(other.xyz, n), 0.0), 8.0 / max(rough * rough, 0.004)) * exp(-abs(other.w - normal_rough.w) * 20.0);
        if (radius == 0.0) w *= 0.02;
        vec3 one = calm(c.rgb, eye);
        sum += one * w;
        weights += w;
        mean += one;
        square += one * one;
    }
    sum /= weights;
    mean /= 11.0;
    vec3 spread = sqrt(max(square / 11.0 - mean * mean, vec3(0)));

    vec2 uv = (vec2(pixel) + 0.5) / f.size;
    vec2 before = uv - texelFetch(textures[f.motion], pixel, 0).xy;
    if (rough < 0.25 && f.flat_height == 0.0) {
        // Flat mirrors move with what they show, rough and round ones more with themselves.
        vec3 behind = at + normalize(at - f.eye) * came.a * (1.0 - rough * 4.0);
        vec4 old = f.steady_before * vec4(behind, 1), now = f.steady * vec4(behind, 1);
        if (old.w > 0.0) before = uv - (now.xy / now.w - old.xy / old.w) * 0.5;
    }
    float count = 0.0;
    vec3 result = sum;
    if ((f.flags & FIRST_FRAME) == 0u && all(greaterThan(before, vec2(0))) && all(lessThan(before, vec2(1)))) {
        vec4 old = look_level(push.old, SMOOTH_CLAMP, min(before * f.size_before, f.size_before - 0.5) / vec2(textureSize(textures[push.old], 0)), 0.0);
        float far = texelFetch(textures[push.old_far], ivec2(before * f.size_before), 0).a, mine = 1.0 / texelFetch(textures[f.depth], pixel, 0).r;
        if (old.a > 0.5 && abs(far - mine) < 0.1 * mine) {
            vec3 room = spread * mix(1.2, 2.5, clamp(rough * 3.0, 0.0, 1.0)) + 0.004;
            vec3 there = calm(old.rgb, eye), held = clamp(there, mean - room, mean + room);
            count = min(old.a, mix(8.0, 32.0, clamp(rough * 4.0, 0.0, 1.0)));
            if (distance(held, there) > 0.1) count = min(count, 6.0);
            result = mix(held, sum, 1.0 / (count + 1.0));
        }
    }
    imageStore(images[push.to], pixel, vec4(excite(clamp(result, vec3(0), vec3(0.9999)), eye), count + 1.0));
}
