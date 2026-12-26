// Boxes of air that flow. Matches crates/aero-render/src/air.rs. Needs frame.glsl.
struct Solid {
    vec4 turn;
    vec3 at;
    uint kind;          // 0 box, 1 sphere, 2 capsule, 3 cylinder, 4 triangle with corners at, half and velocity
    vec3 half_size; float pad;
    vec3 velocity; float pad2;
    vec3 spin; float pad3;
};
struct Source {
    vec3 at;
    float radius;
    vec3 velocity;
    float push;         // how much of the air's speed it replaces in a second
    vec4 gives;         // smoke, dust, soot and heat in a second
    float grows;        // how much more air there is in a second, as a part of what is there
    float blows;        // metres per second away from the middle, in a second
    vec2 pad;
};
layout(buffer_reference, scalar) readonly buffer Solids { Solid at[]; };
layout(buffer_reference, scalar) readonly buffer Sources { Source at[]; };

layout(buffer_reference, scalar) buffer Counts { uint at[]; };

layout(buffer_reference, scalar) readonly buffer Air {
    vec3 corner;
    float cell;         // metres. Smoke has cells of half that size
    ivec3 size;         // cells
    uint number;        // of the step
    vec3 wind;
    float dt;
    vec3 color;
    float mist;
    float mist_top;
    float mist_back;
    float dusty;
    float lasts;
    Solids still;       // things that never move, and which of them are in each block of 8 cells
    Words still_starts;
    Words still_list;
    Solids solids;
    Words starts;
    Words list;
    Sources sources;
    Words source_starts;
    Words source_list;
    // Images: textures, then what shaders write
    uint flow, flow_too, press, turns, wall, smoke, smoke_too, smoke_three, lit;
    uint to_flow, to_flow_too, to_press, to_turns, to_wall, to_smoke, to_smoke_too, to_smoke_three, to_lit;
    uint to_still, still_wall;
    uint is_new;
    float gravity;
    // Pressure of the first round, pressure of large cells, and how open they are towards each other
    uint press_too, wide, ways, to_press_too, to_wide, to_ways;
    // Of the groups of 8 by 8 by 8 of the smoke's cells: three numbers for the indirect dispatch, from 4 on a list of those
    // that this step visits, and then which hold any, for both images and the one between.
    Counts busy;
    uint busy_from, busy_to, busy_three;
    uint looks;         // how often a ray looks at most
};
int air_group(Air a, ivec3 group) {
    ivec3 n = a.size >> 2;
    return group.x + n.x * (group.y + n.y * group.z);
}
layout(buffer_reference, scalar) readonly buffer Airs { Air at[]; };     // Addresses, since `Air` is one

#define AIR_VOLUME(n) sampler3D(texture_volumes[n], samplers[SMOOTH_CLAMP])
#define AIR_VOLUME_ROUND(n) sampler3D(texture_volumes[n], samplers[SMOOTH_REPEAT])

uint air_block(Air a, ivec3 cell) {
    ivec3 b = cell >> 3, n = a.size >> 3;
    return uint(b.x + n.x * (b.y + n.y * b.z));
}

// How much mist lies at a height when nothing disturbs it.
float air_mist(Air a, float y) {
    return a.mist * (1.0 - smoothstep(a.mist_top - max(a.cell, 0.35 * (a.mist_top - a.corner.y)), a.mist_top + a.cell, y));
}

// Smoke, dust, soot and heat at a point, less near the sides of the box.
vec4 air_at(Air a, vec3 at) {
    vec3 where = (at - a.corner) / a.cell, size = vec3(a.size);
    vec4 s = textureLod(AIR_VOLUME(a.smoke), where / size, 0.0);
    vec3 inside = min(where, size - where);
    // The floor may be the bottom of the box.
    inside.y = min(size.y - where.y, 2.0);
    return max(s, vec4(0)) * smoothstep(0.0, 2.0, min(inside.x, min(inside.y, inside.z)));
}

// How much light is lost in a metre.
float air_thick(vec4 s) { return s.x + s.y + s.z; }

// Where a ray goes through the box.
bool air_hit(Air a, vec3 from, vec3 way, out float near, out float far) {
    vec3 inv = 1.0 / mix(way, vec3(1e-6), lessThan(abs(way), vec3(1e-6)));
    vec3 t0 = (a.corner - from) * inv, t1 = (a.corner + vec3(a.size) * a.cell - from) * inv;
    vec3 low = min(t0, t1), high = max(t0, t1);
    near = max(max(low.x, low.y), max(low.z, 0.0));
    far = min(high.x, min(high.y, high.z));
    return far > near;
}
