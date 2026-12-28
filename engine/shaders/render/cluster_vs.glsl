// What `cluster.glsl` does, for cards without mesh shaders: an instance is a cluster, and has room for 124 triangles.
#include "render/frame.glsl"

struct Drawn { uint instance; uint cluster; };
layout(buffer_reference, scalar) readonly buffer List {
    uvec3 groups; uint count;
    uvec3 holed_groups; uint holed;
    uvec4 draw; uvec4 holed_draw;
    Drawn at[];
};
layout(push_constant, scalar) uniform Push { Frame frame; List list; uint view; } push;

#ifndef ONLY_DEPTH
layout(location = 0) flat out uvec2 owner;
#endif
#ifdef HOLED
layout(location = 1) flat out uint material;
layout(location = 2) out vec3 uv_alpha;
#endif

void main() {
    uint number = uint(gl_InstanceIndex);
#ifdef HOLED
    uint count = push.list.holed, at = push.frame.most_clusters - 1u - number;
#else
    uint count = push.list.count, at = number;
#endif
    if (number >= min(count, push.frame.most_clusters)) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    Drawn drawn = push.list.at[at];
    Instance instance = push.frame.instances.at[drawn.instance];
    Mesh mesh = push.frame.meshes.at[instance.mesh];
    Cluster cluster = mesh.clusters.at[drawn.cluster];
    uint t = uint(gl_VertexIndex) / 3u;
    if (t >= cluster.triangles) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
    uint three = mesh.triangles.at[cluster.first_triangle + t];
    uint v_in_tri = uint(gl_VertexIndex) % 3u;
    uint local_v = (three >> (v_in_tri * 8u)) & 255u;
    uint corner = mesh.corners.at[cluster.first_vertex + local_v];
    Vertex one = mesh.vertices.at[corner];
    vec3 stands = in_wind(push.frame, instance, place(instance.rows, one.position), one.uv, push.frame.leaf_time);
    if (push.view == 0u) stands = without_head(push.frame, instance, mesh, corner, stands);
    gl_Position = push.frame.views.at[push.view].matrix * vec4(stands, 1.0);
#ifndef ONLY_DEPTH
    owner = uvec2(drawn.instance + 1u, (drawn.cluster << 7) | t);
#endif
#ifdef HOLED
    material = instance.material;
    float alpha = uint64_t(mesh.colors) == 0 ? 1.0 : unpackUnorm4x8(mesh.colors.at[corner]).a;
    uv_alpha = vec3(one.uv, alpha);
#endif
}
