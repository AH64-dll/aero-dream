#version 460
// Adds up the fog in front of each layer of its volume: light that it sends, and how much comes through it.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/fog.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; uint from; uvec3 size; } push;

void main() {
    Frame f = push.frame;
    ivec2 column = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(column, ivec2(push.size.xy)))) return;
    vec2 ndc = ((vec2(column) + 0.5) / vec2(push.size.xy) - f.jitter / f.size) * 2.0 - 1.0;
    vec4 clip = f.inverse_matrix * vec4(ndc, f.near, 1);
    vec3 ray = clip.xyz / clip.w - f.eye;   // for a metre of depth
    float metres = length(ray), last = 0.0;
    vec4 all = vec4(0, 0, 0, 1);
    for (int i = 0; i < int(push.size.z); i++) {
        float next = fog_depth(float(i + 1) / float(push.size.z));
        vec4 cell = texelFetch(texture_volumes[push.from], ivec3(column, i), 0);
        float stays = exp(-fog_sum(f, f.eye.y + ray.y * last, f.eye.y + ray.y * next, metres * (next - last)));
        all.rgb += all.a * (1.0 - stays) * cell.rgb;
        all.a *= stays;
        last = next;
        imageStore(image_volumes[push.to], ivec3(column, i), all);
    }
}
