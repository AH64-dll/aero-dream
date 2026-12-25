#version 460
#include "aero.glsl"
layout(local_size_x = 64) in;
layout(buffer_reference, scalar) buffer Numbers { uint v[]; };
layout(push_constant, scalar) uniform Push { Numbers from; Numbers to; uint count; } push;
void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i < push.count) push.to.v[i] = push.from.v[i] * push.from.v[i] + 1;
}
