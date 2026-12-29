#version 460
// A square of water with all the small waves that the wind makes, which repeats: their slope along X and Z, and its square.
// See `water_ripples_once` in water.glsl.
#extension GL_EXT_buffer_reference : require
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
// Radians per metre along X and Z, the slope at its steepest, and where it is now.
layout(buffer_reference, scalar) readonly buffer Ripples { vec4 at[]; };
layout(push_constant, scalar) uniform Push { Ripples waves; uint to; uint count; uint side; float wide; } push;

void main() {
    uvec2 pixel = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(pixel, uvec2(push.side)))) return;
    vec2 p = (vec2(pixel) + 0.5) * (push.wide / float(push.side)), slope = vec2(0);
    for (uint i = 0u; i < push.count; i++) {
        vec4 wave = push.waves.at[i];
        vec2 way = wave.xy / dot(wave.xy, wave.xy);
        float steep = cos(dot(wave.xy, p) + wave.w) * wave.z;
        slope += wave.xy * (steep * inversesqrt(dot(wave.xy, wave.xy)));
        // Each drags those that ride on it along, which makes crests sharper than troughs.
        p -= way * (steep * 1.8);
    }
    imageStore(images[push.to], ivec2(pixel), vec4(slope, dot(slope, slope), 1));
}
