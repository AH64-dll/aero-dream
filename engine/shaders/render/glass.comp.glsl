#version 460
// What is seen through glass: for each of its pixels one path that bends where it goes in and out, until it meets
// something solid. What glass mirrors is there already.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#ifdef RAYS
#include "render/trace.glsl"
#include "render/water.glsl"
#include "render/water_ray.glsl"
#endif
#include "render/fog.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; } push;

const float BENDS = 1.5;    // how much slower light is in glass

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    uint owner = texelFetch(texture_ids[f.visible], pixel, 0).x;
    if (owner == 0u) return;
    Instance instance = f.instances.at[owner - 1u];
    Material m = f.materials.at[instance.material];
    if (m.clear <= 0.0) return;
    vec2 ndc = (vec2(pixel) + 0.5) / f.size * 2.0 - 1.0;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    vec4 clip = f.inverse_matrix * vec4(ndc, depth, 1);
    vec3 at = clip.xyz / clip.w, start = at - f.eye;
    if (f.flat_height > 0.0) {
        vec4 front = f.inverse_matrix * vec4(ndc, depth + 0.1, 1);
        start = at - front.xyz / front.w;
    }
    float far = length(start);
    vec3 way = start / far;
    vec4 normal_rough = texelFetch(textures[f.normal], pixel, 0);
    vec3 n = normal_rough.xyz, seen, tint = sqrt(m.color.rgb);
    float nv = max(-dot(way, n), 0.0), keeps = 1.0 - (0.04 + 0.96 * pow(1.0 - nv, 5.0));
    uint glassType = (m.flags >> 8u) & 255u;
    bool sheet = glassType == 7u;
    bool acrylic = glassType == 6u;
    // Thin walls have nearly parallel faces. A ray emerges in its incident
    // direction. A water-filled acrylic volume has a lower ratio than solid glass.
    float ratio = acrylic ? 1.335 : BENDS;
    vec3 first_way = way;
#ifdef RAYS
    uint seed = stir(uint(pixel.x) + uint(pixel.y) * 8192u) ^ stir(f.number * 9781u + 23u);
    float off = 0.001 + 0.0005 * far;
    vec3 from = at - n * off, take = tint;
    if (!sheet) way = refract(way, n, 1.0 / ratio);
    if (normal_rough.w > 0.08) {
        // Frosted glass spreads what comes through.
        vec3 a, b;
        sides(way, a, b);
        // Each pixel goes evenly over all ways in time, and its neighbours start elsewhere.
        vec2 even = fract(vec2(dither(uvec2(pixel), 0u), dither(uvec2(pixel.yx) + 37u, 0u)) + float(f.number & 4095u) * vec2(0.7548776662, 0.5698402910));
        float turn = even.x * 2.0 * PI, r = normal_rough.w * normal_rough.w * sqrt(even.y);
        way = normalize(way + (a * cos(turn) + b * sin(turn)) * r);
    }
    vec3 added = vec3(0);
    bool inside = !sheet, is_met = false;
    Found p;
    for (int i = 0; i < 8; i++) {
        Hit hit;
        is_met = trace_to(f, from, way, 1000.0, true, hit);
        if (f.water_count > 0u) {
            Wet wet = waters_between(f, from, way, hit.far, seed);
            added += take * wet.adds;
            take *= wet.stays;
        }
        if (!is_met) break;
        p = found(f, hit, from, way);
        Material other = f.materials.at[f.instances.at[hit.instance].material];
        bool same = hit.instance == owner - 1u;
        // A sheet without a back never lets go of the light, so whatever else comes first ends the inside too.
        if (inside && !same) { inside = false; way = first_way; }
        if (other.clear <= 0.0) break;
        if (((other.flags >> 8u) & 255u) == 7u) {
            take *= sqrt(other.color.rgb) * other.clear;
            from = p.at + way * off;
            inside = false;
            continue;
        }
        take *= sqrt(p.color);
        ratio = ((other.flags >> 8u) & 255u) == 6u ? 1.335 : BENDS;
        // Its normal looks to where the light comes from.
        vec3 on = refract(way, p.normal, inside ? BENDS : 1.0 / BENDS), old = way;
        if (on == vec3(0)) {
            way = reflect(way, p.normal);
            from = p.at + p.face * off;
        } else {
            way = on;
            inside = !inside;
            owner = hit.instance + 1u;
            from = p.at - p.face * off;
            if (inside) first_way = old;
        }
    }
    seen = added + take * (is_met ? lit(f, p, way, seed, chance(seed) < 0.1) : fog_between(f, sky_seen(f, way, 0.0), from, way, 1e5, true));
#else
    seen = tint * tint * sky_look(f, way, 0.0).rgb * f.sky_light;
#endif
    // Filter reflected caustic spikes through the blue acrylic of the tunnel.
    if (acrylic) {
        float energy=max(0.0,luminance(seen));
        seen *= (1.0 + 0.20*energy)/(1.0+0.46*energy);
    }
    // One path stands for many, so a spark on it isn't believed as a whole.
    seen *= min(1.0, 12.0 / (eye_now(f) * luminance(seen) + 1e-6));
    if (f.flat_height <= 0.0) seen *= exp(-fog_sum(f, f.eye.y, at.y, far));
    imageStore(images[push.to], pixel, vec4(min(seen, vec3(6e4)), keeps * m.clear));
}
