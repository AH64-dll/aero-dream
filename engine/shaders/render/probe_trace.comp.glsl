#version 460
// Sends 64 rays from a probe. What light comes along them is known, or asked.comp finds out, and probe_join puts it together.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#define SOLID 4u
#include "render/trace.glsl"
#include "render/known.glsl"
#include "render/probe_ray.glsl"

void main() {
    Frame f = push.frame;
    uint number = push.picked.at[gl_WorkGroupID.x], me = gl_LocalInvocationIndex, ray = gl_WorkGroupID.x * COUNT + me;
    vec3 from = probe_place(number / PROBE_COUNT, probe_cell(f, number), f.probes.at[number].place), way = probe_way(f, number, me), came;
    uint seed = stir(number * 64u + me) ^ stir(f.number * 9781u);
    float far = 400.0;
    Hit hit;
    if (trace(f, from, way, 400.0, hit)) {
        Found p = found(f, hit, from, way);
        far = p.is_back ? -hit.far : hit.far;
        came = vec3(0);
        if (!p.is_back) known_light(f, p, way, ray | IS_PROBE, (number * COUNT + me) | IS_PROBE, seed, came);
    } else {
        came = sky_seen(f, way, 3.0);
    }
    push.came.at[ray] = uvec2(packHalf2x16(came.rg), packHalf2x16(vec2(came.b, far)));
}
