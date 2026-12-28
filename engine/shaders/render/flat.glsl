// Flat things in the world or on the screen: pictures and letters. Matches crates/aero-render/src/flat.rs.
#include "render/frame.glsl"
struct Flat {
    vec3 corner;        // top left. On the screen, x and y go from 0 to 1
    uint image;
    vec3 across;        // to the right edge
    uint how;
    vec3 down;          // to the bottom edge
    float soft;         // width of a letter's outline, as a part of its distance field
    vec4 uv;            // of the top left and the bottom right
    vec4 color;
    vec4 edge;          // a letter's outline, or how far the lower right corner of a bent picture is moved
};
const uint ON_SCREEN = 1, LETTER = 2, SHARP = 4, LIT = 8, BENT = 16, PAINTED = 32;
layout(buffer_reference, scalar) readonly buffer Flats { Flat at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Flats flats; } push;
