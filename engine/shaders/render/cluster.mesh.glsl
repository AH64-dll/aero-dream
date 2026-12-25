#version 460
#extension GL_EXT_mesh_shader : require
// Draws one visible cluster.
#include "render/frame.glsl"
layout(local_size_x = 64) in;
layout(triangles, max_vertices = 64, max_primitives = 124) out;

struct Drawn { uint instance; uint cluster; };
layout(buffer_reference, scalar) readonly buffer List { uvec3 groups; uint count; Drawn at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; List list; uint view; } push;

layout(location = 0) perprimitiveEXT out uvec2 owner[];

void main() {
    // Groups come in rows of 256, so the last row has some with nothing to do.
    uint number = gl_WorkGroupID.x + gl_WorkGroupID.y * 256u;
    if (number >= min(push.list.count, push.frame.most_clusters)) {
        SetMeshOutputsEXT(0, 0);
        return;
    }
    Drawn drawn = push.list.at[number];
    Instance instance = push.frame.instances.at[drawn.instance];
    Mesh mesh = push.frame.meshes.at[instance.mesh];
    Cluster cluster = mesh.clusters.at[drawn.cluster];
    SetMeshOutputsEXT(cluster.vertices, cluster.triangles);
    mat4 matrix = push.frame.views.at[push.view].matrix;
    uint i = gl_LocalInvocationIndex;
    if (i < cluster.vertices) {
        vec3 p = mesh.vertices.at[mesh.corners.at[cluster.first_vertex + i]].position;
        gl_MeshVerticesEXT[i].gl_Position = matrix * vec4(place(instance.rows, p), 1);
    }
    for (uint t = i; t < cluster.triangles; t += 64) {
        uint three = mesh.triangles.at[cluster.first_triangle + t];
        gl_PrimitiveTriangleIndicesEXT[t] = uvec3(three & 255u, (three >> 8) & 255u, (three >> 16) & 255u);
        owner[t] = uvec2(drawn.instance + 1u, drawn.cluster << 7 | t);
    }
}
