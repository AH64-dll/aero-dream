#version 460
// From light to a picture for a screen: exposure, bloom, tones and colours.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(buffer_reference, scalar) buffer Meter { float light; float pad[3]; };
layout(push_constant, scalar) uniform Push { Frame frame; Meter meter; uint to; float seconds; } push;

// Keeps colours in very bright light, and bends into white as film does.
vec3 tones(vec3 c) {
    const mat3 into = mat3(0.842479062, 0.0423282423, 0.0423756950, 0.0784335999, 0.878468636, 0.0784336, 0.0792237451, 0.0791661274, 0.879142973);
    const mat3 out_of = mat3(1.19687900, -0.0528968517, -0.0529716355, -0.0980208811, 1.15190312, -0.0980434501, -0.0990297440, -0.0989611768, 1.15107367);
    c = into * c;
    c = clamp((log2(max(c, vec3(1e-10))) + 12.47393) / 16.5, 0.0, 1.0);
    vec3 c2 = c * c, c4 = c2 * c2;
    c = 15.5 * c4 * c2 - 40.14 * c4 * c + 31.96 * c4 - 6.868 * c2 * c + 0.4298 * c2 + 0.1191 * c - 0.00232;
    // A little more punch than the plain curve.
    c = pow(max(c, vec3(0)), vec3(1.18));
    float grey = luminance(c);
    c = max(grey + (c - grey) * 1.12, vec3(0));
    c = out_of * c;
    return pow(max(c, vec3(0)), vec3(2.2));
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (pixel == ivec2(0)) {
        // The eye gets used to the light in the middle of the picture. One pixel does it for the next frame.
        float sum = 0.0, weights = 0.0;
        for (int y = 0; y < 8; y++) {
            for (int x = 0; x < 8; x++) {
                vec2 uv = (vec2(x, y) + 0.5) / 8.0;
                float w = exp(-3.0 * dot(uv - 0.5, uv - 0.5));
                sum += w * log2(max(luminance(look_level(f.bloom, SMOOTH_CLAMP, uv, 4.0).rgb), 1e-4));
                weights += w;
            }
        }
        float light = sum / weights, old = push.meter.light;
        push.meter.light = (f.flags & FIRST_FRAME) != 0u ? light : mix(old, light, 1.0 - exp(-push.seconds * (light > old ? 3.0 : 1.2)));
    }
    if (any(greaterThanEqual(pixel, ivec2(f.output_size)))) return;
    vec2 uv = (vec2(pixel) + 0.5) / f.output_size;
    vec3 c = texelFetch(textures[f.resolved], pixel, 0).rgb;
    // Gives back the detail that joining frames has softened.
    vec3 around = vec3(0);
    ivec2 end = ivec2(f.output_size) - 1;
    for (int i = 0; i < 4; i++) {
        ivec2 o = ivec2(i < 2 ? i * 2 - 1 : 0, i < 2 ? 0 : i * 2 - 5);
        around += texelFetch(textures[f.resolved], clamp(pixel + o, ivec2(0), end), 0).rgb;
    }
    around *= 0.25;
    float a = luminance(c), b = luminance(around);
    float more = clamp((a - b) / max(min(a, b), 1e-3) * 0.35, -0.12, 0.12);
    c *= 1.0 + more;
    c = mix(c, look_level(f.bloom, SMOOTH_CLAMP, uv, 0.0).rgb, f.bloom_part * 0.35);
    // Middle grey, but nights stay darker than days.
    float seen = push.meter.light;
    float target = -1.35 + clamp(seen - 3.0, -8.0, 4.0) * 0.14;
    c *= exp2(clamp(target - seen, -14.0, 8.0) + f.exposure);
    c *= mix(vec3(1), f.warmth > 0.0 ? vec3(1.12, 1.0, 0.82) : vec3(0.86, 0.98, 1.16), abs(f.warmth));
    vec2 from_middle = (uv - 0.5) * vec2(f.output_size.x / f.output_size.y, 1.0);
    c *= mix(1.0, 1.0 / pow(1.0 + dot(from_middle, from_middle), 2.0), f.vignette);
    c = tones(c);
    c = pow(c / 0.18, vec3(f.contrast)) * 0.18;
    c = max(mix(vec3(luminance(c)), c, f.saturation), vec3(0));
    c = mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c));
    float n = dither(uvec2(pixel), f.number) - 0.5;
    c += n * f.grain * 0.12 + n / 255.0;
    imageStore(images[push.to], pixel, vec4(clamp(c, 0.0, 1.0) * f.fade, 1));
}
