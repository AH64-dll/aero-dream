#version 460
// One invocation updates exposure before the entire image reads it.
#include "render/frame.glsl"
layout(local_size_x = 1, local_size_y = 1) in;
layout(push_constant, scalar) uniform Push { Frame frame; Meter meter; uint to; float seconds; float rows; float colors; float sparkle; float flare; float even; float metered; float adapt; } push;

// What a sunny day measures. A camera that doesn't follow the light always sees this.
const float SUNNY = 3.0;

void main() {
    Frame f = push.frame;
    float sum = 0.0, weights = 0.0;
    for (int y = 0; y < 8; y++) {
        for (int x = 0; x < 8; x++) {
            vec2 uv = (vec2(x, y) + 0.5) / 8.0;
            float w = exp(-3.0 * dot(uv - 0.5, uv - 0.5));
            sum += w * log2(max(luminance(look_level(f.bloom, SMOOTH_CLAMP, uv, 4.0).rgb), 1e-4));
            weights += w;
        }
    }
    float seen = sum / weights;
    // Eyes know that it is night: what only the moon lights stays dark, and lamps shine in it.
    seen += f.night * 1.3 * smoothstep(-2.5, -6.5, seen);
    float light = mix(SUNNY, seen, push.metered);
    if ((f.flags & FIRST_FRAME) != 0u) {
        push.meter.light = light;
        return;
    }
    float old = push.meter.light;
    push.meter.light = mix(old, light, 1.0 - exp(-push.seconds * push.adapt * (light > old ? 3.0 : 1.2)));
}
