#version 460
// How much light reaches the air: rgb from all sides and lamps, a is the part of the sun that comes through.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/air.glsl"
#ifdef RAYS
#define SOLID 4u
#include "render/trace.glsl"
#endif
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; Air air; } push;

float lost(Air a, vec3 from, vec3 way, float reach, int steps, float jitter) {
    float near, far, sum = 0.0;
    if (!air_hit(a, from, way, near, far)) return 0.0;
    far = min(far, reach);
    float gap = far / float(steps);
    for (int i = 0; i < steps; i++) sum += air_thick(air_at(a, from + way * gap * (float(i) + jitter)));
    return sum * gap;
}

void main() {
    Frame f = push.frame;
    Air a = push.air;
    ivec3 c = ivec3(gl_GlobalInvocationID);
    bool is_new = a.is_new != 0u;
    // Each cell gets its turn after four frames, and there are only lanes for those.
    if (!is_new) c.x = c.x * 4 + int((0u - uint(c.y * 2 + c.z * 3) - f.number) & 3u);
    if (any(greaterThanEqual(c, a.size))) return;
    vec4 old = imageLoad(image_volumes[a.to_lit], c);
    uint seed = stir(uint(c.x) + stir(uint(c.y) + stir(uint(c.z) + stir(f.number))));
    vec3 at = a.corner + (vec3(c) + vec3(chance(seed), chance(seed), chance(seed))) * a.cell;
    float sun = 0.0;
    if (f.sun.y > -0.05) {
        sun = 1.0;
#ifdef RAYS
        sun *= gets_through(f, at, f.sun, 500.0);
#endif
        if (sun > 0.0) {
            float through = lost(a, at, f.sun, 30.0, 14, chance(seed));
            // Light that was scattered on its way still arrives.
            sun *= mix(exp(-through), exp(-through * 0.25), 0.3) * (smoothstep(-0.05, 0.02, f.sun.y) * cloud_shade(f, at));
        }
    }
    vec3 light = vec3(0);
    Around known = around(f, at, vec3(0, 1, 0), vec3(0, 1, 0), true, chance(seed));
    if (known.known > 0.0) light = vec3(known.r.x, known.g.x, known.b.x) * 0.282095;
    else light = sky_look(f, vec3(0, 1, 0), 5.0).rgb * f.sky_light * 0.6;
    // Less gets into the middle of a cloud.
    float up = lost(a, at, vec3(0, 1, 0), 3.0, 4, chance(seed));
    float z = chance(seed) * 1.2 - 0.6, turn = chance(seed) * 2.0 * PI, flat_part = sqrt(1.0 - z * z);
    float aside = lost(a, at, vec3(cos(turn) * flat_part, z, sin(turn) * flat_part), 2.0, 4, chance(seed));
    light *= mix(0.12, 1.0, exp(-0.5 * min(up, aside) - 0.12 * (up + aside)));
    uvec2 near = lamps_near(f, at);
    // Two of the lamps, each chosen as often as it is bright here. Many explosions at once would cost too much otherwise.
    vec3 chosen[2], ways[2];
    float fars[2], weights[2], sum = 0.0;
    weights[0] = weights[1] = 0.0;
    for (uint i = 0u; i < min(near.y, 64u); i++) {
        vec3 l;
        float far;
        vec3 power = lamp_at(f.lights.at[f.cells.list.at[near.x + i]], at, l, far);
        float w = luminance(power);
        if (w < 1e-4) continue;
        sum += w;
        for (int k = 0; k < 2; k++) {
            if (chance(seed) * sum <= w) { chosen[k] = power; ways[k] = l; fars[k] = far; weights[k] = w; }
        }
    }
    for (int k = 0; k < 2; k++) {
        if (weights[k] <= 0.0) continue;
#ifdef RAYS
        if (is_blocked(f, at, ways[k], max(fars[k] - 0.1, 0.0))) continue;
#endif
        light += chosen[k] * (0.5 * sum / weights[k]) * exp(-0.7 * lost(a, at, ways[k], fars[k], 5, chance(seed))) / (4.0 * PI);
    }
    vec4 now = vec4(light, sun);
    if (any(isnan(now)) || any(isinf(now))) now = vec4(0);
    imageStore(image_volumes[a.to_lit], c, is_new ? now : mix(old, now, 0.3));
}
