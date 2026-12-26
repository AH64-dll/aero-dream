#version 460
// Puts what was seen through glass on the picture. Frosted glass has one path for each pixel, which its neighbours share.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint seen; uint to; } push;

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    uint owner = texelFetch(texture_ids[f.visible], pixel, 0).x;
    if (owner == 0u) return;
    Material m = f.materials.at[f.instances.at[owner - 1u].material];
    if (m.clear <= 0.0) return;
    vec4 mine = texelFetch(textures[push.seen], pixel, 0), normal_rough = texelFetch(textures[f.normal], pixel, 0);
    vec3 seen = mine.rgb;
    if (normal_rough.w > 0.08) {
        float eye = eye_now(f), weights = 1.0, turned = dither(uvec2(pixel), f.number + 9u);
        float radius = 1.5 + 6.0 * smoothstep(0.08, 0.4, normal_rough.w) * clamp(f.size.y / 1080.0, 0.5, 2.0);
        vec3 sum = calm(seen, eye);
        for (uint i = 0u; i < 12u; i++) {
            ivec2 p = clamp(pixel + ivec2(round(disc(i, 12u, turned) * radius)), ivec2(0), ivec2(f.size) - 1);
            if (texelFetch(texture_ids[f.visible], p, 0).x != owner) continue;
            float w = pow(max(dot(texelFetch(textures[f.normal], p, 0).xyz, normal_rough.xyz), 0.0), 32.0);
            sum += calm(texelFetch(textures[push.seen], p, 0).rgb, eye) * w;
            weights += w;
        }
        seen = excite(min(sum / weights, vec3(0.9999)), eye);
    }
    vec4 was = imageLoad(images[push.to], pixel);
    // In `a` is how much of it this glass lets out here.
    imageStore(images[push.to], pixel, vec4(min(was.rgb + seen * mine.a, vec3(6e4)), was.a));
}
