// One of the 64 rays that refresh a probe. For probe_trace and probe_join. Matches probes.rs.
layout(local_size_x = 64) in;

layout(buffer_reference, scalar) buffer Picked { uvec3 groups; uint asked; uint every; uint pad[3]; uint at[]; };
// For each ray three 16-bit numbers for the light, and how far it went. Below 0 if it met something's back.
layout(buffer_reference, scalar) buffer Came { uvec2 at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Picked picked; Came came; } push;

const uint COUNT = 64u;

// Evenly around, turned differently each time.
vec3 probe_way(Frame f, uint number, uint ray) {
    uint turn_seed = stir(number ^ (f.number * 7919u));
    float z0 = chance(turn_seed) * 2.0 - 1.0, a0 = chance(turn_seed) * 2.0 * PI, spin = chance(turn_seed) * 2.0 * PI;
    vec3 pole = vec3(cos(a0) * sqrt(1.0 - z0 * z0), sin(a0) * sqrt(1.0 - z0 * z0), z0), east, north;
    sides(pole, east, north);
    float up = 1.0 - (2.0 * float(ray) + 1.0) / float(COUNT), turn = float(ray) * 2.39996323 + spin, wide = sqrt(1.0 - up * up);
    return normalize(east * cos(turn) * wide + north * sin(turn) * wide + pole * up);
}

ivec3 probe_cell(Frame f, uint number) {
    uint i = number % PROBE_COUNT;
    ivec3 corner = probe_corner(f, number / PROBE_COUNT), c = ivec3(i % 24u, (i / 24u) % 16u, i / 384u);
    return corner + around_grid(c - corner);
}
