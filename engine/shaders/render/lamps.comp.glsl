#version 460
// Whether the sun reaches each pixel, and which part of the lamps' light: one ray to one lamp, chosen by how much it matters. What it finds
// and what would come without shadows go through the same filters, so that places without shadows have no noise.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/trace.glsl"
// How much light from a direction gets to a point, and on the far side of a waxy thing, how much of that comes out again.
float gets_to(Frame f, vec3 at, vec3 n, float off, vec3 way, float reach, bool is_far_side, uint own, float waxy) {
    vec3 from = at + n * off;
    float part = 1.0;
    if (is_far_side) {
        from = at - n * off;
        Hit hit;
        float thick = 0.0;
        // A leaf is as thin as paper. For anything else a ray looks how thick it is.
        if ((f.materials.at[f.instances.at[own].material].flags & HOLES) != 0u) return 0.8 * gets_through(f, from, way, reach);
        if (trace(f, from, way, reach, hit)) {
            // Something else is right behind it.
            if (hit.instance != own) return 0.0;
            thick = hit.far;
        }
        part = wanders(thick, waxy);
        if (part < 0.01) return 0.0;
        from += way * (thick + 2.0 * off);
        reach = max(reach - thick - 2.0 * off, 0.0);
    }
    return part * gets_through(f, from, way, reach);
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
        // Each pixel goes evenly over the face of a lamp or the sun, and its neighbours start elsewhere.
        vec2 even = fract(vec2(dither(uvec2(pixel), 0u), dither(uvec2(pixel.yx) + 71u, 0u)) + float(f.number & 4095u) * vec2(0.7548776662, 0.5698402910));
        float waxy = rich_at(f, pixel).waxy;
        if ((dot(n, f.sun) > 0.0 || waxy > 0.0) && f.sun.y > -0.05) {
            // Some point of the sun's face.
            vec3 a, b;
            sides(f.sun, a, b);
            float turn = even.x * 2.0 * PI, r = sqrt(even.y) * f.sun_size;
            vec3 way = normalize(f.sun + (a * cos(turn) + b * sin(turn)) * r);
            sun = gets_to(f, at, n, off, way, 1000.0, dot(n, f.sun) <= 0.0, own, waxy);
        }
        uvec2 near = lamps_near(f, at);
        float sum = 0.0, weight = 0.0;
        vec3 power = vec3(0);
        uint chosen = 0u;
        for (uint i = 0u; i < near.y; i++) {
            uint number = f.cells.list.at[near.x + i];
            vec3 l;
            float far;
            vec3 one = lamp_at(f.lights.at[number], at, l, far) * ((waxy > 0.0 ? taken(dot(n, l), waxy) : max(dot(n, l), 0.0)) + 0.02);
            float w = luminance(one);
            if (w <= 0.0) continue;
            sum += w;
            if (chance(seed) * sum < w) { chosen = number; weight = w; power = one; }
        }
        if (weight > 0.0) {
            whole = power * (sum / weight);
            Light light = f.lights.at[chosen];
            // Some point of the lamp, so that shadows get softer with distance.
            vec3 to = light.position - from, l = normalize(to), a, b;
            sides(l, a, b);
            float turn = even.x * 2.0 * PI, r = sqrt(even.y) * light.size;
            to += (a * cos(turn) + b * sin(turn)) * r;
            float far = length(to);
            // Things right at the lamp, like its own bulb, don't hide it.
            float reach = far - max(light.size * 1.5, 0.08);
            bool is_far_side = dot(n, l) <= 0.0 && waxy > 0.0;
            came = whole;
            if (reach > 0.0 || is_far_side) came *= gets_to(f, at, n, off, to / far, max(reach, 0.0), is_far_side, own, waxy);
        }
    }
    // The distance goes along, to tell later whether a pixel shows the same thing.
    float far = depth > 0.0 ? 1.0 / depth : 0.0;
    imageStore(images[push.came], pixel, vec4(min(came, vec3(6e4)), min(far, 6e4)));
    imageStore(images[push.sun], pixel, vec4(sun));
    imageStore(images[push.whole], pixel, vec4(min(whole, vec3(6e4)), 1));
}
