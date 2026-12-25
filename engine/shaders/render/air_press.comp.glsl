#version 460
// Finds the pressure that keeps as much air going out of each cell as comes in. Every second cell in each round.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Air air; uint odd; uint round; } push;

void main() {
    Air a = push.air;
    ivec3 c = ivec3(gl_GlobalInvocationID);
    if (any(greaterThanEqual(c, a.size))) return;
    const ivec2 e = ivec2(1, 0);
    const ivec3 ways[6] = ivec3[](e.xyy, -e.xyy, e.yxy, -e.yxy, e.yyx, -e.yyx);
    if (push.round == 0u) {
        // First what is out of balance.
        float sum = 0.0;
        vec4 own = texelFetch(texture_volumes[a.flow_too], c, 0);
        for (int i = 0; i < 6; i++) {
            ivec3 n = c + ways[i];
            vec3 v = own.xyz;
            if (all(greaterThanEqual(n, ivec3(0))) && all(lessThan(n, a.size))) {
                vec4 wall = texelFetch(texture_volumes[a.wall], n, 0);
                v = wall.a > 0.5 ? wall.xyz : texelFetch(texture_volumes[a.flow_too], n, 0).xyz;
            }
            sum += dot(v, vec3(ways[i]));
        }
        float more = 0.0;
        uint block = air_block(a, c);
        vec3 at = a.corner + (vec3(c) + 0.5) * a.cell;
        for (uint i = a.source_starts.at[block]; i < a.source_starts.at[block + 1u]; i++) {
            Source o = a.sources.at[a.source_list.at[i]];
            more += o.grows * (1.0 - smoothstep(0.6, 1.0, distance(at, o.at) / o.radius));
        }
        float old = a.is_new != 0u ? 0.0 : texelFetch(texture_volumes[a.press], c, 0).x * 0.8;
        imageStore(image_volumes[a.to_press], c, vec4(old, 0.5 * sum * a.cell - more * a.cell * a.cell, 0, 0));
        return;
    }
    if (((c.x + c.y + c.z) & 1) != int(push.odd)) return;
    if (texelFetch(texture_volumes[a.wall], c, 0).a > 0.5) return;
    vec2 own = imageLoad(image_volumes[a.to_press], c).xy;
    float sum = 0.0;
    for (int i = 0; i < 6; i++) {
        ivec3 n = c + ways[i];
        // Outside of the box nothing holds the air.
        if (any(lessThan(n, ivec3(0))) || any(greaterThanEqual(n, a.size))) continue;
        sum += texelFetch(texture_volumes[a.wall], n, 0).a > 0.5 ? own.x : imageLoad(image_volumes[a.to_press], n).x;
    }
    float next = mix(own.x, (sum - own.y) / 6.0, 1.7);
    imageStore(image_volumes[a.to_press], c, vec4(next, own.y, 0, 0));
}
