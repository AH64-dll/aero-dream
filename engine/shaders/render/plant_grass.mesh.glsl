#version 460
#extension GL_EXT_mesh_shader : require
// A group of blades of grass. See `plant_grass.glsl`.
layout(local_size_x = 32) in;
layout(triangles, max_vertices = 192, max_primitives = 96) out;

layout(location = 0) out vec3 out_color[];
layout(location = 1) out vec3 out_normal[];
layout(location = 2) out vec2 out_motion[];
layout(location = 3) out vec3 out_backlit[];

uint first_corner, first_three;
#define PLACE(k) gl_MeshVerticesEXT[first_corner + (k)].gl_Position
#define COLOR(k) out_color[first_corner + (k)]
#define NORMAL(k) out_normal[first_corner + (k)]
#define MOTION(k) out_motion[first_corner + (k)]
#define BACKLIT(k) out_backlit[first_corner + (k)]
#define THREE(k, corners) gl_PrimitiveTriangleIndicesEXT[first_three + (k)] = first_corner + corners
#include "render/plant_grass.glsl"

void main() {
    uint square = square_of(gl_WorkGroupID.x);
    bool is_far = is_far_square(square);
    uint each = is_far ? 2u : 1u;
    SetMeshOutputsEXT(is_far ? 192u : 160u, is_far ? 64u : 96u);
    for (uint e = 0u; e < each; e++) {
        uint lane = gl_LocalInvocationIndex * each + e;
        first_corner = lane * (is_far ? 3u : 5u);
        first_three = lane * (is_far ? 1u : 3u);
        blade(square, lane);
    }
}
