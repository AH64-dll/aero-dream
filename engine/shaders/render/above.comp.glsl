#version 460
// Looks down from the sky at a few places in each frame: what is under a roof stays dry.
#include "render/frame.glsl"
#include "render/bsdf.glsl"
#include "render/around.glsl"
#include "render/trace.glsl"
#include "render/air_noise.glsl"
#include "render/weather.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; uint turn; uint whole; } push;

void main() {
    Frame f = push.frame;
    ivec2 c = ivec2(gl_GlobalInvocationID.xy);
    // One place of each 8 by 8, and next time one far from it.
    uint turn = push.turn * 37u;
    if (push.whole == 0u) c = c * 8 + ivec2(turn & 7u, (turn >> 3) & 7u);
    // The place with this remainder that is around the eye now.
    ivec2 first = ivec2(floor(f.eye.xz / ABOVE_CELL)) - ABOVE / 2;
    ivec2 cell = first + ((c - first) & (ABOVE - 1));
    vec3 from = vec3((vec2(cell) + 0.5) * ABOVE_CELL, f.eye.y + 300.0).xzy;
    Hit hit;
    // Glass keeps rain off as well.
    bool is_met = trace_to(f, from, vec3(0, -1, 0), 1000.0, true, hit);
    imageStore(images[push.to], c, vec4(is_met ? from.y - hit.far : -1e6));
}
