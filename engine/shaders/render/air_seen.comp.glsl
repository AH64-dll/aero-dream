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

float lumps_at(vec3 p, float fine) {
    float n = textureLod(AIR_VOLUME_ROUND(push.noise), p, 0.0).r * 0.6 + textureLod(AIR_VOLUME_ROUND(push.noise), p * 2.7 + 0.3, 0.0).r * 0.4 - 0.5;
    return fine > 0.0 ? n + (textureLod(AIR_VOLUME_ROUND(push.noise), p * 7.1 + 0.6, 0.0).r - 0.5) * 0.45 * fine : n;
}

// The lumps go along with the air. Two layers take turns, since each gets torn to threads after a while.
float lumps_of(Air a, vec3 at, float time, float fine) {
    const float LONG = 1.1;
    vec3 v = textureLod(AIR_VOLUME(a.flow), (at - a.corner) / (a.cell * vec3(a.size)), 0.0).xyz;
    v *= min(1.0, 1.2 / max(length(v), 1e-3));
    float one = fract(time / LONG), two = fract(time / LONG + 0.5), w = 1.0 - abs(2.0 * one - 1.0);
    vec3 p = at / (a.cell * 14.0), k = v * (LONG / (a.cell * 14.0));
    float n = lumps_at(p - k * (one - 0.5), fine) * w + lumps_at(p + 0.37 - k * (two - 0.5), fine) * (1.0 - w);
    return 0.5 + n / sqrt(w * w + (1.0 - w) * (1.0 - w));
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
    // Smoke sends most light onwards, and some back.
    float sun_part = mix(phase(-0.22, toward), phase(0.62, toward), 0.58);
    vec3 light = vec3(0);
    float through = 1.0;
    for (uint n = 0u; n < push.count && through > 0.01; n++) {
        Air a = push.airs.at[n];
        float near, far;
        if (!air_hit(a, from, way, near, far)) continue;
        far = min(far, reach);
        if (far <= near) continue;
        // Slightly wider jittered step (~0.75 cell) stays smooth with hash jitter while cutting raymarch cost.
        int steps = int(clamp((far - near) / (a.cell * 0.75), 6.0, float(min(a.looks, 96u))));
        float gap = (far - near) / float(steps);
        for (int i = 0; i < steps && through > 0.015; i++) {
            float dist = near + gap * (float(i) + jitter);
            vec3 at = from + way * dist;
            // Quick coarse occupancy check skips empty air without computing domain warp or noise.
            vec4 rough_s = air_at(a, at);
            if (air_thick(rough_s) < 1e-3 && rough_s.w < 0.08) continue;
            // Single 3D warp breaks grid-aligned horizontal shelves into organic billowing curls.
            vec3 wp = at / max(a.cell * 10.0, 2.0) + vec3(0.0, -f.time * 0.06, 0.0);
            float wn = textureLod(AIR_VOLUME_ROUND(push.noise), wp, 0.0).r - 0.5;
            vec3 sample_at = at + vec3(wn * 0.85, wn * 1.1, -wn * 0.65) * (a.cell * 1.25);
            vec4 s = air_at(a, sample_at);
            if (air_thick(s) < 1e-3 && s.w < 0.08) continue;
            // Fade highest-frequency noise with distance so far smoke never aliases into a dot grid.
            float fine = clamp(a.cell * 2.4 - 0.35, 0.0, 0.75) * (1.0 - smoothstep(12.0, 34.0, dist));
            float lump = lumps_of(a, sample_at, f.time, fine);
            float torn = clamp(0.32 + 0.18 * fine + 0.50 * s.z + 1.6 * s.w, 0.0, 0.95);
            s.xyz *= max(1.0 + (lump - 0.5) * 1.9 * torn, 0.18);
            s.w *= max(1.0 + (0.5 - lump) * 1.4 * torn, 0.0);
            float thick = air_thick(s);
            vec3 uvw = (sample_at - a.corner) / (a.cell * vec3(a.size));
            vec4 lit = textureLod(AIR_VOLUME(a.lit), uvw, 0.0);
            float sky_grad = mix(0.74, 1.22, clamp((at.y - a.corner.y) / max(float(a.size.y) * a.cell * 0.7, 1.0), 0.0, 1.0));
            vec3 ambient = lit.rgb * sky_grad;
            float sun_side = 1.0;
            // Extra directional taps only when dense and still visible through front smoke.
            if (through > 0.12 && thick > 0.06) {
                vec4 below = air_at(a, sample_at - vec3(0, a.cell * 2.1, 0));
                float sun_step = air_thick(air_at(a, sample_at + f.sun * a.cell * 2.1));
                sun_side = clamp(exp(-(sun_step - thick) * 0.24), 0.60, 1.40);
                ambient *= mix(1.0, 0.85, clamp(air_thick(below) * 0.12, 0.0, 1.0));
                float glow_below = smoothstep(0.22, 1.15, below.w);
                if (glow_below > 0.001) {
                    ambient += vec3(1.0, 0.38, 0.08) * (glow_below * 7.5);
                }
            }
            vec3 color = (a.color * s.x + vec3(0.49, 0.43, 0.36) * s.y + vec3(0.045, 0.042, 0.040) * s.z) / max(thick, 1e-4);
            vec3 came = color * (ambient + f.sun_color * lit.a * sun_part * sun_side);
            float stays = exp(-thick * gap * 1.12);
            light += through * (came * (1.0 - stays) + burns(s.w) * gap * (1.0 - stays + 0.02) / max(thick * gap, 0.02));
            through *= stays;
        }
    }
    imageStore(images[push.to], pixel, vec4(min(light, vec3(3e4)), through));
}
