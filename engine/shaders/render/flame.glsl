// One body of flames. Matches crates/aero-render/src/flames.rs.
#include "render/frame.glsl"
layout(push_constant, scalar) uniform Push {
    Frame frame;
    uint noise;
    float seed;
    vec3 foot;
    float high;
    vec3 lean;
    float wide;
    vec3 color;
    float strength;
} push;
// How much wider than its foot the room is that flames can lick into.
const float ROOM = 1.9;
