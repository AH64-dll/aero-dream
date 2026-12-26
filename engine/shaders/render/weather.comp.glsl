#version 460
// What rain and snow do to the surfaces that were just worked out: wet ones are darker and shine, puddles gather where it
// is level, and snow lies on what looks up.
#include "render/frame.glsl"
#include "render/air_noise.glsl"
#include "render/weather.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint color; uint normal; uint glow; } push;

void main() {
    Frame f = push.frame;
    Weather w = Weather(f.weather);
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    if (depth <= 0.0) return;
    vec4 clip = f.inverse_matrix * vec4((vec2(pixel) + 0.5) / f.size * 2.0 - 1.0, depth, 1);
    vec3 at = clip.xyz / clip.w;
    vec4 color = imageLoad(images[push.color], pixel), normal = imageLoad(images[push.normal], pixel);
    vec3 n = normal.xyz, c = color.rgb * color.rgb;
    float rough = normal.w, metal = color.a;
    // Undersides stay dry, and walls get less.
    float up = smoothstep(-0.35, 0.5, n.y);
    if (up <= 0.0) return;
    float steep = min(sqrt(max(1.0 - n.y * n.y, 0.0)) / max(abs(n.y), 0.1), 2.5), turned = dither(uvec2(pixel), f.number);
    float open = up * exposed_at(w, f.eye, at + vec3(n.x, 0, n.z) * 0.3, steep, 0.4, turned);
    if (open <= 0.0) return;

    float wet = w.wet * open * mix(0.6, 1.0, smoothstep(0.2, 0.9, n.y));
    float level = 0.0;
    if (wet > 0.0 && n.y > 0.9) {
        level = smoothstep(0.93, 0.985, n.y);
        // Only on ground that goes on: not on top of a box or a fence.
        float far = beyond(at.xz - f.eye.xz);
        if (w.above != 0u && far < 1.0) for (int i = 0; i < 4; i++) {
            vec2 side = vec2(i < 2 ? i * 2 - 1 : 0, i < 2 ? 0 : i * 2 - 5) * 0.6;
            level *= 1.0 - (1.0 - far) * smoothstep(0.03, 0.09, abs(highest(w, at.xz + side) - at.y));
        }
        level *= smoothstep(0.0, 0.05, rough_lumps(at.xz / 1.9, 5u) - mix(1.0, 0.5, w.wet * open));
    }
    // Pores fill with water and send less light back.
    float porous = smoothstep(0.2, 0.7, rough) * (1.0 - metal);
    c *= mix(1.0, 0.5, wet * porous);
    rough = mix(rough, max(rough * 0.45, 0.16), wet);
    if (level > 0.0) {
        c *= mix(1.0, 0.7, level);
        rough = mix(rough, 0.045, level);
        vec2 lean = w.rain > 0.0 ? rings(at.xz, f.time, w.rain) * exp(-distance(at, f.eye) * 0.08) : vec2(0);
        n = normalize(mix(n, vec3(lean.x, 1.0, lean.y), level));
    }
    if (w.white > 0.0) {
        float lump = rough_lumps(at.xz / 0.8, 9u);
        float lies = smoothstep(0.0, 0.22, normal.y - mix(1.15, 0.3, w.white * open) + (lump - 0.5) * 0.5);
        c = mix(c, vec3(0.80, 0.84, 0.90) * (0.93 + 0.14 * lump), lies);
        rough = mix(rough, 0.8, lies);
        metal *= 1.0 - lies;
        // It rounds what it lies on.
        vec2 soft = vec2(lumps(vec3(at.xz * 3.0, 0), 21u), lumps(vec3(at.xz * 3.0, 0), 22u)) - 0.5;
        n = normalize(mix(n, normalize(normal.xyz + vec3(soft.x * 0.25, 1.0, soft.y * 0.25)), lies * 0.75));
        vec4 glow = imageLoad(images[push.glow], pixel);
        imageStore(images[push.glow], pixel, vec4(glow.rgb * (1.0 - lies), mix(glow.a, 1.0, lies)));
    }
    imageStore(images[push.color], pixel, vec4(sqrt(c), metal));
    imageStore(images[push.normal], pixel, vec4(n, rough));
}
