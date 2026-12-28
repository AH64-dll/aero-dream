#version 460
// Light that reaches the fog in front of the eye: for each cell of a volume that widens with the view, one ray to the sun
// and one to a lamp, joined with those of the frames before.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#ifdef RAYS
#include "render/around.glsl"
#define SOLID 4u
#include "render/trace.glsl"
#endif
#include "render/fog.glsl"
layout(local_size_x = 4, local_size_y = 4, local_size_z = 4) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; uint before; uvec3 size; uint has_before; } push;

const float MOST = 12.0;    // frames that are joined

vec3 cell_at(Frame f, vec2 uv, float z) {
    // The matrix is moved by less than a pixel, but the volume isn't.
    vec4 clip = f.inverse_matrix * vec4((uv - f.jitter / f.size) * 2.0 - 1.0, f.near / z, 1);
    return clip.xyz / clip.w;
}

// Whether everything that this column and those next to it show is nearer than `z`.
bool is_hidden(Frame f, uvec2 column, float z) {
    vec2 size = vec2(textureSize(textures[f.pyramid], 0));
    vec2 low = (vec2(column) - 1.0) / vec2(push.size.xy) * size, high = (vec2(column) + 2.0) / vec2(push.size.xy) * size;
    float level = clamp(ceil(log2(max(high.x - low.x, high.y - low.y))), 0.0, float(f.pyramid_mips - 1u));
    ivec2 end = textureSize(textures[f.pyramid], int(level)) - 1;
    ivec2 a = clamp(ivec2(low / exp2(level)), ivec2(0), end), b = clamp(ivec2(high / exp2(level)), ivec2(0), end);
    float farthest = 1.0;
    for (int y = a.y; y <= b.y; y++) {
        for (int x = a.x; x <= b.x; x++) farthest = min(farthest, texelFetch(textures[f.pyramid], ivec2(x, y), int(level)).r);
    }
    return f.near / z < farthest;
}

float sun_reaches(Frame f, vec3 at) {
#ifdef RAYS
    return gets_through(f, at, f.sun, 1000.0);
#else
    for (uint i = 0u; i < 4u; i++) {
        vec4 clip = f.views.at[i + 1u].matrix * vec4(at, 1);
        vec3 p = vec3(clip.xy * 0.5 + 0.5, clip.z);
        if (any(lessThan(p, vec3(0.01, 0.01, 0))) || any(greaterThan(p, vec3(0.99, 0.99, 1)))) continue;
        return look_level(f.shadows, SHARP_CLAMP, (p.xy * f.cascades[i].z + vec2(i & 1u, i >> 1)) * 0.5, 0.0).r <= p.z ? 1.0 : 0.0;
    }
    return 1.0;
#endif
}

// How much of the open sky's light gets to a point in the air, from one probe near it.
// `is_guess` if that one wasn't refreshed yet.
float openness(Frame f, vec3 at, float open, inout uint seed, out bool is_guess) {
    is_guess = false;
#ifdef RAYS
    vec3 any_corner = vec3(chance(seed), chance(seed), chance(seed));
    for (uint grid = 0u; grid < 4u; grid++) {
        ivec3 cell = ivec3(floor(at / probe_gap(grid) - PROBE_SHIFT + any_corner)), corner = probe_corner(f, grid);
        if (any(lessThan(cell, corner)) || any(greaterThanEqual(cell, corner + PROBES))) continue;
        uint number = probe_number(grid, cell);
        // Without asking, a room would look open wherever no surface is near. Coarser ones would see past its walls.
        f.wanted.at[number] = f.number;
        Probe p = f.probes.at[number];
        uint times = p.place >> 24;
        if (p.key != probe_key(cell) || times == 0u) { is_guess = true; continue; }
        if (times == 255u) continue;
        vec4 r, g, b;
        probe_light(p, r, g, b);
        is_guess = is_guess || times < 2u;
        return clamp(luminance(vec3(r.x, g.x, b.x)) * 0.282095 / max(open, 1e-6), 0.0, 1.0);
    }
#endif
    return 1.0;
}

void main() {
    Frame f = push.frame;
    uvec3 cell = gl_GlobalInvocationID;
    if (any(greaterThanEqual(cell, push.size))) return;
    vec3 size = vec3(push.size);
    vec2 uv = (vec2(cell.xy) + 0.5) / size.xy;
    float first = fog_depth(float(cell.z) / size.z), last = fog_depth(float(cell.z + 1u) / size.z);
    if (cell.z > 0u && is_hidden(f, cell.xy, first)) {
        imageStore(image_volumes[push.to], ivec3(cell), vec4(0));
        return;
    }
    vec3 middle = cell_at(f, uv, fog_depth((float(cell.z) + 0.5) / size.z));
    // The same place in the last frame, if it was seen then.
    vec4 old = vec4(0);
    if (push.has_before != 0u) {
        vec4 clip = f.steady_before * vec4(middle, 1);
        vec3 there = vec3(clip.xy / clip.w * 0.5 + 0.5, fog_layer(max(clip.w, 0.0)));
        if (clip.w > 0.0 && all(greaterThan(there, vec3(0))) && all(lessThan(there, vec3(1)))) {
            old = textureLod(sampler3D(texture_volumes[push.before], samplers[SMOOTH_CLAMP]), there, 0.0);
            // Next to cells that nobody saw, the mix is too dark by just their part.
            ivec3 nearest = ivec3(there * size);
            old = texelFetch(texture_volumes[push.before], nearest, 0).a < 1.0 ? vec4(0) : old;
        }
    }
    // Those that are known well take turns, whole groups at once: a group is as slow as its slowest lane.
    uvec3 group = gl_WorkGroupID;
    if (old.a >= 6.0 && ((group.x + group.y * 3u + group.z * 5u + f.number) & ((f.flags & SPARE) != 0u ? 3u : 1u)) != 0u) {
        imageStore(image_volumes[push.to], ivec3(cell), old);
        return;
    }
    uint seed = stir(cell.x + cell.y * 512u + cell.z * 262144u) ^ stir(f.number * 9781u + 11u);
    float along = fract(dither(cell.xy, f.number) + float(cell.z) * 0.618034);
    vec3 at = cell_at(f, (vec2(cell.xy) + vec2(chance(seed), chance(seed))) / size.xy, max(mix(first, last, along), f.near));
    vec3 way = normalize(at - f.eye);

    vec3 open = fog_open(f);
    bool is_guess;
    vec3 light = open * openness(f, at, luminance(open) / max(luminance(f.fog_color), 1e-3), seed, is_guess);
    vec3 sunny = fog_sunny(f, way);
    if (f.sun.y > -0.05 && luminance(sunny) > 0.0) light += sunny * (sun_reaches(f, at) * cloud_shade(f, at));

    uvec2 near = lamps_near(f, at);
    float sum = 0.0, weight = 0.0, chosen_far = 0.0;
    vec3 power = vec3(0), chosen = vec3(0);
    for (uint i = 0u; i < near.y; i++) {
        vec3 l;
        float far;
        Light lamp = f.lights.at[f.cells.list.at[near.x + i]];
        // Right at a lamp the light would be too much for one cell.
        lamp.size = max(lamp.size, (last - first) * 0.5);
        vec3 one = lamp_at(lamp, at, l, far) * mix(fog_phase(0.0, 0.0), fog_phase(0.6, dot(way, l)), 0.4);
        float w = luminance(one);
        if (w <= 0.0) continue;
        sum += w;
        if (chance(seed) * sum < w) { weight = w; power = one; chosen = l; chosen_far = far - max(lamp.size * 1.5, 0.08); }
    }
    if (weight > 0.0) {
        float reaches = 1.0;
#ifdef RAYS
        if (chosen_far > 0.0) reaches = is_blocked(f, at, chosen, chosen_far) ? 0.0 : 1.0;
#endif
        light += f.fog_color * power * (sum / weight * reaches);
    }
    // A guess fills in where nothing is known, and is forgotten in the next frame.
    if (is_guess && old.a >= 1.0) light = old.rgb;
    float count = is_guess ? max(old.a, 0.5) : min(old.a + 1.0, MOST);
    imageStore(image_volumes[push.to], ivec3(cell), vec4(min(mix(old.rgb, light, min(1.0 / count, 1.0)), vec3(3e4)), count));
}
