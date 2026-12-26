#version 460
// Pressure that reaches far, on cells four times as large. Every second one in each round.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 4, local_size_y = 4, local_size_z = 4) in;
layout(push_constant, scalar) uniform Push { Air air; uint odd; } push;

void main() {
    Air a = push.air;
    ivec3 c = ivec3(gl_GlobalInvocationID), size = a.size >> 2;
    if (any(greaterThanEqual(c, size)) || ((c.x + c.y + c.z) & 1) != int(push.odd)) return;
    vec4 ways = texelFetch(texture_volumes[a.ways], c, 0);
    if (ways.w < 1e-3) return;
    vec2 own = imageLoad(image_volumes[a.to_wide], c).xy;
    float sum = -own.y;
    for (int i = 0; i < 3; i++) {
        ivec3 e = ivec3(0);
        e[i] = 1;
        if (c[i] + 1 < size[i]) sum += ways[i] * imageLoad(image_volumes[a.to_wide], c + e).x;
        if (c[i] > 0) sum += texelFetch(texture_volumes[a.ways], c - e, 0)[i] * imageLoad(image_volumes[a.to_wide], c - e).x;
    }
    imageStore(image_volumes[a.to_wide], c, vec4(mix(own.x, sum / ways.w, 1.6), own.y, 0, 0));
}
