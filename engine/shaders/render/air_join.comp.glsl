#version 460
// Lets the pressure push the air.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Air air; } push;

void main() {
    Air a = push.air;
    ivec3 c = ivec3(gl_GlobalInvocationID);
    if (any(greaterThanEqual(c, a.size))) return;
    vec4 wall = texelFetch(texture_volumes[a.wall], c, 0);
    vec3 v = texelFetch(texture_volumes[a.flow_too], c, 0).xyz;
    float own = texelFetch(texture_volumes[a.press], c, 0).x;
    vec3 push_by = vec3(0), least = vec3(-1e9), most = vec3(1e9);
    for (int i = 0; i < 3; i++) {
        for (int side = -1; side <= 1; side += 2) {
            ivec3 n = c;
            n[i] += side;
            float p = 0.0;
            if (n[i] >= 0 && n[i] < a.size[i]) {
                vec4 beside = texelFetch(texture_volumes[a.wall], n, 0);
                if (beside.a > 0.5) {
                    p = own;
                    // Nothing flows into what is solid.
                    if (side < 0) least[i] = beside[i]; else most[i] = beside[i];
                } else {
                    p = texelFetch(texture_volumes[a.press], n, 0).x;
                }
            }
            push_by[i] += p * float(side);
        }
    }
    v -= push_by * (0.5 / a.cell);
    v = max(min(v, most), least);
    if (wall.a > 0.5) v = wall.xyz;
    imageStore(image_volumes[a.to_flow], c, vec4(v, 0));
}
