#version 460
// Lists the pixels that follow what they mirror, so that all lanes of the tracing pass have a ray.
#include "render/frame.glsl"
#include "render/mirror.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; Picked picked; uint to; uint pass; } push;

void main() {
    Frame f = push.frame;
    if (push.pass == 0u) {
        if (gl_LocalInvocationIndex != 0u) return;
        pick_none(push.picked);
        return;
    }
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    vec4 normal_rough = texelFetch(textures[f.normal], pixel, 0);
    float rough = outer_rough(rich_at(f, pixel), normal_rough.w);
    if (depth <= 0.0 || rough > MIRROR_END) {
        imageStore(images[push.to], pixel, vec4(0));
        return;
    }
    vec2 ndc = (vec2(pixel) + 0.5) / f.size * 2.0 - 1.0;
    vec4 clip = f.inverse_matrix * vec4(ndc, depth, 1);
    vec3 at = clip.xyz / clip.w, v = normalize(f.eye - at), n = normal_rough.xyz;
    if (f.flat_height > 0.0) {
        vec4 behind = f.inverse_matrix * vec4(ndc, depth + 0.1, 1);
        v = normalize(behind.xyz / behind.w - at);
    }
    ivec2 picked = picked_of(f, pixel);
    if (picked != pixel && mirror_shared(f, pixel, rough, dot(v, n))) {
        // Only if that one is on the same surface.
        vec4 other = texelFetch(textures[f.normal], picked, 0);
        float other_rough = outer_rough(rich_at(f, picked), other.w), other_depth = texelFetch(textures[f.depth], picked, 0).r;
        if (abs(other_rough - rough) < 0.05 && other_rough <= MIRROR_END && dot(other.xyz, n) > 0.95 && abs(other_depth - depth) < 0.03 * depth) {
            imageStore(images[push.to], pixel, vec4(0, 0, 0, -1));
            return;
        }
    }
    pick(push.picked, pixel);
}
