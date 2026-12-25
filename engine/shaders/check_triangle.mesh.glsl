#version 460
#extension GL_EXT_mesh_shader : require
#include "aero.glsl"
layout(local_size_x = 1) in;
layout(triangles, max_vertices = 3, max_primitives = 1) out;
layout(push_constant, scalar) uniform Push { vec4 color; float size; } push;
void main() {
    SetMeshOutputsEXT(3, 1);
    float s = push.size;
    gl_MeshVerticesEXT[0].gl_Position = vec4(-s, s, 0.5, 1);
    gl_MeshVerticesEXT[1].gl_Position = vec4(s, s, 0.5, 1);
    gl_MeshVerticesEXT[2].gl_Position = vec4(-s, -s, 0.5, 1);
    gl_PrimitiveTriangleIndicesEXT[0] = uvec3(0, 1, 2);
}
