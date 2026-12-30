#version 460
// Clear air with painted clouds in front: a flat layer of noise that is lit as if it were thick. Some rows at a time.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push {
    Frame frame;
    uint clear;     // the sky without them
    uint to;
    uvec2 size;
    uint first;     // row
    uint rows;
    vec2 drift;     // how far the wind has moved them, in kilometres
    float cover;
    float shade;    // how dark their undersides are
} push;

float noise(vec2 p) { return textureLod(sampler2D(textures[push.frame.dice], samplers[SMOOTH_REPEAT]), p / 512.0, 0.0).r; }
// Heaps with round tops: noise folded upwards.
float heaps(vec2 p, int octaves) {
    float sum = 0.0, part = 0.52, all = 0.0;
    for (int i = 0; i < octaves; i++) {
        float n = noise(p);
        sum += (i == 0 ? n : 1.0 - abs(n * 2.0 - 1.0)) * part;
        all += part;
        p = mat2(1.6, 1.2, -1.2, 1.6) * p + 17.3;
        part *= 0.5;
    }
    return sum / all;
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy) + ivec2(0, push.first);
    if (gl_GlobalInvocationID.y >= push.rows || any(greaterThanEqual(pixel, ivec2(push.size)))) return;
    vec3 way = sky_direction((vec2(pixel) + 0.5) / vec2(push.size));
    vec3 clear = textureLod(sampler2D(textures[push.clear], samplers[SMOOTH_REPEAT]), sky_inside(sky_uv(way), 128.0), 0.0).rgb;
    vec4 result = vec4(clear, 1);
    if (push.cover > 0.0 && way.y > 0.01) {
        // A layer 1.4 km up that bends down with the ground, so that far ones lie in rows and not in a line.
        vec2 at = way.xz * (1.4 / (way.y + 0.10)) + push.drift;
        float edge = 1.0 - push.cover * 0.62 - 0.1, h = heaps(at * 0.9, 5);
        float thick = smoothstep(edge, edge + 0.16, h);
        if (thick > 0.0) {
            // Whatever is thicker towards the sun keeps the light away.
            vec2 to_sun = f.sun.xz / max(length(f.sun.xz), 0.2);
            float before = heaps((at + to_sun * 0.22) * 0.9, 3);
            float lit = clamp(0.62 + (h - before) * 2.6 - (h - edge) * 0.7, 0.0, 1.0);
            // A few tones, as a painter would.
            lit = mix(lit, floor(lit * 3.0 + 0.5) / 3.0, 0.5);
            float strong = smoothstep(-0.05, 0.12, f.day_sun.y), through = max(dot(way, f.sun), 0.0);
            vec3 white = f.sun_color * (0.085 + 0.12 * pow(through, 8.0)) + vec3(luminance(clear)) * 0.55;
            vec3 under = mix(vec3(luminance(clear)), clear, 0.45) * mix(0.95, 0.6, push.shade * push.cover) + f.sun_color * 0.018;
            vec3 cloud = mix(under, white, lit * strong + (1.0 - strong) * 0.15);
            float hides = thick * 0.94 * smoothstep(0.01, 0.10, way.y);
            result = vec4(mix(clear, cloud, hides), 1.0 - hides);
        }
    }
    imageStore(images[push.to], pixel, min(result, vec4(6e4)));
}
