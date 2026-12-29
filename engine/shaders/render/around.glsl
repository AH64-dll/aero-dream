// Light from everywhere at a point: from probes in the air, in four nested grids around the eye.
// Matches crates/aero-render/src/probes.rs.
const ivec3 PROBES = ivec3(24, 16, 24);
const uint PROBE_COUNT = 9216u;

// Floors and walls like to be at whole metres, where probes shouldn't be.
const vec3 PROBE_SHIFT = vec3(0.45, 0.4, 0.55);

float probe_gap(uint grid) { return float(1u << grid); }

// The first corner of each grid, in steps of its probes. It moves with the eye.
ivec3 probe_corner(Frame f, uint grid) { return ivec3(round(f.eye / probe_gap(grid) - PROBE_SHIFT)) - PROBES / 2; }

// The remainder, from 0, in whole numbers: dividing floats, some graphics chips get a little less than 1 from 24 / 24.
ivec3 around_grid(ivec3 cell) { return ivec3(uvec3(cell + PROBES * 65536) % uvec3(PROBES)); }

// Each place in the world keeps its number while the grid moves over it.
uint probe_number(uint grid, ivec3 cell) {
    ivec3 c = around_grid(cell);
    return grid * PROBE_COUNT + uint(c.x + (c.y + c.z * PROBES.y) * PROBES.x);
}
uint probe_key(ivec3 cell) {
    return uint(cell.x & 1023) | uint(cell.y & 1023) << 10 | uint(cell.z & 1023) << 20 | 0x40000000u;
}
vec3 probe_place(uint grid, ivec3 cell, uint place) {
    vec3 moved = vec3(ivec3(place & 255u, (place >> 8) & 255u, (place >> 16) & 255u) - 128) / 127.0;
    return (vec3(cell) + PROBE_SHIFT + moved * 0.45) * probe_gap(grid);
}

vec2 on_square(vec3 v) {
    v /= abs(v.x) + abs(v.y) + abs(v.z);
    vec2 s = vec2(v.x >= 0.0 ? 1.0 : -1.0, v.y >= 0.0 ? 1.0 : -1.0);
    vec2 e = v.z >= 0.0 ? v.xy : (1.0 - abs(v.yx)) * s;
    return e * 0.5 + 0.5;
}
vec3 from_square(vec2 e) {
    e = e * 2.0 - 1.0;
    vec3 v = vec3(e, 1.0 - abs(e.x) - abs(e.y));
    float t = max(-v.z, 0.0);
    v.x += v.x >= 0.0 ? -t : t;
    v.y += v.y >= 0.0 ? -t : t;
    return normalize(v);
}

// Each colour's mean and lean.
void probe_light(Probe p, out vec4 r, out vec4 g, out vec4 b) {
    r = vec4(unpackHalf2x16(p.light[0]), unpackHalf2x16(p.light[1]));
    g = vec4(unpackHalf2x16(p.light[2]), unpackHalf2x16(p.light[3]));
    b = vec4(unpackHalf2x16(p.light[4]), unpackHalf2x16(p.light[5]));
}

// Light that arrives at a matt surface, over PI, from the mean and lean of light around it.
// Guesses the next finer part from those two, which brings back most of the contrast.
vec3 arrives(vec4 r, vec4 g, vec4 b, vec3 n) {
    vec3 lean = vec3(dot(vec3(r.y, g.y, b.y), vec3(0.2126, 0.7152, 0.0722)), dot(vec3(r.z, g.z, b.z), vec3(0.2126, 0.7152, 0.0722)),
        dot(vec3(r.w, g.w, b.w), vec3(0.2126, 0.7152, 0.0722)));
    vec3 axis = dot(lean, lean) > 1e-12 ? normalize(lean) : vec3(0, 1, 0);
    vec3 mean = vec3(r.x, g.x, b.x);
    vec3 toward = vec3(dot(r.yzw, n), dot(g.yzw, n), dot(b.yzw, n));
    vec3 part = clamp(abs(vec3(dot(r.yzw, axis), dot(g.yzw, axis), dot(b.yzw, axis))) / max(mean, vec3(1e-6)), vec3(0), vec3(1.7));
    vec3 fine = mean * (0.08 * part + 0.6 * part * part);
    float z = dot(axis, n);
    // 0.282, 0.488 and 0.315 are the sizes of the three bands, and 1, 2/3 and 1/4 what a matt surface keeps.
    vec3 all = mean * 0.282095 + toward * (0.488603 * 2.0 / 3.0) + fine * (0.315392 * 0.25 * (3.0 * z * z - 1.0));
    return max(all, vec3(0));
}

// How far things are from a probe in some direction, and the square of that: mixed from the four nearest directions.
vec2 probe_span(Frame f, uint number, vec3 way) {
    vec2 square = on_square(way) * 8.0 - 0.5;
    ivec2 base = ivec2(floor(square));
    vec2 share = square - vec2(base), sum = vec2(0);
    for (int i = 0; i < 4; i++) {
        ivec2 step = ivec2(i & 1, i >> 1), t = base + step;
        // Past its edge, the unfolded square goes on at the mirrored place.
        if (t.x < 0 || t.x > 7) t = ivec2(clamp(t.x, 0, 7), 7 - t.y);
        if (t.y < 0 || t.y > 7) t = ivec2(7 - t.x, clamp(t.y, 0, 7));
        vec2 w = mix(1.0 - share, share, vec2(step));
        sum += unpackHalf2x16(f.spans.at[number * 64u + uint(t.x + t.y * 8)]) * (w.x * w.y);
    }
    return sum;
}

// The mean and lean of each colour, and how much is known, from 0.
struct Around { vec4 r, g, b; float known; };

// What one of the eight probes around a point says, times how much it counts, which is `known`.
Around around_one(Frame f, uint grid, uint i, vec3 at, vec3 n, vec3 lifted, bool asks) {
    float gap = probe_gap(grid);
    vec3 where = lifted / gap - PROBE_SHIFT;
    ivec3 base = ivec3(floor(where)), step = ivec3(i & 1u, (i >> 1) & 1u, (i >> 2) & 1u), cell = base + step;
    vec3 share = where - vec3(base);
    uint number = probe_number(grid, cell);
    if (asks) atomicExchange(f.wanted.at[number], f.number);
    Probe p = f.probes.at[number];
    if (p.key != probe_key(cell) || (p.place >> 24) == 0u || (p.place >> 24) == 255u) return Around(vec4(0), vec4(0), vec4(0), 0.0);
    vec3 from = probe_place(grid, cell, p.place), three = mix(1.0 - share, share, vec3(step));
    // Those behind the surface count little.
    float facing = dot(normalize(from - at), n) * 0.5 + 0.5, w = facing * facing + 0.1;
    // Those that can't see this point, as far as they know, count nothing.
    vec3 off = lifted - from;
    float far = length(off);
    vec2 known = probe_span(f, number, off / max(far, 1e-4));
    // In corners, what is near the direction is nearer than the corner itself.
    float over = far * 0.88 - known.x - 0.05 * gap;
    if (over > 0.0) {
        float vary = abs(known.y - known.x * known.x) + 0.0004 * gap * gap;
        float seen = vary / (vary + over * over);
        w *= max(seen * seen * seen, 0.0);
    }
    w = max(w, 1e-6);
    // Nearly nothing becomes nothing, but smoothly.
    if (w < 0.2) w *= w * w * 25.0;
    w *= max(three.x * three.y * three.z, 0.001);
    vec4 r, g, b;
    probe_light(p, r, g, b);
    return Around(r * w, g * w, b * w, w);
}

Around around_sum(Around all, Around one) { return Around(all.r + one.r, all.g + one.g, all.b + one.b, all.known + one.known); }
Around around_mean(Around sum) {
    if (sum.known <= 1e-20) return Around(vec4(0), vec4(0), vec4(0), 0.0);
    return Around(sum.r / sum.known, sum.g / sum.known, sum.b / sum.known, clamp(sum.known * 100.0, 1e-4, 1.0));
}

// Light around a point from one grid.
Around around_in(Frame f, uint grid, vec3 at, vec3 n, vec3 lifted, bool asks) {
    Around sum = Around(vec4(0), vec4(0), vec4(0), 0.0);
    for (uint i = 0u; i < 8u; i++) sum = around_sum(sum, around_one(f, grid, i, at, n, lifted, asks));
    return around_mean(sum);
}

// How many of its probes' steps a point is inside of a grid, and where around it light is looked for.
float around_inside(Frame f, uint grid, vec3 at, vec3 n, vec3 v, out vec3 lifted) {
    float gap = probe_gap(grid);
    lifted = at + (n * 0.25 + v * 0.1) * gap * (grid == 0u ? 1.0 : 0.7);
    vec3 where = lifted / gap - PROBE_SHIFT, corner = vec3(probe_corner(f, grid));
    vec3 inside = min(where - corner, corner + vec3(PROBES - 1) - where);
    return min(inside.x, min(inside.y, inside.z));
}

// Light around a point of a surface from everywhere but lamps and the sun. Ask `arrives` how much comes from where.
Around around(Frame f, vec3 at, vec3 n, vec3 v, bool asks, float turned) {
    Around all = Around(vec4(0), vec4(0), vec4(0), 0.0);
    if (f.rays == 0ul) return all;
    for (uint grid = 0u; grid < 4u; grid++) {
        vec3 lifted;
        float edge = around_inside(f, grid, at, n, v, lifted);
        // The last steps of a grid mix with the next.
        if (edge < 0.5 + 2.0 * turned) continue;
        Around one = around_in(f, grid, at, n, lifted, asks);
        float part = one.known * (1.0 - all.known);
        all.r += one.r * part; all.g += one.g * part; all.b += one.b * part;
        all.known += part;
        if (all.known > 0.98) break;
    }
    // Better a guess from probes that hardly see this place than the open sky.
    if (all.known > 0.0) all = Around(all.r / all.known, all.g / all.known, all.b / all.known, 1.0);
    return all;
}
