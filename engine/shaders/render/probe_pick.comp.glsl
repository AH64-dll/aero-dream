#version 460
#define AERO_ORDERED_PROBES 1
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

// Scratch uses the ray results buffer before tracing starts. Each group
// owns two 32-bit masks, one count and one exclusive starting offset.
layout(buffer_reference, scalar) buffer Scratch { uint at[]; };
shared uint masks[2];
shared uint totals[64];
const uint blocks = PROBE_COUNT * 4u / 64u;
const uint stride = blocks / 64u;

bool accepts(Frame f, uint number) {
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
        return false;
    }
    if (f.wanted.at[number] == 0u || f.number - f.wanted.at[number] > 90u) return false;
    atomicAdd(push.picked.asked, 1u);
    uint count = f.probes.at[number].place >> 24;
    if (count >= 4u && (number * 7919u + f.number) % push.picked.every != 0u) return false;
    return true;
}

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
    uint lane = gl_LocalInvocationIndex, group = gl_WorkGroupID.x;
    Scratch work = Scratch(push.came);
    // Rotate the traversal and scatter adjacent cells. Each probe has
    // exactly one owner because 7919 and the grid length are coprime.
    uint number = (gl_GlobalInvocationID.x * 7919u + (f.number % (PROBE_COUNT * 4u)) * 2377u) % (PROBE_COUNT * 4u);
    if (push.pass == 1u) {
        // Commit the last frame's winning sample. No concurrent reader can
        // observe a partially updated colour, key or sample count.
        const uint cells = 1u << 17;
        for (uint i = gl_GlobalInvocationID.x; i < cells; i += PROBE_COUNT * 4u) {
            Scratch winners = Scratch(uint64_t(f.known) + uint64_t(32u*cells));
            if (winners.at[i] != 0u) f.known.at[i] = f.known.at[cells+i];
            winners.at[i] = 0u;
        }
        if (lane < 2u) masks[lane] = 0u;
        barrier();
        if (accepts(f, number)) atomicOr(masks[lane / 32u], 1u << (lane % 32u));
        barrier();
        if (lane < 2u) work.at[group * 4u + lane] = masks[lane];
        if (lane == 0u) work.at[group * 4u + 2u] = uint(bitCount(masks[0]) + bitCount(masks[1]));
        return;
    }
    if (push.pass == 2u) {
        uint base = lane * stride, local = 0u;
        for (uint j = 0u; j < stride; ++j) local += work.at[(base+j)*4u+2u];
        totals[lane] = local;
        barrier();
        uint offset = 0u;
        for (uint i = 0u; i < lane; ++i) offset += totals[i];
        for (uint j = 0u; j < stride; ++j) {
            work.at[(base+j)*4u+3u] = offset;
            offset += work.at[(base+j)*4u+2u];
        }
        if (lane == 63u) push.picked.groups.x = min(push.most,offset);
        return;
    }
    uint mask = work.at[group*4u + lane/32u], bit = 1u << (lane % 32u);
    if ((mask & bit) == 0u) return;
    uint slot = work.at[group*4u+3u] + uint(bitCount(mask & (bit-1u)));
    if (lane >= 32u) slot += uint(bitCount(work.at[group*4u]));
    if (slot < push.most) push.picked.at[slot] = number;
}
