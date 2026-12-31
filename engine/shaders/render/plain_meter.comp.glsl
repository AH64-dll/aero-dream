#version 460
// How bright the picture is, from a few hundred of its pixels. The next picture is as light as this one asks for.
#include "render/frame.glsl"
layout(local_size_x = 1) in;
layout(push_constant, scalar) uniform Push { Frame frame; Meter meter; uint color; vec2 size; float seconds; float metered; float adapt; } push;
const float SUNNY = 3.0; // see meter.comp

void main() {
    Frame f = push.frame;
    float light = SUNNY;
    if (push.metered > 0.0) {
        float sum = 0.0, weights = 0.0;
        for (int y = 0; y < 14; y++) for (int x = 0; x < 24; x++) {
            vec2 uv = (vec2(x, y) + 0.5) / vec2(24, 14);
            float w = exp(-3.0 * dot(uv - 0.5, uv - 0.5));
            // Each pixel by itself is darker in the mean of its roots than a soft picture is, by about so much.
            sum += w * log2(max(luminance(texelFetch(textures[push.color], ivec2(uv * push.size), 0).rgb), 1e-3));
            weights += w;
        }
        float seen = sum / weights + 0.35;
        seen += f.night * 1.3 * smoothstep(-2.5, -6.5, seen);
        light = mix(SUNNY, seen, push.metered);
    }
    if ((f.flags & FIRST_FRAME) != 0u) { push.meter.light = light; return; }
    float old = push.meter.light;
    push.meter.light = mix(old, light, 1.0 - exp(-push.seconds * push.adapt * (light > old ? 3.0 : 1.2)));
}
