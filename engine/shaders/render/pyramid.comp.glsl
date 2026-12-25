#version 460
// Each pixel gets the farthest depth of the four below it.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { uint from; uint level; uint to; uvec2 size; } push;
void main() {
    uvec2 p = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(p, push.size))) return;
    // The first level comes from an image of any size, so it takes every pixel that it touches.
    ivec2 full = textureSize(textures[push.from], int(push.level));
    ivec2 a = ivec2(vec2(p) * vec2(full) / vec2(push.size));
    ivec2 b = ivec2(ceil(vec2(p + 1) * vec2(full) / vec2(push.size))) - 1;
    float farthest = 1.0;
    for (int y = a.y; y <= min(b.y, a.y + 3); y++)
        for (int x = a.x; x <= min(b.x, a.x + 3); x++)
            farthest = min(farthest, texelFetch(textures[push.from], clamp(ivec2(x, y), ivec2(0), full - 1), int(push.level)).r);
    imageStore(images[push.to], ivec2(p), vec4(farthest));
}
