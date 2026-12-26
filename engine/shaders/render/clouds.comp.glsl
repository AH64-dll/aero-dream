#version 460
// The sky that everything sees: clear air with clouds in front. Each frame draws one of every 16 of its pixels anew.
#include "render/frame.glsl"
#include "render/clouds.glsl"
#include "render/sky_air.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push {
    Frame frame;
    Clouds clouds;
    uint clear;     // the sky without them
    uint to;
    uvec2 size;
    uint turn;      // counts frames
    uint whole;     // 1 draws all pixels, 2 forgets what was there
} push;

const int STEPS = 28, MOST = 72; // long steps through clear air, and all with the short ones inside clouds

float rises(float up, float height) {
    // How far it is to a height above a round ground.
    float b = GROUND * up;
    return -b + sqrt(b * b + 2.0 * GROUND * height + height * height);
}
float leans(float g, float c) { return (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * c, 1.5)); }

vec4 clear_at(vec3 way) { return textureLod(sampler2D(textures[push.clear], samplers[SMOOTH_REPEAT]), sky_uv(way), 0.0); }

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    uint turn = push.turn;
    if (push.whole == 0u) {
        // One of 4 by 4, far from the last one.
        uint n = (turn * 7u) & 15u;
        pixel = pixel * 4 + ivec2(n & 3u, n >> 2);
    }
    if (any(greaterThanEqual(pixel, ivec2(push.size)))) return;
    vec3 way = sky_direction((vec2(pixel) + 0.5) / vec2(push.size));
    if (push.whole == 0u) {
        // What the camera doesn't see may wait a little longer.
        vec4 seen = f.steady * vec4(way, 0);
        bool is_seen = seen.w > 0.0 && all(lessThan(abs(seen.xy), vec2(1.25 * seen.w)));
        if (!is_seen && ((turn >> 4) + gl_WorkGroupID.x + gl_WorkGroupID.y * 3u) % 4u != 0u) return;
    }
    vec3 clear = clear_at(way).rgb;
    vec4 result = vec4(clear, 1);
    if (push.clouds.cover > 0.0 && way.y > 0.004) {
        float near = rises(way.y, CLOUDS_LOW), far = min(rises(way.y, CLOUDS_HIGH), near + 14000.0);
        float gap = (far - near) / float(STEPS), first = fract(dither(uvec2(pixel), 0u) + float((turn >> 4) & 63u) * 0.618034), through = 1.0, reach = 0.0, weight = 0.0;
        vec3 light = vec3(0);
        float c = dot(way, f.sun);
        // Light that met many drops comes from everywhere: each turn has less of it, goes deeper and leans less.
        vec4 leaning;
        for (int i = 0; i < 4; i++) { float k = exp2(-float(i)); leaning[i] = mix(leans(0.75 * k, c), leans(-0.25 * k, c), 0.35) * pow(0.72, float(i)); }
        vec3 sun = to_sun(vec3(0, GROUND + CLOUDS_HIGH, 0), f.sun) * f.sun_above * SKY_SHINE * smoothstep(-0.05, 0.02, f.sun.y);
        vec3 above = clear_at(vec3(0, 1, 0)).rgb, beside = clear_at(normalize(vec3(way.x, 0.25, way.z))).rgb;
        float t = near + gap * first, fine = gap * 0.2;
        int empty = 99;
        for (int i = 0; i < MOST && t < far; i++) {
            vec3 at = way * t;
            at.y = length(vec3(at.x, at.y + GROUND, at.z)) - GROUND;
            at.xz += f.eye.xz;
            bool is_inside = empty < 6;
            float thick = cloud_at(push.clouds, at, is_inside);
            if (!is_inside) {
                // Goes back to where it begins.
                if (thick > 0.0) { empty = 0; t -= gap * 0.8; } else t += gap;
                continue;
            }
            t += fine;
            if (thick <= 0.0) { empty++; continue; }
            empty = 0;
            float deep = 0.0, last = 0.0, next = 50.0;
            for (int j = 0; j < 5; j++) {
                deep += cloud_at(push.clouds, at + f.sun * (last + next) * 0.5, j < 2) * (next - last);
                last = next;
                next *= 2.1;
            }
            vec4 gets = exp(-deep * vec4(1.0, 0.4, 0.16, 0.064));
            float h = clamp((at.y - CLOUDS_LOW) / (CLOUDS_HIGH - CLOUDS_LOW), 0.0, 1.0);
            // Thin edges have had less light scattered into them.
            vec3 came = sun * (dot(leaning, gets) * (1.0 - 0.45 * exp(-thick * 160.0 - deep)));
            came += mix(beside * 0.35, above * 0.4 + beside * 0.5, h);
            // Under thick ones it is grey: a little of the light finds its way through anything.
            came += sun * (max(f.sun.y, 0.0) * 0.16 / (1.0 + 0.12 * deep));
            float stays = exp(-thick * fine);
            light += came * (through * (1.0 - stays));
            reach += t * through * (1.0 - stays);
            weight += through * (1.0 - stays);
            through *= stays;
            if (through < 0.015) { through = 0.0; break; }
        }
        if (weight > 0.0) {
            // Far ones fade into the air.
            float air = exp(-reach / weight / 32000.0) * smoothstep(0.004, 0.05, way.y);
            float hides = (1.0 - through) * air;
            result = vec4(mix(clear, light / weight, hides), 1.0 - hides);
        }
    }
    if (push.whole < 2u) result = mix(imageLoad(images[push.to], pixel), result, 0.4);
    imageStore(images[push.to], pixel, min(result, vec4(6e4)));
}
