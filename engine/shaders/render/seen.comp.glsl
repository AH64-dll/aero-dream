#version 460
// Counts the pixels that each thing has on the screen, for agents that play.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
struct Sight { uint pixels; uint x; uint y; uint pad; };
layout(buffer_reference, scalar) buffer Sights { Sight at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Sights sights; } push;
void main() {
    // Every second pixel each way is enough.
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy) * 2;
    if (any(greaterThanEqual(pixel, ivec2(push.frame.size)))) return;
    uint owner = texelFetch(texture_ids[push.frame.visible], pixel, 0).x;
    if (owner == 0u) return;
    // In steps of 16 pixels, so that sums fit even if one thing fills a large screen.
    atomicAdd(push.sights.at[owner - 1u].pixels, 1);
    atomicAdd(push.sights.at[owner - 1u].x, uint(pixel.x + 8) / 16u);
    atomicAdd(push.sights.at[owner - 1u].y, uint(pixel.y + 8) / 16u);
}
