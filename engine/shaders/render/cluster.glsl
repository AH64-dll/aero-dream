// Draws one visible cluster. ONLY_DEPTH leaves out whose it is, and HOLED takes along what decides about holes.
#include "render/frame.glsl"
layout(local_size_x = 64) in;
layout(triangles, max_vertices = 64, max_primitives = 124) out;

struct Drawn { uint instance; uint cluster; };
layout(buffer_reference, scalar) readonly buffer List { uvec3 groups; uint count; uvec3 holed_groups; uint holed; uvec4 draw; uvec4 holed_draw; Drawn at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; List list; uint view; } push;

#ifndef ONLY_DEPTH
layout(location = 0) perprimitiveEXT out uvec2 owner[];
#endif
#ifdef HOLED
layout(location = 1) perprimitiveEXT out uint material[];
layout(location = 2) out vec3 uv_alpha[];
#endif

void main() {
    // Groups come in rows of 256, so the last row has some with nothing to do.
    uint number = gl_WorkGroupID.x + gl_WorkGroupID.y * 256u;
#ifdef HOLED
    uint count = push.list.holed, at = push.frame.most_clusters - 1u - number;
#else
    uint count = push.list.count, at = number;
#endif
    if (number >= min(count, push.frame.most_clusters)) {
        SetMeshOutputsEXT(0, 0);
        return;
    }
    Drawn drawn = push.list.at[at];
    Instance instance = push.frame.instances.at[drawn.instance];
    Mesh mesh = push.frame.meshes.at[instance.mesh];
    Cluster cluster = mesh.clusters.at[drawn.cluster];
    SetMeshOutputsEXT(cluster.vertices, cluster.triangles);
    mat4 matrix = push.frame.views.at[push.view].matrix;
    uint i = gl_LocalInvocationIndex;
    if (i < cluster.vertices) {
        uint corner = mesh.corners.at[cluster.first_vertex + i];
        gl_MeshVerticesEXT[i].gl_Position = matrix * vec4(place(instance.rows, mesh.vertices.at[corner].position), 1);
#ifdef HOLED
        float alpha = uint64_t(mesh.colors) == 0 ? 1.0 : unpackUnorm4x8(mesh.colors.at[corner]).a;
        Vertex v = mesh.vertices.at[corner];
        uv_alpha[i] = vec3(laid(push.frame.materials.at[instance.material].flags, instance.rows, v), alpha);
#endif
    }
    for (uint t = i; t < cluster.triangles; t += 64) {
        uint three = mesh.triangles.at[cluster.first_triangle + t];
        gl_PrimitiveTriangleIndicesEXT[t] = uvec3(three & 255u, (three >> 8) & 255u, (three >> 16) & 255u);
#ifndef ONLY_DEPTH
        owner[t] = uvec2(drawn.instance + 1u, drawn.cluster << 7 | t);
#endif
#ifdef HOLED
        material[t] = instance.material;
#endif
    }
}
