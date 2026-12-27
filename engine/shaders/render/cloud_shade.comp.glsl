#version 460
// How much sunlight clouds let through, on a map of the plane where they begin, which repeats around the camera.
#include "render/frame.glsl"
#include "render/clouds.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; Clouds clouds; uint to; uint turn; uint whole; float dark; vec2 middle; } push;

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (push.whole == 0u) pixel = pixel * 4 + ivec2((push.turn * 7u) & 3u, ((push.turn * 7u) >> 2) & 3u);
    if (any(greaterThanEqual(pixel, ivec2(SHADE_SIZE)))) return;
    // The one of its repeats that is nearest to the camera.
    vec2 at = (vec2(pixel) + 0.5) * SHADE_CELL;
    float wide = float(SHADE_SIZE) * SHADE_CELL;
    at += round((push.middle - at) / wide) * wide;
    vec3 way = normalize(vec3(f.sun.x, max(f.sun.y, 0.12), f.sun.z));
    float far = (cloud_top(push.clouds) - CLOUDS_LOW) / way.y, gap = far / 12.0, sum = 0.0;
    for (int i = 0; i < 12; i++) sum += cloud_at(push.clouds, vec3(at.x, CLOUDS_LOW, at.y) + way * (gap * (float(i) + 0.5)), false) * gap;
    imageStore(images[push.to], pixel, vec4(1.0 - mix(push.dark, max(push.dark, 0.93), smoothstep(0.7, 1.0, push.clouds.cover)) * (1.0 - exp(-sum * 0.35))));
}
