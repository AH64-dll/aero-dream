#version 460
// Whether the sun reaches each pixel, and which part of the lamps' light: sample the strongest source separately. What it finds
// and what would come without shadows go through the same filters, so that places without shadows have no noise.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/trace.glsl"

// Light that wants to come from a direction. On the far side of a waxy thing it has to go through that first.
struct Coming { vec3 from; vec3 way; float reach; float part; bool looks; };

Coming coming(Frame f, vec3 at, vec3 n, float off, vec3 way, float reach, bool is_far_side, uint own) {
    // A leaf is as thin as paper. For anything else a ray looks how thick it is.
    bool is_leaf = is_far_side && (f.materials.at[f.instances.at[own].material].flags & HOLES) != 0u;
    return Coming(is_far_side ? at - n * off : at + n * off, way, reach, is_leaf ? 0.8 : 1.0, is_far_side && !is_leaf);
}

// How much of each gets there. There is one place in this program where a ray is followed, for all of its reasons: how thick
// something is, whether something is in the way, and whether glass is. With a place for each, all of them took twice as long.
const uint LOOKS = 0u, SOLIDS = 1u, PANES = 2u;
void follow(Frame f, inout Coming all[3], float off, uint own, float waxy) {
    for (uint step = 0u; step < 9u; step++) {
        uint i = step / 3u, why = step % 3u;
        if (all[i].reach <= 0.0 || all[i].part <= 0.0 || (why == LOOKS && !all[i].looks) || (why == PANES && (f.flags & GLASS) == 0u)) continue;
        rayQueryEXT ray;
        uint flags = why == LOOKS ? gl_RayFlagsNoneEXT : why == SOLIDS ? gl_RayFlagsTerminateOnFirstHitEXT : gl_RayFlagsTerminateOnFirstHitEXT | gl_RayFlagsOpaqueEXT;
        rayQueryInitializeEXT(ray, accelerationStructureEXT(f.rays), flags, why == PANES ? 2u : SOLID, all[i].from, 0.0, all[i].way, all[i].reach);
        while (rayQueryProceedEXT(ray)) {
            uint number = uint(rayQueryGetIntersectionInstanceCustomIndexEXT(ray, false)), triangle = uint(rayQueryGetIntersectionPrimitiveIndexEXT(ray, false));
            if ((why == LOOKS || !lets_light_by(f, number, triangle)) && is_solid(f, number, triangle, rayQueryGetIntersectionBarycentricsEXT(ray, false), false)) rayQueryConfirmIntersectionEXT(ray);
        }
        bool is_met = rayQueryGetIntersectionTypeEXT(ray, true) != gl_RayQueryCommittedIntersectionNoneEXT;
        if (why == LOOKS) {
            float thick = is_met ? rayQueryGetIntersectionTEXT(ray, true) : 0.0;
            all[i].part = wanders(thick, waxy);
            // Something else may be right behind it.
            if (all[i].part < 0.01 || (is_met && (uint(rayQueryGetIntersectionInstanceCustomIndexEXT(ray, true)) & 0x7fffffu) != own)) all[i].part = 0.0;
            all[i].from += all[i].way * (thick + 2.0 * off);
            all[i].reach = max(all[i].reach - thick - 2.0 * off, 0.0);
        } else if (is_met) {
            all[i].part *= why == SOLIDS ? 0.0 : 0.72;
        }
    }
}

Coming sampleLamp(Frame f, Light light, vec3 at, vec3 from, vec3 n, float off, float waxy, vec2 even, uint own) {
    // Some point of the lamp, so that shadows get softer with distance.
    vec3 to = light.position - from;
    if (dot(to,to)<1e-10) return Coming(from, n, 0.0, 1.0, false);
    vec3 l = normalize(to), a, b;
    sides(l, a, b);
    float turn = even.x * 2.0 * PI, r = sqrt(even.y) * light.size;
    to += (a * cos(turn) + b * sin(turn)) * r;
    float far = length(to);
    // Things right at the lamp, like its own bulb, don't hide it.
    float reach = far - max(light.size * 1.5, 0.08);
    bool is_far_side = dot(n, l) <= 0.0 && waxy > 0.0;
    if (reach <= 0.0 && !is_far_side) return Coming(from, n, 0.0, 1.0, false);
    return coming(f, at, n, off, to / far, max(reach, 0.0), is_far_side, own);
}

layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint came; uint whole; uint sun; } push;

void main() {
    Frame f = push.frame;
    ivec2 pixel = spare_of(f, ivec2(gl_GlobalInvocationID.xy));
    if ((f.flags & SPARE) != 0u) {
        ivec2 other = ivec2(pixel.x ^ 1, pixel.y);
        float there = other.x < int(f.size.x) && other.y < int(f.size.y) ? texelFetch(textures[f.depth], other, 0).r : 0.0;
        imageStore(images[push.came], other, vec4(0, 0, 0, there > 0.0 ? min(1.0 / there, 6e4) : 0.0));
        imageStore(images[push.whole], other, vec4(0));
    }
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    vec3 came = vec3(0), whole = vec3(0);
    float sun = 0.0;
    if (depth > 0.0) {
        vec2 ndc = (vec2(pixel) + 0.5) / f.size * 2.0 - 1.0;
        vec4 clip = f.inverse_matrix * vec4(ndc, depth, 1);
        vec3 at = clip.xyz / clip.w;
        vec3 n = texelFetch(textures[f.normal], pixel, 0).xyz;
        uint seed = stir(uint(pixel.x) + uint(pixel.y) * 8192u) ^ stir(f.number * 9781u);
        float off = texelFetch(textures[f.motion], pixel, 0).z;
        uint own = texelFetch(texture_ids[f.visible], pixel, 0).x - 1u;
        vec3 from = at + n * off;
        Coming none = Coming(at, n, 0.0, 0.0, false), all[3] = Coming[3](none, none, none);
        // Each pixel goes evenly over the face of a lamp or the sun, and its neighbours start elsewhere.
        vec2 even = fract(vec2(dither(uvec2(pixel), 0u), dither(uvec2(pixel.yx) + 71u, 0u)) + float(f.number & 4095u) * vec2(0.7548776662, 0.5698402910));
        float waxy = rich_at(f, pixel).waxy;
        if ((dot(n, f.sun) > 0.0 || waxy > 0.0) && f.sun.y > -0.05) {
            // Some point of the sun's face.
            vec3 a, b;
            sides(f.sun, a, b);
            float turn = even.x * 2.0 * PI, r = sqrt(even.y) * f.sun_size;
            vec3 way = normalize(f.sun + (a * cos(turn) + b * sin(turn)) * r);
            all[0] = coming(f, at, n, off, way, 1000.0, dot(n, f.sun) <= 0.0, own);
        }
        uvec2 near = lamps_near(f, at);
        float sum = 0.0, weight = 0.0;
        vec3 power = vec3(0);
        uint chosen = 0u;
        // Reserve one sample for the strongest light at this point. A bright
        // outdoor source hidden by a roof must not starve an indoor light.
        // Each displaced candidate enters the remaining reservoir exactly once.
        uint primary = 0u;
        float strongest = 0.0;
        vec3 direct = vec3(0);
        for (uint i = 0u; i < near.y; i++) {
            uint number = f.cells.list.at[near.x + i];
            vec3 l;
            float far;
            vec3 one = lamp_at(f.lights.at[number], at, l, far) * ((waxy > 0.0 ? taken(dot(n, l), waxy) : max(dot(n, l), 0.0)) + 0.02);
            float w = luminance(one);
            if (w <= 0.0) continue;
            if (w > strongest) {
                float prior = strongest;
                vec3 old = direct;
                uint previous = primary;
                strongest = w; direct = one; primary = number;
                if (prior == 0.0) continue;
                w = prior; one = old; number = previous;
            }
            sum += w;
            if (chance(seed) * sum < w) { chosen = number; weight = w; power = one; }
        }
        if (strongest > 0.0) {
            all[2] = sampleLamp(f, f.lights.at[primary], at, from, n, off, waxy, even, own);
        }
        if (weight > 0.0) {
            whole = power * (sum / weight);
            all[1] = sampleLamp(f, f.lights.at[chosen], at, from, n, off, waxy, even.yx, own);
        }
        follow(f, all, off, own, waxy);
        sun = all[0].part;
        came += whole * all[1].part + direct * all[2].part;
        whole += direct;
    }
    // The distance goes along, to tell later whether a pixel shows the same thing.
    float far = depth > 0.0 ? 1.0 / depth : 0.0;
    imageStore(images[push.came], pixel, vec4(min(came, vec3(6e4)), min(far, 6e4)));
    imageStore(images[push.sun], pixel, vec4(sun));
    imageStore(images[push.whole], pixel, vec4(min(whole, vec3(6e4)), 1));
}
