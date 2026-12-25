#version 460
// How the air turns around each cell, to give small swirls back what the grid takes from them.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Air air; } push;

vec3 flow(Air a, ivec3 c) { return texelFetch(texture_volumes[a.flow], clamp(c, ivec3(0), a.size - 1), 0).xyz; }

void main() {
    Air a = push.air;
    ivec3 c = ivec3(gl_GlobalInvocationID);
    if (any(greaterThanEqual(c, a.size))) return;
    const ivec2 e = ivec2(1, 0);
    vec3 dx = flow(a, c + e.xyy) - flow(a, c - e.xyy);
    vec3 dy = flow(a, c + e.yxy) - flow(a, c - e.yxy);
    vec3 dz = flow(a, c + e.yyx) - flow(a, c - e.yyx);
    vec3 turn = vec3(dy.z - dz.y, dz.x - dx.z, dx.y - dy.x) * (0.5 / a.cell);
    imageStore(image_volumes[a.to_turns], c, vec4(turn, length(turn)));
}
