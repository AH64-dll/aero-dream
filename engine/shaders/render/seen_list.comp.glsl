#version 460
// Puts what the screen shows into a short list, since most things of a large world aren't on it.
#include "render/frame.glsl"
layout(local_size_x = 64) in;
struct Sight { uint pixels; uint x; uint y; uint number; };
layout(buffer_reference, scalar) buffer Sights { uint count; uint pad[3]; Sight at[]; };
layout(push_constant, scalar) uniform Push { Sights from; Sights to; uint count; } push;
void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i >= push.count) return;
    Sight s = push.from.at[i];
    // A pixel or two is nothing that a person would notice.
    if (s.pixels < 3u) return;
    uint place = atomicAdd(push.from.count, 1u);
    s.number = i;
    push.to.at[place] = s;
}
