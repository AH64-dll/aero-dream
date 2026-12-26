#version 460
// What a lens leaves out of focus, at every second pixel: each point becomes a disc, larger the further it is from the
// distance that is sharp. First the picture with the size of each point's disc, then all discs that reach a pixel, with
// how much of it is covered by those in front of the sharp distance.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint from; uint depth; uint to; float focus; float wide; uint pad; } push;

const int COUNT = 44;
// In pixels of this small picture.
const float LARGEST = 12.0;

void main() {
    Frame f = push.frame;
    ivec2 small = ivec2(gl_GlobalInvocationID.xy), end = (ivec2(f.output_size) + 1) / 2 - 1;
    if (any(greaterThan(small, end))) return;
    if (push.depth != 0u) {
        ivec2 last = ivec2(f.output_size) - 1;
        float nearest = 0.0;
        for (int i = 0; i < 4; i++) nearest = max(nearest, texelFetch(textures[push.depth], min(small * 2 + ivec2(i & 1, i >> 1), last), 0).r);
        // Below 0 in front of what is sharp. Depth is `near` over the distance.
        float own = clamp(push.wide * 0.5 * f.output_size.y * (1.0 / push.focus - nearest / f.near), -LARGEST, LARGEST);
        vec3 c = look_level(push.from, SMOOTH_CLAMP, (vec2(small) * 2.0 + 1.0) / f.output_size, 0.0).rgb;
        // Less for what is very bright, or its samples would show as dots.
        imageStore(images[push.to], small, vec4(c / (1.0 + luminance(c) * 0.2), own));
        return;
    }
    vec4 mine = texelFetch(textures[push.from], small, 0);
    float own = mine.a, turned = dither(uvec2(small), 0u);
    // What is in front of the sharp distance, and all else.
    vec4 front = vec4(0), rest = vec4(0);
    for (int i = 0; i < COUNT; i++) {
        // As many near the middle as far from it, for small discs. Those far out stand for more of the picture.
        float r = (float(i) + 0.5) / float(COUNT), a = float(i) * 2.39996323 + turned * 2.0 * PI, gap = r * LARGEST;
        ivec2 p = small + ivec2(round(gap * vec2(cos(a), sin(a))));
        if (any(lessThan(p, ivec2(0))) || any(greaterThan(p, end))) continue;
        vec4 c = texelFetch(textures[push.from], p, 0);
        // What is behind never spreads over something sharper in front of it, but shows where that is soft.
        float reach = c.a > own ? (own < 0.0 ? -own : min(c.a, own)) : abs(c.a);
        float w = smoothstep(-0.75, 0.75, reach - gap) / max(reach * reach, 0.25) * 2.0 * r;
        if (c.a < -0.5) front += vec4(c.rgb, 1) * w; else rest += vec4(c.rgb, 1) * w;
    }
    float w = 1.0 / max(own * own, 0.25) * float(COUNT) / (LARGEST * LARGEST) * 0.5;
    if (own < -0.5) front += vec4(mine.rgb, 1) * w; else rest += vec4(mine.rgb, 1) * w;
    // As many as a disc of that size has, if all of them were covered.
    float covers = rest.a <= 0.0 ? 1.0 : clamp(front.a * LARGEST * LARGEST / float(COUNT), 0.0, 1.0);
    vec3 sum = mix(rest.rgb / max(rest.a, 1e-6), front.rgb / max(front.a, 1e-6), covers);
    imageStore(images[push.to], small, vec4(sum / max(1.0 - luminance(sum) * 0.2, 1e-3), covers));
}
