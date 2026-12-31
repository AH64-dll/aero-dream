#version 460
// Exposure, lines around things, glow, tones and colours, in one pass over the picture.
#include "render/plain_finish.glsl"
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 shown;

// Keeps colours in very bright light, and bends into white as film does. The same as in finish.comp.
vec3 tones(vec3 c) {
    const mat3 into = mat3(0.842479062, 0.0423282423, 0.0423756950, 0.0784335999, 0.878468636, 0.0784336, 0.0792237451, 0.0791661274, 0.879142973);
    const mat3 out_of = mat3(1.19687900, -0.0528968517, -0.0529716355, -0.0980208811, 1.15190312, -0.0980434501, -0.0990297440, -0.0989611768, 1.15107367);
    c = into * c;
    c = clamp((log2(max(c, vec3(1e-10))) + 12.47393) / 16.5, 0.0, 1.0);
    vec3 c2 = c * c, c4 = c2 * c2;
    c = 15.5 * c4 * c2 - 40.14 * c4 * c + 31.96 * c4 - 6.868 * c2 * c + 0.4298 * c2 + 0.1191 * c - 0.00232;
    c = pow(max(c, vec3(0)), vec3(1.18));
    float grey = luminance(c);
    c = max(grey + (c - grey) * 1.12, vec3(0));
    c = out_of * c;
    return pow(max(c, vec3(0)), vec3(2.2));
}
vec3 for_screens(vec3 c) { return mix(c * 12.92, 1.055 * pow(max(c, vec3(0)), vec3(1.0 / 2.4)) - 0.055, step(vec3(0.0031308), c)); }

float depth_at(ivec2 p) { return texelFetch(textures[push.depth], clamp(p, ivec2(0), ivec2(push.size) - 1), 0).r; }

void main() {
    Frame f = push.frame;
    vec2 at = uv * push.size;
    ivec2 pixel = ivec2(at);
    vec3 c;
    if (push.size == push.output_size) c = texelFetch(textures[push.color], pixel, 0).rgb;
    else c = textureLod(sampler2D(textures[push.color], samplers[SMOOTH_CLAMP]), min(at, push.size - 0.5) / push.room, 0.0).rgb;
    if (push.line > 0.0) {
        // Depth is even over any flat face, so what differs from the mean of two sides is an edge or a crease.
        int o = max(int(push.line + 0.5), 1);
        float here = depth_at(pixel);
        float a = depth_at(pixel + ivec2(o, 0)), b = depth_at(pixel - ivec2(o, 0)), d = depth_at(pixel + ivec2(0, o)), e = depth_at(pixel - ivec2(0, o));
        // On the thing in front only, or every line would be there twice.
        float off = max(2.0 * here - a - b, 2.0 * here - d - e) / max(here, 1e-7);
        float drawn = here <= 0.0 ? 0.0 : smoothstep(0.02, 0.06, off);
        c = mix(c, push.ink * c * 0.15 + push.ink, drawn);
    }
    if (push.glow != 0u) c += textureLod(sampler2D(textures[push.glow], samplers[SMOOTH_CLAMP]), uv, 0.0).rgb * f.bloom_part;
    c *= exposed(push.meter.light, f.exposure);
    c *= mix(vec3(1), f.warmth > 0.0 ? vec3(1.12, 1.0, 0.82) : vec3(0.86, 0.98, 1.16), abs(f.warmth));
    vec2 from_middle = (uv - 0.5) * vec2(push.output_size.x / push.output_size.y, 1.0);
    float off = 1.0 + dot(from_middle, from_middle);
    c *= mix(1.0, 1.0 / (off * off), f.vignette);
    c = tones(c);
    if (f.contrast != 1.0) c = pow(c / 0.18, vec3(f.contrast)) * 0.18;
    c = max(mix(vec3(luminance(c)), c, f.saturation), vec3(0));
    c = for_screens(c);
    float n = dither(uvec2(gl_FragCoord.xy), f.number) - 0.5;
    c += n * f.grain * 0.12 + n / 255.0;
    shown = vec4(clamp(c, 0.0, 1.0) * f.fade, 1);
}
