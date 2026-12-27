#version 460
// Chooses the probes to refresh: those that somebody asked for, the new ones first and the others in turns.
#include "render/frame.glsl"
#include "render/around.glsl"
layout(local_size_x = 64) in;

layout(buffer_reference, scalar) buffer Picked {
    uvec3 groups;   // for the indirect dispatch
    uint asked;     // how many are in use, counted for the next frame
    uint every;     // how many frames a turn takes now
    uint pad[3];
    uint at[];
};
layout(buffer_reference, scalar) buffer Asks { uvec3 groups; uint count; };
layout(push_constant, scalar) uniform Push { Frame frame; Picked picked; uint64_t came; uint most; uint pass; uint steady; } push;

void main() {
    Frame f = push.frame;
    if (push.pass == 0u) {
        // Before all others: how long a turn takes.
        if (gl_LocalInvocationIndex != 0u) return;
        push.picked.every = clamp((push.picked.asked + push.steady) / max(push.steady, 1u), 1u, 64u);
        push.picked.asked = 0u;
        push.picked.groups = uvec3(0, 1, 1);
        Asks(f.asks).groups = uvec3(0, 1, 1);
        Asks(f.asks).count = 0u;
        return;
    }
    uint number = gl_GlobalInvocationID.x;
    if (number >= PROBE_COUNT * 4u) return;
    uint grid = number / PROBE_COUNT, i = number % PROBE_COUNT;
    ivec3 c = ivec3(i % 24u, (i / 24u) % 16u, i / 384u);
    // The cell with this remainder that is inside the grid now.
    ivec3 corner = probe_corner(f, grid);
    ivec3 cell = corner + around_grid(c - corner);
    uint key = probe_key(cell);
    if (f.probes.at[number].key != key) {
        f.probes.at[number].key = key;
        f.probes.at[number].place = 0x00808080u;
        f.wanted.at[number] = 0u;
        return;
    }
    if (f.wanted.at[number] == 0u || f.number - f.wanted.at[number] > 90u) return;
    atomicAdd(push.picked.asked, 1u);
    uint count = f.probes.at[number].place >> 24;
    if (count >= 4u && (number * 7919u + f.number) % push.picked.every != 0u) return;
    uint slot = atomicAdd(push.picked.groups.x, 1u);
    if (slot < push.most) push.picked.at[slot] = number;
    else atomicMin(push.picked.groups.x, push.most);
}
