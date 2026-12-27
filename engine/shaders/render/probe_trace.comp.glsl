#version 460
// Refreshes one probe with 64 rays: what light comes from where, and how far away things are.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#define SOLID 4u
#include "render/trace.glsl"
layout(local_size_x = 64) in;

layout(buffer_reference, scalar) buffer Picked { uvec3 groups; uint asked; uint every; uint pad[3]; uint at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Picked picked; } push;

const uint COUNT = 64u;
const uint DEAD = 255u;
shared vec3 came[COUNT];
shared vec4 ways[COUNT];     // direction, and distance. Below 0 if the ray met something's back

vec4 joined(vec4 old, vec4 new, float part) { return min(mix(old, new, part), vec4(6e4)); }

void main() {
    Frame f = push.frame;
    uint number = push.picked.at[gl_WorkGroupID.x], me = gl_LocalInvocationIndex;
    uint grid = number / PROBE_COUNT, i = number % PROBE_COUNT;
    float gap = probe_gap(grid);
    ivec3 corner = probe_corner(f, grid), c = ivec3(i % 24u, (i / 24u) % 16u, i / 384u);
    ivec3 cell = corner + around_grid(c - corner);
    Probe old = f.probes.at[number];
    vec3 from = probe_place(grid, cell, old.place);
    uint seed = stir(number * 64u + me) ^ stir(f.number * 9781u);

    // Evenly around, turned differently each time.
    uint turn_seed = stir(number ^ (f.number * 7919u));
    float z0 = chance(turn_seed) * 2.0 - 1.0, a0 = chance(turn_seed) * 2.0 * PI, spin = chance(turn_seed) * 2.0 * PI;
    vec3 pole = vec3(cos(a0) * sqrt(1.0 - z0 * z0), sin(a0) * sqrt(1.0 - z0 * z0), z0), east, north;
    sides(pole, east, north);
    float up = 1.0 - (2.0 * float(me) + 1.0) / float(COUNT), around_ = float(me) * 2.39996323 + spin, wide = sqrt(1.0 - up * up);
    vec3 way = normalize(east * cos(around_) * wide + north * sin(around_) * wide + pole * up);

    Hit hit;
    if (trace(f, from, way, 400.0, hit)) {
        Found p = found(f, hit, from, way);
        came[me] = p.is_back ? vec3(0) : lit(f, p, way, seed, chance(seed) < 0.06);
        ways[me] = vec4(way, p.is_back ? -hit.far : hit.far);
    } else {
        came[me] = sky_seen(f, way, 3.0);
        ways[me] = vec4(way, 400.0);
    }
    barrier();

    uint count = old.place >> 24;
    if (count == DEAD) count = 8u;
    float most = gap * 1.75;
    // Distances, one direction for each worker.
    vec3 toward = from_square((vec2(me % 8u, me / 8u) + 0.5) / 8.0);
    vec2 sum = vec2(0);
    float weight = 0.0;
    for (uint j = 0u; j < COUNT; j++) {
        float w = pow(max(dot(toward, ways[j].xyz), 0.0), 60.0);
        float d = min(abs(ways[j].w), most);
        sum += vec2(d, d * d) * w;
        weight += w;
    }
    uint near = number * 64u + me;
    if (weight > 1e-3) {
        vec2 before = unpackHalf2x16(f.spans.at[near]);
        f.spans.at[near] = packHalf2x16(mix(before, sum / weight, max(1.0 / float(count + 1u), 0.06)));
    }
    if (me != 0u) return;

    vec4 r = vec4(0), g = vec4(0), b = vec4(0);
    uint backs = 0u;
    float closest_back = 1e9, closest = 1e9;
    vec3 out_way = vec3(0), away = vec3(0);
    for (uint j = 0u; j < COUNT; j++) {
        vec4 band = vec4(0.282095, 0.488603 * ways[j].xyz) * (4.0 * PI / float(COUNT));
        r += band * came[j].r;
        g += band * came[j].g;
        b += band * came[j].b;
        float d = abs(ways[j].w);
        if (ways[j].w < 0.0) {
            backs++;
            if (d < closest_back) { closest_back = d; out_way = ways[j].xyz; }
        } else if (d < closest) { closest = d; away = ways[j].xyz; }
    }
    // One inside of something moves out if it can, and one that touches something moves away a little.
    vec3 moved = (from / gap - PROBE_SHIFT - vec3(cell)) / 0.45;
    bool is_inside = backs > COUNT / 5u;
    vec3 goal = moved;
    if (is_inside) goal = moved + out_way * (closest_back / gap + 0.1) / 0.45;
    else if (closest < gap * 0.15) goal = moved - away * (0.15 - closest / gap) / 0.45;
    bool moves = false;
    if (count < 8u && goal != moved && all(lessThan(abs(goal), vec3(1)))) { moved = goal; moves = true; }
    uvec3 bytes = uvec3(ivec3(round(clamp(moved, vec3(-1), vec3(1)) * 127.0)) + 128);
    uint place = bytes.x | bytes.y << 8 | bytes.z << 16;

    vec4 old_r, old_g, old_b;
    probe_light(old, old_r, old_g, old_b);
    float part = 1.0 / float(min(count, 24u) + 1u);
    // A clear change, like a door that opens or a lamp that goes on, is believed sooner.
    float now = r.x + g.x + b.x, was = old_r.x + old_g.x + old_b.x;
    if (abs(now - was) > 0.5 * max(now, was)) part = max(part, 0.25);
    r = joined(old_r, r, part);
    g = joined(old_g, g, part);
    b = joined(old_b, b, part);
    Probe new;
    new.key = old.key;
    new.light[0] = packHalf2x16(r.xy); new.light[1] = packHalf2x16(r.zw);
    new.light[2] = packHalf2x16(g.xy); new.light[3] = packHalf2x16(g.zw);
    new.light[4] = packHalf2x16(b.xy); new.light[5] = packHalf2x16(b.zw);
    // Those that stay inside of something say nothing.
    if (is_inside && !moves) new.place = place | DEAD << 24;
    // One that came out of something starts anew. A small step away from a leaf changes little, and among leaves there is
    // always another one to step away from.
    else new.place = place | (moves && is_inside ? 1u : min(count + 1u, 254u)) << 24;
    f.probes.at[number] = new;
}
