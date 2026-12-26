#version 460
// What of smoke and dust is seen in front of every second pixel: light, and how much comes through from behind.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; Airs airs; uint count; uint to; uint noise; } push;

float phase(float g, float c) { return (1.0 - g * g) / (4.0 * PI * pow(max(1.0 + g * g - 2.0 * g * c, 1e-3), 1.5)); }

// Light of fire, from dark red to yellow.
vec3 burns(float heat) {
    float h = clamp((heat - 0.12) * 1.2, 0.0, 1.6);
    return vec3(1.0, 0.2 + 0.32 * h, 0.02 + 0.14 * h * h) * (h * h * h * 220.0);
}

// Billowing cauliflower lobe noise: rounded domes with crisp pinched crevices (like real blast plumes).
float billow(vec3 p) {
    float n = textureLod(AIR_VOLUME_ROUND(push.noise), p, 0.0).r;
    return 1.0 - abs(n * 2.0 - 1.0);
}

float lumps_at(vec3 p, float fine) {
    float b0 = billow(p);
    float b1 = billow(p * 2.3 + vec3(0.31, 0.17, 0.53));
    float base = b0 * 0.58 + b1 * 0.42;
    float d = fine > 0.0
        ? (textureLod(AIR_VOLUME_ROUND(push.noise), p * 5.2 + vec3(0.19, 0.61, 0.37), 0.0).r - 0.5) * 0.36 * fine
        : 0.0;
    return base - 0.58 + d;
}

// The lumps go along with the air. Two layers take turns, since each gets torn to threads after a while.
float lumps_of(Air a, vec3 at, float time, float fine) {
    const float LONG = 1.3;
    vec3 v = textureLod(AIR_VOLUME(a.flow), (at - a.corner) / (a.cell * vec3(a.size)), 0.0).xyz;
    v *= min(1.0, 1.5 / max(length(v), 1e-3));
    float one = fract(time / LONG), two = fract(time / LONG + 0.5), w = 1.0 - abs(2.0 * one - 1.0);
    float eddy = max(a.cell * 9.5, 1.7);
    vec3 p = at / eddy, k = v * (LONG / eddy);
    float n = lumps_at(p - k * (one - 0.5), fine) * w + lumps_at(p + 0.37 - k * (two - 0.5), fine) * (1.0 - w);
    return clamp(0.5 + n / sqrt(w * w + (1.0 - w) * (1.0 - w)), 0.0, 1.0);
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy), half_size = (ivec2(f.size) + 1) / 2;
    if (any(greaterThanEqual(pixel, half_size))) return;
    // One of the four pixels, in turn.
    ivec2 whole = min(pixel * 2 + ivec2(f.number & 1u, (f.number >> 1) & 1u), ivec2(f.size) - 1);
    float depth = texelFetch(textures[f.depth], whole, 0).r;
    vec2 ndc = (vec2(whole) + 0.5) / f.size * 2.0 - 1.0;
    vec4 clip = f.inverse_matrix * vec4(ndc, max(depth, 1e-7), 1);
    vec3 end = clip.xyz / clip.w, from = f.eye;
    if (f.flat_height > 0.0) {
        vec4 start = f.inverse_matrix * vec4(ndc, 1, 1);
        from = start.xyz / start.w;
    }
    float reach = distance(end, from);
    vec3 way = (end - from) / max(reach, 1e-6);
    float toward = dot(way, f.sun);
    // Hash-mixed jitter avoids repeating diagonal/horizontal dither bands inside thick columns.
    uint jh = (uint(pixel.x) * 747796405u) ^ (uint(pixel.y) * 2891336453u) ^ (f.number * 1664525u + 1013904223u);
    jh = ((jh >> ((jh >> 28u) + 4u)) ^ jh) * 277803737u;
    jh ^= jh >> 22u;
    float jitter = float(jh & 0xffffffu) * (1.0 / 16777216.0);
    // Smoke sends most light onwards, and catches a crisp sunlit rim on the sunward side.
    float sun_part = mix(phase(-0.26, toward), phase(0.68, toward), 0.62);
    vec3 light = vec3(0);
    float through = 1.0;
    for (uint n = 0u; n < push.count && through > 0.014; n++) {
        Air a = push.airs.at[n];
        float near, far;
        if (!air_hit(a, from, way, near, far)) continue;
        far = min(far, reach);
        if (far <= near) continue;
        int steps = int(clamp((far - near) / (a.cell * 0.85), 6.0, float(min(a.looks, 72u))));
        float gap = (far - near) / float(steps);
        for (int i = 0; i < steps && through > 0.014; i++) {
            float dist = near + gap * (float(i) + jitter);
            vec3 at = from + way * dist;
            // Quick coarse occupancy check skips empty air without computing domain warp or noise.
            vec4 rough_s = air_at(a, at);
            if (air_thick(rough_s) < 1e-3 && rough_s.w < 0.08) continue;
            // Single 3D curl warp breaks grid-aligned shelves into billowing cauliflower edges.
            float warp_s = max(a.cell * 8.0, 1.5);
            vec3 wp = at / warp_s + vec3(0.0, -f.time * 0.07, 0.0);
            float wn = textureLod(AIR_VOLUME_ROUND(push.noise), wp, 0.0).r - 0.5;
            vec3 sample_at = at + vec3(wn * 1.05, wn * 1.25, -wn * 0.82) * (a.cell * 1.45);
            vec4 s = air_at(a, sample_at);
            if (air_thick(s) < 1e-3 && s.w < 0.08) continue;
            // Keep multi-scale cauliflower detail active across visible fronts while skipping deep/far fine taps.
            float fine = (through > 0.12)
                ? clamp(a.cell * 2.2 - 0.25, 0.20, 0.70) * (1.0 - smoothstep(28.0, 56.0, dist))
                : 0.0;
            float lump = lumps_of(a, sample_at, f.time, fine);
            float base_d = air_thick(s);
            // Thin edges tear into silky wisps while thick interiors stay solid (zero holes exposing horizon!).
            float edge_t = 1.0 - smoothstep(0.14, 1.18, base_d);
            float torn = clamp(0.26 + 0.34 * edge_t + 0.18 * fine + 0.28 * s.z + 0.9 * s.w, 0.0, 0.94);
            float carve = max(1.0 + (lump - 0.5) * 2.15 * torn, mix(0.46, 0.10, edge_t * 0.90));
            s.xyz *= carve;
            s.w *= max(1.0 + (0.5 - lump) * 1.5 * torn, 0.0);
            float thick = air_thick(s);
            if (thick < 1e-4 && s.w < 0.05) continue;
            vec3 uvw = (sample_at - a.corner) / (a.cell * vec3(a.size));
            vec4 lit = textureLod(AIR_VOLUME(a.lit), uvw, 0.0);
            float rel_h = clamp((at.y - a.corner.y) / max(float(a.size.y) * a.cell * 0.65, 1.0), 0.0, 1.0);
            // Stronger top-to-bottom sky occlusion gives ground dust and smoke columns true billowing weight.
            float sky_grad = mix(0.52, 1.38, rel_h);
            vec3 ambient = lit.rgb * sky_grad;
            float sun_side = 1.0;
            // Self-shadowing lobe contrast from both sun and local billow depth (crevices go dark!).
            float crevice = mix(0.56, 1.24, smoothstep(0.22, 0.86, lump));
            if (through > 0.14 && thick > 0.06) {
                vec4 below = air_at(a, sample_at - vec3(0, a.cell * 2.2, 0));
                float sun_step = air_thick(air_at(a, sample_at + f.sun * a.cell * 2.6));
                sun_side = clamp(exp(-(sun_step - thick) * 0.52), 0.30, 1.85);
                ambient *= mix(1.0, 0.66, clamp(air_thick(below) * 0.16, 0.0, 1.0));
                float glow_below = smoothstep(0.20, 1.10, below.w);
                if (glow_below > 0.001) {
                    ambient += vec3(1.0, 0.36, 0.07) * (glow_below * 9.0);
                }
            }
            // Clear visual split: warm sandy brown-grey dust low vs oily charcoal-black fire soot above!
            float low_ground = 1.0 - smoothstep(1.0, 5.2, at.y - a.corner.y);
            vec3 dust_col = mix(vec3(0.46, 0.36, 0.27), vec3(0.64, 0.50, 0.35), low_ground);
            if (a.mist > 0.0) dust_col = mix(dust_col, a.color * 0.82, 0.65);
            vec3 soot_col = mix(vec3(0.018, 0.018, 0.021), vec3(0.036, 0.033, 0.034), rel_h);
            // Bias oily soot slightly stronger higher up where fire smoke separates from heavy falling dust.
            float soot_w = s.z * mix(0.85, 1.55, smoothstep(0.18, 0.58, rel_h));
            float dust_w = s.y * mix(1.45, 0.65, smoothstep(0.22, 0.68, rel_h));
            float w_sum = max(s.x + dust_w + soot_w, 1e-4);
            vec3 color = (a.color * s.x + dust_col * dust_w + soot_col * soot_w) / w_sum;
            // Bright sunlit silver-lining on torn thin edges contrasting against deep shadowed soot crevices.
            float rim_boost = 1.0 + edge_t * 0.60 * clamp(lit.a, 0.0, 1.0);
            vec3 came = color * crevice * (ambient + f.sun_color * (lit.a * sun_part * sun_side * rim_boost * 1.40));
            float stays = exp(-thick * gap * 1.42);
            light += through * (came * (1.0 - stays) + burns(s.w) * gap * (1.0 - stays + 0.02) / max(thick * gap, 0.02));
            through *= stays;
        }
    }
    // Smoothly crush residual <5.5% tail to exact 0.0 so bright sky/horizon never bleeds through thick smoke.
    through *= smoothstep(0.012, 0.055, through);
    imageStore(images[push.to], pixel, vec4(min(light, vec3(3e4)), through));
}
