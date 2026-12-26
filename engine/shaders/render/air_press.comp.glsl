#version 460
// Finds the pressure that keeps as much air going out of each cell as comes in. Blocks of 8 cells work on their own
// copies, so that one round here does what many over the whole box would. What spreads further is found by
// air_wide.comp on cells four times as large.
// First: what is out of balance, and one round. Second: what is still wrong, summed up for the large cells.
// Third: what the large cells found is added, and another round with blocks that lie across the first ones.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Air air; uint part; } push;

const int W = 10;               // a block and one cell around it
shared float press[1000];
shared float solid[1000];       // 1 in what is solid
shared vec4 wrong[512];         // in the second part also the open sides that lead out of a large cell: +x, +y, +z
shared vec4 closed[512];        // and -x, -y, -z, and to the outside of the box

int place(ivec3 c) { return c.x + 1 + W * (c.y + 1 + W * (c.z + 1)); }

void main() {
    Air a = push.air;
    uint part = push.part;
    ivec3 own = ivec3(gl_LocalInvocationID), first = ivec3(gl_WorkGroupID) * 8 - (part == 2u ? 4 : 0), c = first + own;
    uint i = gl_LocalInvocationIndex;
    for (uint k = i; k < 1000u; k += 512u) {
        ivec3 n = first + ivec3(k % 10u, (k / 10u) % 10u, k / 100u) - 1;
        float p = 0.0, s = 0.0;
        if (all(greaterThanEqual(n, ivec3(0))) && all(lessThan(n, a.size))) {
            s = texelFetch(texture_volumes[a.wall], n, 0).a > 0.5 ? 1.0 : 0.0;
            if (part != 0u) p = texelFetch(texture_volumes[a.press_too], n, 0).x;
            else if (a.is_new == 0u) p = texelFetch(texture_volumes[a.press], n, 0).x;
            if (part == 2u && s < 0.5) p += textureLod(AIR_VOLUME(a.wide), (vec3(n) + 0.5) / vec3(a.size), 0.0).x;
        }
        press[k] = p;
        solid[k] = s;
    }
    bool is_here = all(greaterThanEqual(c, ivec3(0))) && all(lessThan(c, a.size));
    float b = 0.0;
    const ivec2 e = ivec2(1, 0);
    const ivec3 ways[6] = ivec3[](e.xyy, -e.xyy, e.yxy, -e.yxy, e.yyx, -e.yyx);
    if (is_here && part == 0u) {
        vec4 v0 = texelFetch(texture_volumes[a.flow_too], c, 0);
        float sum = 0.0;
        for (int j = 0; j < 6; j++) {
            ivec3 n = c + ways[j];
            vec3 v = v0.xyz;
            if (all(greaterThanEqual(n, ivec3(0))) && all(lessThan(n, a.size))) {
                vec4 wall = texelFetch(texture_volumes[a.wall], n, 0);
                v = wall.a > 0.5 ? wall.xyz : texelFetch(texture_volumes[a.flow_too], n, 0).xyz;
            }
            sum += dot(v, vec3(ways[j]));
        }
        float more = 0.0;
        uint block = air_block(a, c);
        vec3 at = a.corner + (vec3(c) + 0.5) * a.cell;
        for (uint j = a.source_starts.at[block]; j < a.source_starts.at[block + 1u]; j++) {
            Source o = a.sources.at[a.source_list.at[j]];
            more += o.grows * (1.0 - smoothstep(0.6, 1.0, distance(at, o.at) / o.radius));
        }
        b = 0.5 * sum * a.cell - more * a.cell * a.cell;
    } else if (is_here) {
        b = texelFetch(texture_volumes[a.press_too], c, 0).y;
    }
    barrier();
    int me = place(own);
    bool is_air = is_here && solid[me] < 0.5;

    if (part == 1u) {
        vec3 up = vec3(0), down = vec3(0);
        float left = 0.0, outside = 0.0;
        if (is_air) {
            float sum = 0.0;
            for (int j = 0; j < 6; j++) {
                ivec3 n = c + ways[j];
                int at = place(own + ways[j]);
                float open = 1.0 - solid[at];
                sum += open * (press[at] - press[me]);
                bool is_in = all(greaterThanEqual(n, ivec3(0))) && all(lessThan(n, a.size));
                if (!is_in) outside += 1.0;
                else if ((n[j >> 1] >> 2) != (c[j >> 1] >> 2)) {
                    if ((j & 1) == 0) up[j >> 1] += open; else down[j >> 1] += open;
                }
            }
            left = b - sum;
        }
        wrong[i] = vec4(up, left);
        closed[i] = vec4(down, outside);
        barrier();
        // Eight large cells lie in a block.
        if (i < 8u) {
            ivec3 big = ivec3(i & 1u, (i >> 1) & 1u, i >> 2);
            vec4 ups = vec4(0), downs = vec4(0);
            for (int j = 0; j < 64; j++) {
                ivec3 n = big * 4 + ivec3(j & 3, (j >> 2) & 3, j >> 4);
                int at = n.x + 8 * (n.y + 8 * n.z);
                ups += wrong[at];
                downs += closed[at];
            }
            // From one large cell to the next it is four times as far.
            vec3 u = ups.xyz * 0.25, d = downs.xyz * 0.25;
            float all_ways = u.x + u.y + u.z + d.x + d.y + d.z + downs.w * 0.4;
            ivec3 to = (first >> 2) + big;
            imageStore(image_volumes[a.to_wide], to, vec4(0, ups.w, 0, 0));
            imageStore(image_volumes[a.to_ways], to, vec4(u, all_ways));
        }
        return;
    }

    for (int k = 0; k < 8; k++) {
        if (is_air && ((c.x + c.y + c.z) & 1) == (k & 1)) {
            float sum = 0.0;
            for (int j = 0; j < 6; j++) {
                int at = place(own + ways[j]);
                sum += mix(press[at], press[me], solid[at]);
            }
            press[me] = mix(press[me], (sum - b) / 6.0, 1.3);
        }
        barrier();
    }
    if (!is_here) return;
    if (part == 0u) imageStore(image_volumes[a.to_press_too], c, vec4(press[me], b, 0, 0));
    else imageStore(image_volumes[a.to_press], c, vec4(press[me], b, 0, 0));
}
