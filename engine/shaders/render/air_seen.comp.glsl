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
    float toward = dot(way, f.sun), jitter = dither(uvec2(pixel), f.number / 4u + (f.number & 3u) * 17u);
    // Smoke sends most light onwards, and some back.
    float sun_part = mix(phase(-0.2, toward), phase(0.65, toward), 0.6);
    vec3 light = vec3(0);
    float through = 1.0;
    for (uint n = 0u; n < push.count && through > 0.01; n++) {
        Air a = push.airs.at[n];
        float near, far;
        if (!air_hit(a, from, way, near, far)) continue;
        far = min(far, reach);
        if (far <= near) continue;
        // About one look for each of the smoke's cells, but fewer when there are many.
        int steps = int(clamp((far - near) / (a.cell * 0.6), 4.0, float(a.looks)));
        float gap = (far - near) / float(steps);
        for (int i = 0; i < steps && through > 0.01; i++) {
            vec3 at = from + way * (near + gap * (float(i) + jitter));
            vec4 s = air_at(a, at);
            if (air_thick(s) < 1e-3 && s.w < 0.1) continue;
            // Finer than its cells, smoke is made of smaller lumps. Large boxes have large cells and need still finer ones.
            float fine = clamp(a.cell * 4.0 - 0.6, 0.0, 1.0);
            float lump = lumps_of(a, at, f.time, fine);
            float torn = clamp(0.45 + 0.25 * fine + 0.6 * s.z + 2.0 * s.w, 0.0, 1.0);
            s.xyz *= max(1.0 + (lump - 0.5) * 2.6 * torn, 0.05);
            s.w *= max(1.0 + (0.5 - lump) * 1.6 * torn, 0.0);
            float thick = air_thick(s);
            vec4 lit = textureLod(AIR_VOLUME(a.lit), (at - a.corner) / (a.cell * vec3(a.size)), 0.0);
            vec3 color = (a.color * s.x + vec3(0.46, 0.4, 0.33) * s.y + vec3(0.035, 0.03, 0.028) * s.z) / max(thick, 1e-4);
            vec3 came = color * (lit.rgb + f.sun_color * lit.a * sun_part);
            float stays = exp(-thick * gap);
            light += through * (came * (1.0 - stays) + burns(s.w) * gap * (1.0 - stays + 0.02) / max(thick * gap, 0.02));
            through *= stays;
        }
    }
    imageStore(images[push.to], pixel, vec4(min(light, vec3(3e4)), through));
}
