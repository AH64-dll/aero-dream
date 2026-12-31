// Everything in one go, for computers without a graphics card. Matches plain_work.rs and plain.rs.
#include "render/frame.glsl"

struct Corner {
    vec4 clip;
    vec3 at;
    uint normal_xy, normal_z_glow;
    uint tone;      // roots of its colour, and how solid it is
    uint lamp;      // roots of the lamps' light, and how smooth it is
    vec2 uv;
    uint owner;
    uint image;
};
layout(buffer_reference, scalar) readonly buffer Corners { Corner at[]; };

// What is the same for the whole picture. Matches `Lit` in plain.rs.
layout(buffer_reference, scalar) readonly buffer Lit {
    vec4 shade_x, shade_y, shade_z;     // the world as the sun's map has it: 0 to 1 in all three
    vec4 still_x, still_y, still_z;     // the same for the map of things that never move
    vec3 eye; float bands;
    vec3 sun; float open;               // how bright a white floor under the open sky is
    vec3 sun_color; float shade_off;    // on a surface that faces the sun; metres to stay away from it when asking for shadows
    vec3 up; float fog;
    vec3 side; float fog_thins;
    vec3 down; uint shade;
    vec3 fog_own; uint still;
    vec3 fog_sun; float is_flat;
    vec3 along_x, along_z;              // what sides that look there get more than `side`
};
layout(push_constant, scalar) uniform Push { Frame frame; Lit lit; Corners corners; } push;

const float LAMP_MOST = 16.0;
