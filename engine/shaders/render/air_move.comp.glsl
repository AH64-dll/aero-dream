#version 460
// Carries the air's own speed along, and adds what drives it.
#include "render/frame.glsl"
#include "render/air.glsl"
#include "render/air_noise.glsl"
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Air air; } push;

float turned(Air a, ivec3 c) { return texelFetch(texture_volumes[a.turns], clamp(c, ivec3(0), a.size - 1), 0).w; }

void main() {
    Air a = push.air;
    ivec3 c = ivec3(gl_GlobalInvocationID);
    if (any(greaterThanEqual(c, a.size))) return;
    vec4 wall = texelFetch(texture_volumes[a.wall], c, 0);
    vec3 size = vec3(a.size), at = a.corner + (vec3(c) + 0.5) * a.cell;
    vec3 v = texelFetch(texture_volumes[a.flow], c, 0).xyz;
    // The middle of the way gives a better idea of where it came from.
    vec3 k = a.dt / (a.cell * size), uv = (vec3(c) + 0.5) / size;
    vec3 mid = textureLod(AIR_VOLUME(a.flow), uv - 0.5 * v * k, 0.0).xyz;
    vec3 from_uv = uv - mid * k;
    v = textureLod(AIR_VOLUME(a.flow), from_uv, 0.0).xyz;
    // Reading between cells mixes them, which would stop small swirls within a second. How much is known, so take it off.
    vec3 between = fract(from_uv * size - 0.5), mixed = 0.5 * between * (1.0 - between);
    vec3 least = v, most_v = v, off = vec3(0);
    for (int i = 0; i < 3; i++) {
        vec3 e = vec3(0);
        e[i] = 1.0 / size[i];
        vec3 one = textureLod(AIR_VOLUME(a.flow), from_uv + e, 0.0).xyz, two = textureLod(AIR_VOLUME(a.flow), from_uv - e, 0.0).xyz;
        off += mixed[i] * (one + two - 2.0 * v);
        least = min(least, min(one, two));
        most_v = max(most_v, max(one, two));
    }
    v = clamp(v - off, least, most_v);
    if (a.is_new != 0u) v = a.wind;
    // Warm air rises, and thick smoke sinks a little.
    vec4 s = textureLod(AIR_VOLUME(a.smoke), uv, 0.0);
    v.y += a.dt * a.gravity * (min(s.w, 1.5) * 2.2 - 0.012 * min(air_thick(s) - s.y, 10.0));
    if (s.w > 0.05) {
        // Fire tears the air about in lumps smaller than itself.
        vec3 p = at / (a.cell * 3.5);
        uint n = a.number / 8u;
        vec3 shakes = vec3(lumps(p, n * 3u), lumps(p + 17.0, n * 3u + 1u), lumps(p + 41.0, n * 3u + 2u)) - 0.5;
        v += shakes * (a.dt * 260.0 * a.cell * min(s.w, 1.0) * min(6.0, 0.15 / a.cell + 1.0));
    }
    // Small swirls (stronger in mist wakes so twin counter-rotating curls stay sharp for 3+ seconds).
    const ivec2 e = ivec2(1, 0);
    vec3 grow = vec3(turned(a, c + e.xyy) - turned(a, c - e.xyy), turned(a, c + e.yxy) - turned(a, c - e.yxy), turned(a, c + e.yyx) - turned(a, c - e.yyx));
    vec3 turn = texelFetch(texture_volumes[a.turns], c, 0).xyz;
    float steep = length(grow);
    float swirl_k = a.mist > 0.0 ? 3.2 : 2.1;
    if (steep > 1e-4) v += cross(grow / steep, turn) * (0.28 * a.cell * a.dt * min(1.0, 4.0 / max(length(turn) * a.cell, 1e-3)) * (air_thick(s) > 0.001 ? 1.0 : 0.0)) * swirl_k;
    // Wind takes hold everywhere, sooner at the sides of the box. Without any the air comes to rest.
    vec3 inside = min(vec3(c), size - 1.0 - vec3(c));
    float side = 1.0 - smoothstep(0.0, 4.0, min(inside.x, inside.z));
    v = mix(v, a.wind, 1.0 - exp(-a.dt * (0.12 + 3.0 * side)));
    uint block = air_block(a, c);
    for (uint i = a.source_starts.at[block]; i < a.source_starts.at[block + 1u]; i++) {
        Source o = a.sources.at[a.source_list.at[i]];
        vec3 from = at - o.at;
        float far = length(from), part = 1.0 - smoothstep(0.6, 1.0, far / o.radius);
        if (part <= 0.0) continue;
        v = mix(v, o.velocity, part * (1.0 - exp(-a.dt * o.push)));
        v += from / max(far, 0.1) * (o.blows * a.dt * part * smoothstep(0.0, 0.5, far / o.radius) * (0.2 + 1.6 * lumps(at / (o.radius * 0.45), 7u)));
    }
    // Whoever moves leaves a parted wake and counter-rotating swirls at both sides (works in mist and smoke!).
    float body_spd = length(wall.xyz);
    vec3 rel = wall.xyz - v;
    float stirs = length(rel) * wall.a * (1.0 - wall.a) * 4.5;
    if (stirs > 0.05) {
        vec3 p = at / (a.cell * 2.6);
        uint n = a.number / 10u;
        v += (vec3(lumps(p, n * 3u + 5u), lumps(p + 17.0, n * 3u + 6u), lumps(p + 41.0, n * 3u + 7u)) - 0.5) * (min(stirs, 10.0) * a.dt * 55.0);
    }
    // Check nearby moving solid faces (near + wider ring) to shed crisp twin counter-rotating wake vortices.
    if (body_spd < 0.25 && (a.mist > 0.0 || air_thick(s) > 0.015)) {
        const ivec2 e2 = ivec2(1, 0);
        vec4 wl = texelFetch(texture_volumes[a.wall], clamp(c - e2.xyy, ivec3(0), a.size - 1), 0);
        vec4 wr = texelFetch(texture_volumes[a.wall], clamp(c + e2.xyy, ivec3(0), a.size - 1), 0);
        vec4 wb = texelFetch(texture_volumes[a.wall], clamp(c - e2.yyx, ivec3(0), a.size - 1), 0);
        vec4 wf = texelFetch(texture_volumes[a.wall], clamp(c + e2.yyx, ivec3(0), a.size - 1), 0);
        float max_a = max(max(wl.a, wr.a), max(wb.a, wf.a));
        vec3 wsum = wl.xyz * wl.a + wr.xyz * wr.a + wb.xyz * wb.a + wf.xyz * wf.a;
        vec3 gsum = vec3(wl.a - wr.a, 0.0, wb.a - wf.a);
        float reach_k = 1.0;
        if (max_a < 0.08) {
            const ivec2 e4 = ivec2(2, 0);
            wl = texelFetch(texture_volumes[a.wall], clamp(c - e4.xyy, ivec3(0), a.size - 1), 0);
            wr = texelFetch(texture_volumes[a.wall], clamp(c + e4.xyy, ivec3(0), a.size - 1), 0);
            wb = texelFetch(texture_volumes[a.wall], clamp(c - e4.yyx, ivec3(0), a.size - 1), 0);
            wf = texelFetch(texture_volumes[a.wall], clamp(c + e4.yyx, ivec3(0), a.size - 1), 0);
            max_a = max(max(wl.a, wr.a), max(wb.a, wf.a));
            wsum = wl.xyz * wl.a + wr.xyz * wr.a + wb.xyz * wb.a + wf.xyz * wf.a;
            gsum = vec3(wl.a - wr.a, 0.0, wb.a - wf.a);
            reach_k = 0.62;
        }
        if (max_a > 0.06) {
            float dlen = length(wsum);
            if (dlen > 0.15) {
                vec3 dir = wsum / dlen;
                float glen = length(gsum);
                if (glen > 1e-3) {
                    vec3 grad = gsum / glen;
                    vec3 lat_axis = normalize(cross(vec3(0, 1, 0), dir) + vec3(1e-5, 0, 0));
                    float side_s = dot(grad, lat_axis);
                    float along_s = dot(grad, dir);
                    // Sideways parting + counter-rotating shoulder curl + staggered von Karman vortex street.
                    float shed = 0.85 + 0.55 * sin(float(a.number) * 0.14 + side_s * 3.14159);
                    vec3 lat = lat_axis * sign(side_s + 1e-4);
                    // Behind the body (`along_s > 0`): curl inward and slightly up; beside shoulders: roll outward into spirals.
                    vec3 swirl = grad * (0.95 + 0.40 * max(-along_s, 0.0))
                        + lat * (0.82 * abs(side_s) * shed)
                        + dir * (0.62 * max(along_s, 0.0) - 0.45 * abs(side_s))
                        + vec3(0.0, 0.34 * abs(side_s) + 0.22 * max(along_s, 0.0), 0.0);
                    v += swirl * (min(dlen, 10.0) * a.dt * 20.0 * max_a * reach_k);
                }
            }
        }
    }
    v = mix(v, wall.xyz, wall.a);
    float most = 6.0 * a.cell / a.dt, speed = length(v);
    if (!(speed < 1e4)) v = vec3(0);
    else if (speed > most) v *= most / speed;
    imageStore(image_volumes[a.to_flow_too], c, vec4(v, 0));
}
