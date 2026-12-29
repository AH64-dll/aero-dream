// What light arrives at places that rays met before, so that most rays needn't ask for the sun, lamps and probes again.
// A cell is a cube, bigger far from the eye, for surfaces that look the same way. Matches probes.rs.
// Who has to ask puts it on a list, and asked.comp.glsl asks for all of them: a program with two kinds of rays in it takes
// several times as long as two programs with one each.
const uint KNOWN = 1u << 17;
const float KNOWN_LONGEST = 24.0;

struct Ask {
    vec3 at;
    uint normal, face;  // see fold_way
    uint color;         // its root, and how much light a leaf lets through
    uint glow[2];
    uint slot;          // in Knowns, or KNOWN
    uint goal;          // a pixel of gathered light, or with IS_PROBE a ray of a probe
    uint way;           // folded direction for pixels, stable ray identity for probes
    uint key;
};
layout(buffer_reference, scalar) buffer Asks { uvec3 groups; uint count; uint pad[4]; Ask at[]; };
const uint IS_PROBE = 0x80000000u;

uint fold_way(vec3 v) { return packUnorm2x16(on_square(v)); }
vec3 unfold_way(uint v) { return from_square(unpackUnorm2x16(v)); }

uint known_age(Frame f, uint when) { return (f.number - (when >> 8)) & 0xffffffu; }

// Cache entries are immutable throughout tracing. All contenders for one
// cell read the same previous estimate. A permutation of their distinct
// destinations chooses one refresh independently of GPU execution order.
layout(buffer_reference, scalar) buffer Winners { uint at[]; };
Winners winners(Frame f) { return Winners(uint64_t(f.known) + uint64_t(32u*KNOWN)); }
uint priority_of(uint goal, uint frame) {
    // The odd multiplier is bijective mod 2^32. Zero is reserved for no winner.
    return (goal + 1u) * (stir(frame + 739u) | 1u);
}

uint known_slot(Frame f, ivec3 cell, uint kind, out uint key) {
    uint a = stir(uint(cell.x) * 73856093u ^ uint(cell.y) * 19349663u ^ uint(cell.z) * 83492791u ^ kind * 2654435761u);
    key = stir(uint(cell.x) + uint(cell.y) * 1597334677u + uint(cell.z) * 3812015801u + kind * 958689277u) | 1u;
    uint free_slot = KNOWN;
    for (uint i = 0u; i < 3u; ++i) {
        uint slot = (a + i) % KNOWN;
        Known old = f.known.at[slot];
        if (old.key == key) return slot;
        if (free_slot == KNOWN && (old.key == 0u || known_age(f,old.when) >= 120u)) free_slot = slot;
    }
    return free_slot;
}

// The mean of a cell: the colour of what lamps and the air send, and how much of the sun gets there.
vec4 known_at(Frame f, uint slot, out uint count) {
    count = 0u;
    if (slot >= KNOWN) return vec4(0);
    uint when = f.known.at[slot].when;
    count = when & 255u;
    if (known_age(f, when) > 60u) count = min(count, 3u);
    return vec4(unpackHalf2x16(f.known.at[slot].light[0]), unpackHalf2x16(f.known.at[slot].light[1]));
}

// The sun if nothing were in the way. Its angle is always exact. Leaves are lit through from behind.
vec3 open_sun(Frame f, vec3 at, vec3 normal, float waxy, out bool through) {
    float toward = dot(normal, f.sun);
    through = toward < 0.0 && waxy > 0.0;
    if (through) toward *= -waxy;
    if (toward <= 0.0 || f.sun.y <= -0.05) return vec3(0);
    return f.sun_color * (toward * smoothstep(-0.05, 0.02, f.sun.y) * cloud_shade(f, at) / PI);
}

// What light goes back along a ray from what it met, or false if that is on the list and comes later.
bool known_light(Frame f, Found p, vec3 way, uint goal, uint sample_id, inout uint seed, out vec3 light) {
    float away = distance(p.at, f.eye), waxy = p.waxy >= 0.5 ? 0.7 * p.waxy : 0.0;
    float level = floor(log2(max(away, 2.0))), size = exp2(level - 4.0);
    vec3 n = abs(p.normal), a, b;
    uint side = n.x > n.y && n.x > n.z ? 0u : n.y > n.z ? 1u : 2u;
    uint kind = uint(level) * 8u + side * 2u + (p.normal[side] < 0.0 ? 1u : 0u);
    // Neighbours are mixed by chance, so that nobody sees cubes.
    sides(p.face, a, b);
    vec3 where = p.at + (a * (chance(seed) - 0.5) + b * (chance(seed) - 0.5) + p.face * 0.25) * size;
    uint key;
    uint slot = known_slot(f, ivec3(floor(where / size)), kind, key), count;
    vec4 known = known_at(f, slot < KNOWN && f.known.at[slot].key == key ? slot : KNOWN, count);
    if (count < 4u || chance(seed) < 0.2) {
        Asks asks = Asks(f.asks);
        uint i = atomicAdd(asks.count, 1u);
        if (i < f.most_asks) {
            if (i % 64u == 0u) atomicAdd(asks.groups.x, 1u);
            if (slot < KNOWN) {
                Winners owners = winners(f);
                atomicMax(owners.at[slot], priority_of(sample_id, f.number));
            }
            asks.at[i] = Ask(p.at, fold_way(p.normal), fold_way(p.face), packUnorm4x8(vec4(sqrt(min(p.color, vec3(1))), waxy)),
                uint[2](packHalf2x16(min(p.glow.rg, vec2(6e4))), packHalf2x16(vec2(min(p.glow.b, 6e4), 0))), slot, goal, (goal & IS_PROBE) != 0u ? sample_id : fold_way(way), key);
            light = vec3(0);
            return false;
        }
    }
    bool through;
    // Rays see the matt part of metals too, since what they mirror isn't followed any further.
    light = p.glow + p.color * (open_sun(f, p.at, p.normal, waxy, through) * known.a + known.rgb);
    return true;
}
