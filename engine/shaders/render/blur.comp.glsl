#version 460
// Smears what moves along its way, as an open shutter does. What stands still in front of it stays sharp.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint fastest; uint from; uint depth; uint to; float longer; uint pad; } push;

const int STEPS = 12;
const float LONGEST = 32.0;

// Whether something that is smeared by so many pixels reaches this far.
float reaches(float fast, float gap) { return clamp(fast * 0.5 - gap + 1.0, 0.0, 1.0); }

vec2 speed(ivec2 pixel) {
    Frame f = push.frame;
    ivec2 p = min(ivec2((vec2(pixel) + 0.5) * f.size / f.output_size), ivec2(f.size) - 1);
    vec2 v = texelFetch(textures[f.motion], p, 0).xy * f.output_size * push.longer;
    return v * min(1.0, LONGEST / max(length(v), 1e-3));
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy), end = ivec2(f.output_size) - 1;
    if (any(greaterThan(pixel, end))) return;
    float turned = dither(uvec2(pixel), 0u) - 0.5;
    // Borders of the squares are not straight, so that nobody sees them.
    ivec2 square = clamp(ivec2((vec2(pixel) + turned * 12.0) / 32.0), ivec2(0), textureSize(textures[push.fastest], 0) - 1);
    vec2 most = texelFetch(textures[push.fastest], square, 0).xy;
    if (dot(most, most) < 0.5) return;
    // Smooth edges belong to what is in front.
    ivec2 front_most = pixel;
    float depth = texelFetch(textures[push.depth], pixel, 0).r;
    for (int i = 0; i < 4; i++) {
        ivec2 p = clamp(pixel + ivec2(i & 1, i >> 1) * 2 - 1, ivec2(0), end);
        float d = texelFetch(textures[push.depth], p, 0).r;
        if (d > depth) { depth = d; front_most = p; }
    }
    float far = 1.0 / max(depth, 1e-6), fast = length(speed(front_most));
    vec3 middle = texelFetch(textures[push.from], pixel, 0).rgb;
    // Less for what is very bright, or its samples would show as dots.
    middle /= 1.0 + luminance(middle);
    vec3 sum = vec3(0);
    for (int i = 0; i < STEPS; i++) {
        vec2 off = most * ((float(i) + 0.5 + turned) / float(STEPS) - 0.5);
        ivec2 p = clamp(pixel + ivec2(round(off)), ivec2(0), end);
        float there = 1.0 / max(texelFetch(textures[push.depth], p, 0).r, 1e-6), its = length(speed(p)), gap = length(off);
        // Either it is in front and smeared over this pixel, or this pixel is smeared and shows what is behind it.
        float front = clamp(0.5 + 10.0 * (far - there) / min(far, there), 0.0, 1.0);
        float w = min(front * reaches(its, gap) + (1.0 - front) * reaches(fast, gap), 1.0);
        vec3 c = texelFetch(textures[push.from], p, 0).rgb;
        sum += mix(middle, c / (1.0 + luminance(c)), w);
    }
    vec3 c = sum / float(STEPS);
    imageStore(images[push.to], pixel, vec4(c / max(1.0 - luminance(c), 1e-3), 1));
}
