#version 460
#include "aero.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { uint from; uint to; } push;
void main() {
    ivec2 p = ivec2(gl_GlobalInvocationID.xy);
    vec2 uv = (vec2(p) + 0.5) / vec2(imageSize(images[push.to]));
    imageStore(images[push.to], p, look_level(push.from, SMOOTH_CLAMP, uv, 0) * 2.0);
}
