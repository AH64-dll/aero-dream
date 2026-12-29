#version 460
// Asks for the light at places that rays met: one more ray looks for the sun or one lamp, and probes say what comes from
// everywhere. Teaches it to the place's cell, and gives the mean to whoever sent the first ray. See known.glsl.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#define SOLID 4u
#include "render/trace.glsl"
#include "render/known.glsl"
layout(local_size_x = 64) in;
layout(buffer_reference, scalar) buffer Came { uvec2 at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Came probes; uint came; uint lean; } push;

void main() {
    Frame f = push.frame;
    Asks asks = Asks(f.asks);
    uint i = gl_GlobalInvocationID.x;
    if (i >= min(asks.count, f.most_asks)) return;
    Ask p = asks.at[i];
    vec3 normal = unfold_way(p.normal), face = unfold_way(p.face);
    vec4 color = unpackUnorm4x8(p.color);
    float waxy = color.a, away = distance(p.at, f.eye);
    // Packed ray offsets can move when another probe becomes visible.
    uint sample_id = (p.goal & IS_PROBE) != 0u ? p.way : p.goal;
    uint seed = stir(sample_id) ^ stir(f.number * 9781u + 31u);
    bool through;
    vec3 sun = open_sun(f, p.at, normal, waxy, through);

    // One lamp, chosen by how much it matters.
    uvec2 near = lamps_near(f, p.at);
    float sum = 0.0, far = 0.0, weight = 0.0;
    vec3 chosen = vec3(0), to = f.sun;
    for (uint k = 0u; k < near.y; k++) {
        vec3 l;
        float d;
        vec3 power = lamp_at(f.lights.at[f.cells.list.at[near.x + k]], p.at, l, d) * max(dot(normal, l), 0.0);
        float w = luminance(power);
        if (w <= 0.0) continue;
        sum += w;
        if (chance(seed) * sum < w) { chosen = power; to = l; far = d; weight = w; }
    }
    float suns = luminance(sun) > 0.0 ? (sum > 0.0 ? 0.5 : 1.0) : 0.0;
    bool is_sun = chance(seed) < suns;
    float gets_here = 0.0;
    if (is_sun || weight > 0.0) {
        vec3 from = p.at + face * ((0.002 + 0.0005 * away) * (is_sun && through ? -1.0 : 1.0));
        gets_here = gets_through(f, from, is_sun ? f.sun : to, is_sun ? 1000.0 : max(far - 0.05, 0.0), is_sun);
    }
    // One in ten rays keeps the probes awake that it needs, and one in five comes here.
    Around air = around(f, p.at, normal, face, chance(seed) < 0.4, chance(seed));
    vec3 other = arrives(air.r, air.g, air.b, normal);
    if (waxy > 0.0) other += waxy * arrives(air.r, air.g, air.b, -normal);
    if (!is_sun && weight > 0.0) other += chosen * (sum / weight * gets_here / PI / (1.0 - suns));

    uint count;
    vec4 known = known_at(f, p.slot < KNOWN && f.known.at[p.slot].key == p.key ? p.slot : KNOWN, count);
    float part = 1.0 / float(count + 1u);
    known.rgb = min(mix(known.rgb, other, part), vec3(6e4));
    if (is_sun) known.a = mix(known.a, gets_here, part);
    Winners owners = winners(f);
    if (p.slot < KNOWN && owners.at[p.slot] == priority_of(sample_id, f.number)) {
        uint next = p.slot + KNOWN;
        f.known.at[next].key = p.key;
        f.known.at[next].light[0] = packHalf2x16(known.rg);
        f.known.at[next].light[1] = packHalf2x16(known.ba);
        f.known.at[next].when = (f.number & 0xffffffu) << 8 | min(count + 1u, uint(KNOWN_LONGEST));
    }
    vec3 glow = vec3(unpackHalf2x16(p.glow[0]), unpackHalf2x16(p.glow[1]).x);
    vec3 came = min(glow + color.rgb * color.rgb * (sun * known.a + known.rgb), vec3(6e4));
    if ((p.goal & IS_PROBE) != 0u) {
        uint ray = p.goal & ~IS_PROBE;
        push.probes.at[ray].x = packHalf2x16(came.rg);
        push.probes.at[ray].y = packHalf2x16(vec2(came.b, unpackHalf2x16(push.probes.at[ray].y).y));
        return;
    }
    ivec2 small = ivec2(p.goal & 0xffffu, p.goal >> 16);
    float depth = texelFetch(textures[f.depth], small * 2, 0).r;
    imageStore(images[push.came], small, vec4(came, min(1.0 / depth, 6e4)));
    imageStore(images[push.lean], small, vec4(unfold_way(p.way) * luminance(came), 1));
}
