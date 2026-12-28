#version 460
// A corner of a blade of grass, for cards without mesh shaders. An instance is a group with room for 96 triangles.
layout(location = 0) out vec3 out_color;
layout(location = 1) out vec3 out_normal;
layout(location = 2) out vec2 out_motion;
layout(location = 3) out vec3 out_backlit;

vec4 places[5];
vec3 colors[5], normals[5], backlits[5];
vec2 motions[5];
uvec3 threes[3];
#define PLACE(k) places[k]
#define COLOR(k) colors[k]
#define NORMAL(k) normals[k]
#define MOTION(k) motions[k]
#define BACKLIT(k) backlits[k]
#define THREE(k, corners) threes[k] = corners
#include "render/plant_grass.glsl"

void main() {
    uint square = square_of(uint(gl_InstanceIndex));
    uint three = uint(gl_VertexIndex) / 3u, each = is_far_square(square) ? 1u : 3u;
    // Far groups have 64 blades of one triangle, and leave the rest of the room empty.
    if (each == 1u && three >= 64u) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        out_color = vec3(0.0); out_normal = vec3(0.0, 1.0, 0.0); out_motion = vec2(0.0); out_backlit = vec3(0.0);
        return;
    }
    blade(square, three / each);
    uint k = threes[three % each][uint(gl_VertexIndex) % 3u];
    gl_Position = places[k];
    out_color = colors[k]; out_normal = normals[k]; out_motion = motions[k]; out_backlit = backlits[k];
}
