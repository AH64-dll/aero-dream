#version 460
// Puts what is out of focus into the picture.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint from; uint depth; uint to; float focus; float wide; uint unsharp; } push;

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.output_size)))) return;
    float own = abs(push.wide * f.output_size.y * (1.0 / push.focus - texelFetch(textures[push.depth], pixel, 0).r / f.near));
    vec4 soft = look_level(push.unsharp, SMOOTH_CLAMP, (vec2(pixel) + 0.5) / 2.0 / vec2(textureSize(textures[push.unsharp], 0)), 0.0);
    float part = max(smoothstep(0.6, 2.2, own), smoothstep(0.02, 0.15, soft.a));
    if (part <= 0.0) return;
    vec4 sharp = imageLoad(images[push.to], pixel);
    imageStore(images[push.to], pixel, vec4(mix(sharp.rgb, soft.rgb, part), sharp.a));
}
