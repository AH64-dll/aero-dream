// Draws one visible cluster. ONLY_DEPTH leaves out whose it is, and HOLED takes along what decides about holes.
#include "render/frame.glsl"
layout(local_size_x = 64) in;
layout(triangles, max_vertices = 64, max_primitives = 124) out;

const float OWN_HEAD = 0.34;

struct Drawn { uint instance; uint cluster; };
layout(buffer_reference, scalar) readonly buffer List { uvec3 groups; uint count; uvec3 holed_groups; uint holed; Drawn at[]; };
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
        Vertex one = mesh.vertices.at[corner];
        gl_MeshVerticesEXT[i].gl_Position = matrix * vec4(in_wind(push.frame, instance, place(instance.rows, one.position), one.uv, push.frame.leaf_time), 1);
#ifdef HOLED
        float alpha = uint64_t(mesh.colors) == 0 ? 1.0 : unpackUnorm4x8(mesh.colors.at[corner]).a;
        uv_alpha[i] = vec3(one.uv, alpha);
#endif
    }
    // Nobody sees the own head, only its shadow and its mirror image.
    bool is_own = push.view == 0u && instance.entity + 1u == push.frame.own;
    for (uint t = i; t < cluster.triangles; t += 64) {
        uint three = mesh.triangles.at[cluster.first_triangle + t];
        uvec3 corners = uvec3(three & 255u, (three >> 8) & 255u, (three >> 16) & 255u);
        if (is_own) {
            vec3 at = place(instance.rows, mesh.vertices.at[mesh.corners.at[cluster.first_vertex + corners.x]].position);
            if (distance(at, push.frame.eye) < OWN_HEAD) {
                corners = uvec3(0u);
            }
        }
        gl_PrimitiveTriangleIndicesEXT[t] = corners;
#ifndef ONLY_DEPTH
        owner[t] = uvec2(drawn.instance + 1u, drawn.cluster << 7 | t);
#endif
#ifdef HOLED
        material[t] = instance.material;
#endif
    }
}
