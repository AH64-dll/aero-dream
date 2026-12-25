#version 460
// How much light reaches the air: rgb from all sides and lamps, a is the part of the sun that comes through.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/air.glsl"
#ifdef RAYS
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
    if (any(greaterThanEqual(c, a.size))) return;
    vec4 old = imageLoad(image_volumes[a.to_lit], c);
    bool is_new = a.is_new != 0u;
    // Each cell gets its turn after four frames.
    if (!is_new && ((uint(c.x + c.y * 2 + c.z * 3) + f.number) & 3u) != 0u) return;
    uint seed = stir(uint(c.x) + stir(uint(c.y) + stir(uint(c.z) + stir(f.number))));
    vec3 at = a.corner + (vec3(c) + vec3(chance(seed), chance(seed), chance(seed))) * a.cell;
    float sun = 0.0;
    if (f.sun.y > -0.05) {
        sun = 1.0;
#ifdef RAYS
        if (is_blocked(f, at, f.sun, 500.0)) sun = 0.0;
#endif
        if (sun > 0.0) {
            float through = lost(a, at, f.sun, 30.0, 14, chance(seed));
            // Light that was scattered on its way still arrives.
            sun *= mix(exp(-through), exp(-through * 0.25), 0.3) * smoothstep(-0.05, 0.02, f.sun.y);
        }
    }
    vec3 light = vec3(0);
    Around known = around(f, at, vec3(0, 1, 0), vec3(0, 1, 0), true, chance(seed));
    if (known.known > 0.0) light = vec3(known.r.x, known.g.x, known.b.x) * 0.282095;
    else light = textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_uv(vec3(0, 1, 0)), 5.0).rgb * f.sky_light * 0.6;
    // Less gets into the middle of a cloud.
    float up = lost(a, at, vec3(0, 1, 0), 3.0, 4, chance(seed));
    float z = chance(seed) * 1.2 - 0.6, turn = chance(seed) * 2.0 * PI, flat_part = sqrt(1.0 - z * z);
    float aside = lost(a, at, vec3(cos(turn) * flat_part, z, sin(turn) * flat_part), 2.0, 4, chance(seed));
    light *= mix(0.12, 1.0, exp(-0.5 * min(up, aside) - 0.12 * (up + aside)));
    uvec2 near = lamps_near(f, at);
    for (uint i = 0u; i < min(near.y, 12u); i++) {
        vec3 l;
        float far;
        vec3 power = lamp_at(f.lights.at[f.cells.list.at[near.x + i]], at, l, far);
        if (luminance(power) < 1e-4) continue;
#ifdef RAYS
        if (is_blocked(f, at, l, max(far - 0.1, 0.0))) continue;
#endif
        light += power * exp(-0.7 * lost(a, at, l, far, 5, chance(seed))) / (4.0 * PI);
    }
    vec4 now = vec4(light, sun);
    if (any(isnan(now)) || any(isinf(now))) now = vec4(0);
    imageStore(image_volumes[a.to_lit], c, is_new ? now : mix(old, now, 0.3));
}
