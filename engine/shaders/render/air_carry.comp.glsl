#version 460
// Carries smoke, dust, soot and heat along with the air: once forwards, then again with what that got wrong taken off.
#include "render/frame.glsl"
#include "render/air.glsl"
#include "render/air_noise.glsl"
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Air air; uint again; } push;

void main() {
    Air a = push.air;
    ivec3 c = ivec3(gl_GlobalInvocationID), size = a.size * 2;
    if (any(greaterThanEqual(c, size))) return;
    vec3 uv = (vec3(c) + 0.5) / vec3(size), k = a.dt / (a.cell * vec3(a.size));
    vec3 v = textureLod(AIR_VOLUME(a.flow), uv, 0.0).xyz;
    vec3 mid = textureLod(AIR_VOLUME(a.flow), uv - 0.5 * v * k, 0.0).xyz, from = uv - mid * k;
    if (push.again == 0u) {
        imageStore(image_volumes[a.to_smoke_three], c, textureLod(AIR_VOLUME(a.smoke), from, 0.0));
        return;
    }
    vec4 s = texelFetch(texture_volumes[a.smoke_three], c, 0);
    vec4 back = textureLod(AIR_VOLUME(a.smoke_three), uv + mid * k, 0.0);
    vec4 sharp = s + 0.5 * (texelFetch(texture_volumes[a.smoke], c, 0) - back);
    // Not more than there was around the place that it came from.
    vec4 least = vec4(1e9), most = vec4(-1e9);
    ivec3 base = ivec3(floor(from * vec3(size) - 0.5));
    for (int i = 0; i < 8; i++) {
        vec4 n = texelFetch(texture_volumes[a.smoke], clamp(base + ivec3(i & 1, (i >> 1) & 1, i >> 2), ivec3(0), size - 1), 0);
        least = min(least, n);
        most = max(most, n);
    }
    s = clamp(sharp, least, most);
    vec3 at = a.corner + (vec3(c) + 0.5) * a.cell * 0.5;
    float rest = air_mist(a, at.y);
    if (rest > 0.0) {
        // Mist lies in slow swathes.
        float time = float(a.number) / 60.0;
        vec3 p = at + vec3(0, time * 0.12, 0) - a.wind * time;
        float swathe = lumps(p * 0.9, 1u) * 0.6 + lumps(p * 2.3, 2u) * 0.3 + lumps(p * 5.1, 3u) * 0.1;
        rest *= smoothstep(0.25, 0.75, swathe) * 1.6 + 0.2;
    }
    // What comes in from outside.
    if (any(lessThan(from, vec3(0))) || any(greaterThan(from, vec3(1)))) s = vec4(rest, 0, 0, 0);
    s.xyz *= exp(-a.dt / a.lasts);
    s.x += (rest - s.x) * (rest > s.x ? 1.0 - exp(-a.dt / a.mist_back) : 0.0);
    if (a.mist > 0.0 && rest < s.x) s.x += (rest - s.x) * (1.0 - exp(-a.dt / (a.mist_back * 3.0)));
    // Fire cools quickly while it is bright, and dust sinks.
    float hot = max(s.w, 0.0);
    s.w = max(hot - a.dt * (hot * hot * hot * 4.0 + hot * 1.3 + 0.05), 0.0);
    uint block = air_block(a, c >> 1);
    for (uint i = a.source_starts.at[block]; i < a.source_starts.at[block + 1u]; i++) {
        Source o = a.sources.at[a.source_list.at[i]];
        float far = distance(at, o.at) / o.radius;
        if (far >= 1.0) continue;
        float lump = lumps(at / (o.radius * 0.35), a.number / 6u) * 0.6 + lumps(at / (o.radius * 0.13), a.number / 3u) * 0.4;
        float part = clamp((1.0 - far) * 2.0 + (lump - 0.5) * 2.0, 0.0, 1.0);
        // No thicker than what comes out.
        vec4 more = o.gives * part * a.dt;
        // Fire comes in tongues, and burns dark where it finds no air.
        more.w *= smoothstep(0.35, 0.7, lump) * 1.8;
        s += more;
    }
    vec4 wall = textureLod(AIR_VOLUME(a.wall), uv, 0.0);
    if (a.dusty > 0.0 && wall.a < 0.6) {
        // Fast air over the ground takes dust along, and so do feet and falling pieces.
        vec4 below = textureLod(AIR_VOLUME(a.wall), uv - vec3(0, 1.0 / float(a.size.y), 0), 0.0);
        float rubs = max(length(v - below.xyz) - 2.5, 0.0) * step(0.5, below.a);
        float drags = max(length(wall.xyz) - 1.5, 0.0) * smoothstep(0.02, 0.3, wall.a);
        s.y += a.dusty * a.dt * (min(rubs, 12.0) * 0.5 + min(drags, 10.0) * 0.6) * max(1.0 - s.y * 0.25, 0.0);
    }
    // Churned air mixes mist with the clear air above, in swirls that are finer than the cells: who walks leaves a path.
    // It is churned where it moves otherwise than a little further away.
    if (rest > 0.0) {
        vec3 around = vec3(0), e = 7.0 / vec3(a.size);
        for (int i = 0; i < 4; i++) around += textureLod(AIR_VOLUME(a.flow), uv + e * vec3(float(i & 1) * 2.0 - 1.0, 0, float(i >> 1) * 2.0 - 1.0), 0.0).xyz * 0.25;
        s.x *= exp(-a.dt * 2.5 * min(max(distance(mix(v, wall.xyz, wall.a), around) - 0.3, 0.0), 4.0));
    }
    // There is none inside of things.
    s.xyz *= exp(-a.dt * 12.0 * smoothstep(0.7, 1.0, wall.a));
    s = max(s, vec4(0));
    if (any(isnan(s)) || any(isinf(s))) s = vec4(0);
    if (a.is_new != 0u) s.x = max(s.x, rest * (1.0 - step(0.9, wall.a)));
    imageStore(image_volumes[a.to_smoke_too], c, min(s, vec4(40, 40, 40, 3)));
}
