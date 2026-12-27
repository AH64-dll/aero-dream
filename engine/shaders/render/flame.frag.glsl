#version 460
#include "render/flame.glsl"
#include "render/fog.glsl"
layout(location = 0) out vec4 result;
const int STEPS = 32;

vec4 lumps(vec3 p) { return textureLod(sampler3D(texture_volumes[push.noise], samplers[SMOOTH_REPEAT]), p, 0.0); }

// How deep inside the flames a place is: below 0 it is outside. `h` is its part of the height, `streak` what differs inside.
float flames(vec3 p, float t, out float h, out float streak) {
    h = p.y / push.high;
    float r = push.wide;
    // Widest a little above the foot, then ever narrower.
    float part = smoothstep(-0.10, 0.16, h) * mix(1.25, 0.55, smoothstep(0.05, 0.9, h));
    // Too far out to be reached by any tongue.
    if (length(p.xz) > r * (1.2 * part + 0.45 * (0.30 + 2.3 * h))) return -1.0;
    // Everything rises, faster the higher it is, and is drawn long by that.
    float rise = t * (1.6 + 1.4 * sqrt(push.high));
    vec3 q = vec3(p.x, p.y * 0.40 - rise * 0.40, p.z) / (r * 5.0) + push.seed;
    vec4 wide = lumps(q * 0.8);
    vec2 sway = vec2(wide.a, lumps(q.zyx * 0.7 + 0.37).a) - 0.5;
    p.xz += sway * r * (0.30 + 2.3 * h);
    vec4 fine = lumps(q * 1.9 + vec3(sway.x, 0.0, sway.y) * 0.3);
    streak = fine.r;
    // Each tongue has its own height, which changes.
    float own = lumps(vec3(p.x, r * t * 2.2, p.z) / (r * 6.5) + push.seed * 1.7).a;
    float high = h / mix(0.35, 1.25, smoothstep(0.25, 0.75, own));
    float body = 1.0 - length(p.xz) / (r * part + 1e-4);
    // Torn from above.
    float torn = (1.0 - wide.r) * 0.45 + (1.0 - fine.r) * 0.80;
    return min(body, 0.75) - torn * (0.25 + 0.55 * high) - 0.55 * high * high + 0.20;
}

void main() {
    Frame f = push.frame;
    vec2 uv = gl_FragCoord.xy / f.output_size;
    vec2 ndc = (uv - f.jitter / f.size) * 2.0 - 1.0;
    float solid = texelFetch(textures[f.depth], ivec2(uv * f.size), 0).r;
    vec4 ahead = f.inverse_matrix * vec4(ndc, 0.5, 1), behind = f.inverse_matrix * vec4(ndc, max(solid, 1e-6), 1);
    vec3 from = f.eye, way = ahead.xyz / ahead.w - from;
    if (f.flat_height > 0.0) {
        vec4 start = f.inverse_matrix * vec4(ndc, 1, 1);
        from = start.xyz / start.w;
        way = behind.xyz / behind.w - from;
    }
    way = normalize(way);
    float end = solid <= 1e-6 ? 1e6 : dot(behind.xyz / behind.w - from, way);
    // The box around it.
    float room = push.wide * ROOM;
    vec3 a = push.foot + min(push.lean, vec3(0)) - vec3(room, push.wide * 0.3, room), b = push.foot + max(push.lean, vec3(0)) + vec3(room, push.high, room);
    vec3 inverse_way = 1.0 / (way + vec3(equal(way, vec3(0))) * 1e-6);
    vec3 t0 = (a - from) * inverse_way, t1 = (b - from) * inverse_way;
    vec3 near3 = min(t0, t1), far3 = max(t0, t1);
    float near = max(max(near3.x, near3.y), max(near3.z, 0.0)), far = min(min(far3.x, far3.y), min(far3.z, end));
    // Of that only what is near the line from the foot to the tip.
    vec3 axis = normalize(vec3(push.lean.x, push.high, push.lean.z)), to = from - push.foot;
    float slant = dot(way, axis), least = max(1.0 - slant * slant, 0.05);
    float middle = (slant * dot(to, axis) - dot(to, way)) / least, half_way = room * 0.95 / sqrt(least);
    near = max(near, middle - half_way);
    far = min(far, middle + half_way);
    if (near >= far) discard;

    float gap = (far - near) / float(STEPS), left = 1.0, t = f.time;
    float at = near + gap * (0.25 + 0.5 * dither(uvec2(gl_FragCoord.xy), 0u)), last = 0.0;
    // As thick for a torch as for a house on fire.
    float thick = 1.0 / push.wide;
    vec3 sum = vec3(0);
    for (int i = 0; i < STEPS; i++, at += gap) {
        vec3 p = from + way * at - push.foot;
        float h = p.y / push.high;
        p.xz -= push.lean.xz * h * sqrt(max(h, 0.0));
        float streak = 0.5, d = flames(p, t, h, streak);
        // Between two steps it is as thick as in the middle of both, so that thin tongues have no gaps.
        float full = smoothstep(0.0, 0.14, d), both = 0.5 * (full + last);
        last = full;
        if (both <= 0.0) continue;
        // The foot stands in fuel gas that burns blue and thin; above it soot glows, hottest inside.
        float soot = smoothstep(0.0, 0.12, h);
        float heat = clamp(0.12 + max(d, 0.0) * 1.25 + (streak - 0.5) * 0.9 - 0.25 * h, 0.0, 1.0);
        vec3 glow = mix(vec3(1.0, 0.11, 0.006), vec3(1.0, 0.50, 0.12), heat) * (0.22 + 2.2 * heat * heat) * soot;
        glow += vec3(0.05, 0.12, 0.5) * (1.0 - soot) * 0.12;
        float takes = exp(-gap * thick * both * (0.5 + 1.3 * heat));
        sum += glow * (1.0 - takes) * left;
        left *= takes;
        if (left < 0.03) break;
    }
    float cover = 1.0 - left;
    if (cover < 0.003) discard;
    // Cameras are set for the surroundings: by day a fire is as bright as a sunlit wall, and at night it doesn't blind.
    float eye = exposed(f.meter.light, f.exposure);
    float bright = clamp(16.0, 1.0 / eye, 3.6 / eye) * push.strength;
    vec3 c = sum * bright * push.color;
    if (f.fog > 0.0 && f.flat_height <= 0.0) c = fog_over(f, c / cover, uv, way, near, dither(uvec2(gl_FragCoord.xy), f.number)) * cover;
    // Hot gas lets most through where it is thin.
    result = vec4(c, cover * 0.75);
}
