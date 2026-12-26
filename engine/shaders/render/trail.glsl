// The band that something fast leaves behind. Matches crates/aero-render/src/trails.rs.
#include "render/frame.glsl"
struct Knot {
    vec3 at;
    float age;          // 0 is now, 1 is gone
    vec3 across;        // from one border to the other. 0 faces the camera
    float width;
};
// Between two knots the band bends in so many steps.
const uint STEPS = 4;
layout(buffer_reference, scalar) readonly buffer Knots { Knot at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Knots knots; vec4 color; uint count; float tail; } push;
