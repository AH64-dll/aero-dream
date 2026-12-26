#version 460
// Lists the groups of 8 by 8 by 8 of the smoke's cells where any is, was or may come in this step. Most of a box is
// empty, and nobody has to go there.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 4, local_size_y = 4, local_size_z = 4) in;
layout(push_constant, scalar) uniform Push { Air air; uint pass; } push;

shared uint fastest;    // the bits of a speed: larger ones have larger bits
shared uint some;

void main() {
    Air a = push.air;
    if (push.pass == 0u) {
        // Before all others: an empty list, for the indirect dispatch.
        if (gl_LocalInvocationIndex == 0u) {
            a.busy.at[0] = 0u;
            a.busy.at[1] = a.busy.at[2] = 1u;
        }
        return;
    }
    ivec3 c = ivec3(gl_GlobalInvocationID), group = ivec3(gl_WorkGroupID), n = a.size >> 2;
    if (gl_LocalInvocationIndex == 0u) fastest = some = 0u;
    barrier();
    atomicMax(fastest, floatBitsToUint(length(texelFetch(texture_volumes[a.flow], c, 0).xyz)));
    if (a.dusty > 0.0) {
        vec3 falls = texelFetch(texture_volumes[a.wall], c, 0).xyz;
        if (dot(falls, falls) > 1.0) atomicOr(some, 1u);
    }
    barrier();
    float speed = uintBitsToFloat(fastest);
    // How many groups further what comes here may have been. Next to them the air may be faster.
    int far = clamp(int(ceil(speed * 1.6 * a.dt / (a.cell * 4.0) + 0.3)), 1, 4), wide = far * 2 + 1;
    for (int i = int(gl_LocalInvocationIndex); i < wide * wide * wide; i += 64) {
        ivec3 other = group + ivec3(i % wide, (i / wide) % wide, i / (wide * wide)) - far;
        if (any(lessThan(other, ivec3(0))) || any(greaterThanEqual(other, n))) continue;
        if (a.busy.at[a.busy_from + uint(air_group(a, other))] != 0u) { atomicOr(some, 1u); break; }
    }
    barrier();
    if (gl_LocalInvocationIndex != 0u) return;
    uint mine = uint(air_group(a, group)), block = air_block(a, c);
    bool is_listed = some != 0u || a.busy.at[a.busy_three + mine] != 0u || a.busy.at[a.busy_to + mine] != 0u
        || a.source_starts.at[block] != a.source_starts.at[block + 1u] || air_mist(a, a.corner.y + float(c.y) * a.cell) > 0.0
        // Fast air takes dust from the ground.
        || (a.dusty > 0.0 && speed > 2.0 && (group.y == 0 || texelFetch(texture_volumes[a.wall], ivec3(c.x + 2, max(c.y - 1, 0), c.z + 2), 0).a > 0.1
            || texelFetch(texture_volumes[a.wall], c + 2, 0).a > 0.1));
    if (is_listed) a.busy.at[4u + atomicAdd(a.busy.at[0], 1u)] = uint(group.x | group.y << 10 | group.z << 20);
}
