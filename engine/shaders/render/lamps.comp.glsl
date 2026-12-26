#version 460
// Whether the sun reaches each pixel, and which part of the lamps' light: one ray to one lamp, chosen by how much it matters. What it finds
// and what would come without shadows go through the same filters, so that places without shadows have no noise.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/trace.glsl"
// How much light from a direction comes out at a point on the far side of a waxy thing.
float gets_out(Frame f, vec3 at, vec3 n, float off, vec3 way, float reach, uint own, float waxy) {
    vec3 from = at - n * off;
    Hit hit;
    float thick = 0.0;
    if (trace(f, from, way, reach, hit)) {
        // Something else is right behind it.
        if (hit.instance != own) return 0.0;
        thick = hit.far;
    }
    float light = wanders(thick, waxy);
    if (light < 0.01) return 0.0;
    return light * gets_through(f, from + way * (thick + 2.0 * off), way, max(reach - thick - 2.0 * off, 0.0));
}

layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint came; uint whole; uint sun; } push;

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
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
            sun = dot(n, f.sun) > 0.0 ? gets_through(f, from, way, 1000.0) : gets_out(f, at, n, off, way, 1000.0, own, waxy);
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
            if (dot(n, l) > 0.0 || waxy <= 0.0) came = reach <= 0.0 ? whole : whole * gets_through(f, from, to / far, reach);
            else came = whole * gets_out(f, at, n, off, to / far, max(reach, 0.0), own, waxy);
        }
    }
    // The distance goes along, to tell later whether a pixel shows the same thing.
    float far = depth > 0.0 ? 1.0 / depth : 0.0;
    imageStore(images[push.came], pixel, vec4(min(came, vec3(6e4)), min(far, 6e4)));
    imageStore(images[push.sun], pixel, vec4(sun));
    imageStore(images[push.whole], pixel, vec4(min(whole, vec3(6e4)), 1));
}
