// From light to a picture for a screen, as finish.comp makes it. Matches `FinishPush` in plain_finish.rs.
#include "render/frame.glsl"
layout(push_constant, scalar) uniform Push {
    Frame frame;
    Meter meter;
    uint color;
    uint depth;
    uint glow;
    vec2 size;      // what was drawn
    vec2 room;      // how large those images are
    vec2 output_size;
    float line;     // how wide lines are, in pixels
    vec3 ink;
    float eye_flat; // metres from top to bottom in a flat picture, or 0
} push;
