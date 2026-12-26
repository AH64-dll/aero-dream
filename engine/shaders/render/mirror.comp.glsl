#version 460
// What smooth surfaces mirror: one ray for each of their pixels, spread as much as they are rough.
// mirror_pick.comp says which.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/trace.glsl"
#include "render/fog.glsl"
#include "render/water.glsl"
#include "render/water_ray.glsl"
#include "render/mirror.glsl"
layout(local_size_x = 64) in;
layout(push_constant, scalar) uniform Push { Frame frame; Picked picked; uint to; uint pass; } push;

void main() {
    Frame f = push.frame;
    uint number = gl_GlobalInvocationID.x;
    if (number >= push.picked.count) return;
    ivec2 pixel = ivec2(push.picked.at[number] & 0xffffu, push.picked.at[number] >> 16);
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    vec4 normal_rough = texelFetch(textures[f.normal], pixel, 0);
    float rough = outer_rough(rich_at(f, pixel), normal_rough.w);
    vec2 ndc = (vec2(pixel) + 0.5) / f.size * 2.0 - 1.0;
    vec4 clip = f.inverse_matrix * vec4(ndc, depth, 1);
    vec3 at = clip.xyz / clip.w, v = normalize(f.eye - at), n = normal_rough.xyz, a, b;
    if (f.flat_height > 0.0) {
        vec4 behind = f.inverse_matrix * vec4(ndc, depth + 0.1, 1);
        v = normalize(behind.xyz / behind.w - at);
    }
    uint seed = stir(uint(pixel.x) + uint(pixel.y) * 8192u) ^ stir(f.number * 9781u + 5u);
    vec3 way = reflect(-v, n);
    if (rough > 0.08) {
        // A small facet that the eye can see, chosen as often as the surface shows it.
        sides(n, a, b);
        float alpha = rough * rough;
        vec3 local = normalize(vec3(alpha * dot(v, a), alpha * dot(v, b), max(dot(v, n), 0.01)));
        float turn = fract(dither(uvec2(pixel), f.number) + chance(seed) * 0.1) * 2.0 * PI, z = fma(1.0 - chance(seed) * 0.85, 1.0 + local.z, -local.z);
        float wide = sqrt(clamp(1.0 - z * z, 0.0, 1.0));
        vec3 h = vec3(wide * cos(turn), wide * sin(turn), z) + local;
        h = normalize(vec3(alpha * h.x, alpha * h.y, max(h.z, 1e-4)));
        way = reflect(-v, a * h.x + b * h.y + n * h.z);
    }
    if (dot(way, n) < 0.01) way = normalize(way + n * (0.02 - dot(way, n)));
    float off = texelFetch(textures[f.motion], pixel, 0).z;
    vec3 from = at + n * off, came;
    Hit hit;
    if (trace(f, from, way, 500.0, hit)) {
        Found p = found(f, hit, from, way);
        came = lit(f, p, way, seed, chance(seed) < 0.1);
        came = fog_between(f, came, from, way, hit.far, false);
        if ((f.number & 3u) == 3u && rough <= 0.25) {
            Instance inst = f.instances.at[hit.instance];
            Material hm = f.materials.at[inst.material];
            if (hm.image != 0u && (hm.flags & GROUND) == 0u) {
                float cur = tex_current_mip(f, hm.image);
                float want = clamp(1.0 + log2(1.0 + hit.far), 1.0, 6.0);
                uint rel = uint(clamp(int(floor(want - cur)) + 16, 0, 31));
                write_feedback(f, pixel, (hm.image << 8u) | rel);
            }
        }
    } else {
        came = fog_between(f, sky_seen(f, way, rough * 4.0), from, way, 1e5, true);
        hit.far = 1000.0;
    }
    if (f.water_count > 0u) {
        Wet wet = waters_between(f, from, way, hit.far, seed);
        came = came * wet.stays + wet.adds;
    }
    imageStore(images[push.to], pixel, vec4(min(came, vec3(6e4)), hit.far));
}
