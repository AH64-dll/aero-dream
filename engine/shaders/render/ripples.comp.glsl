#version 460
// A square of water with all the small waves that the wind makes, which repeats: their slope along X and Z, and its square.
// See `water_ripples_once` in water.glsl.
#extension GL_EXT_buffer_reference : require
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
// Radians per metre along X and Z, the slope at its steepest, and where it is now. Then that slope along X and Z, and how far it
// drags others along.
struct Ripple { vec4 wave, pull; };
layout(buffer_reference, scalar) readonly buffer Ripples { Ripple at[]; };
layout(push_constant, scalar) uniform Push { Ripples waves; uint to; uint count; uint side; float wide; } push;

void main() {
    uvec2 pixel = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(pixel, uvec2(push.side)))) return;
    vec2 p = (vec2(pixel) + 0.5) * (push.wide / float(push.side)), slope = vec2(0);
    for (uint i = 0u; i < push.count; i++) {
        Ripple r = push.waves.at[i];
        float now = cos(dot(r.wave.xy, p) + r.wave.w);
        slope += r.pull.xy * now;
        // Each drags those that ride on it along, which makes crests sharper than troughs.
        p -= r.pull.zw * now;
    }
    imageStore(images[push.to], ivec2(pixel), vec4(slope, dot(slope, slope), 1));
}
