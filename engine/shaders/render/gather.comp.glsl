#version 460
// Light from everywhere at every second pixel: one ray each way a matt surface would look. Probes only light what the
// rays meet, so that nothing shines through walls and corners get their true shade.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#define SOLID 4u
#include "render/trace.glsl"
#include "render/known.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint came; uint lean; } push;

void main() {
    Frame f = push.frame;
    ivec2 small = spare_of(f, ivec2(gl_GlobalInvocationID.xy)), pixel = small * 2;
    if ((f.flags & SPARE) != 0u) {
        ivec2 other = ivec2(small.x ^ 1, small.y);
        float there = other.x * 2 < int(f.size.x) && other.y * 2 < int(f.size.y) ? texelFetch(textures[f.depth], other * 2, 0).r : 0.0;
        imageStore(images[push.came], other, vec4(0, 0, 0, there > 0.0 ? min(1.0 / there, 6e4) : 0.0));
        imageStore(images[push.lean], other, vec4(0));
    }
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    if (depth <= 0.0) {
        imageStore(images[push.came], small, vec4(0));
        imageStore(images[push.lean], small, vec4(0));
        return;
    }
    vec2 ndc = (vec2(pixel) + 0.5) / f.size * 2.0 - 1.0;
    vec4 clip = f.inverse_matrix * vec4(ndc, depth, 1);
    vec3 at = clip.xyz / clip.w;
    vec3 n = texelFetch(textures[f.normal], pixel, 0).xyz, a, b;
    uint seed = stir(uint(pixel.x) + uint(pixel.y) * 8192u) ^ stir(f.number * 9781u + 77u);
    // Spread evenly among neighbours and frames.
    float turn = fract(dither(uvec2(small), f.number) + chance(seed) * 0.1) * 2.0 * PI;
    float high = fract(dither(uvec2(small.yx) + 113u, f.number * 3u) + chance(seed) * 0.1);
    float r = sqrt(high);
    sides(n, a, b);
    vec3 way = normalize(a * (cos(turn) * r) + b * (sin(turn) * r) + n * sqrt(max(1.0 - high, 1e-4)));
    float off = texelFetch(textures[f.motion], pixel, 0).z;
    vec3 from = at + n * off, came;
    Hit hit;
    if (trace(f, from, way, 300.0, hit)) {
        Found p = found(f, hit, from, way);
        came = vec3(0);
        if (!p.is_back) known_light(f, p, way, uint(small.x) | uint(small.y) << 16, uint(small.x) | uint(small.y) << 16, seed, came);
    } else {
        came = sky_seen(f, way, 3.0);
    }
    float bright = luminance(came);
    imageStore(images[push.came], small, vec4(min(came, vec3(6e4)), min(1.0 / depth, 6e4)));
    imageStore(images[push.lean], small, vec4(way * min(bright, 6e4), 1));
}
