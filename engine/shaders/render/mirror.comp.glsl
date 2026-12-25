#version 460
// What smooth surfaces mirror: one ray for each of their pixels, spread as much as they are rough.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/trace.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; } push;

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    vec4 normal_rough = texelFetch(textures[f.normal], pixel, 0);
    float rough = normal_rough.w;
    if (depth <= 0.0 || rough > MIRROR_END) {
        imageStore(images[push.to], pixel, vec4(0));
        return;
    }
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
    uvec2 owner = texelFetch(texture_ids[f.visible], pixel, 0).xy;
    Instance instance = f.instances.at[owner.x - 1u];
    float off = 0.002 + 0.0007 * (f.flat_height > 0.0 ? f.flat_height : distance(at, f.eye)) + f.meshes.at[instance.mesh].ray_error * instance.size;
    vec3 from = at + n * off, came;
    Hit hit;
    if (trace(f, from, way, 500.0, hit)) {
        came = lit(f, found(f, hit, from, way), way, seed, chance(seed) < 0.1);
        if (f.fog > 0.0) came = mix(f.fog_color * luminance(sky_seen(f, vec3(0, 1, 0), 5.0)) * 1.5, came, exp(-hit.far * f.fog));
    } else {
        came = sky_seen(f, way, rough * 4.0);
        hit.far = 1000.0;
    }
    imageStore(images[push.to], pixel, vec4(min(came, vec3(6e4)), hit.far));
}
