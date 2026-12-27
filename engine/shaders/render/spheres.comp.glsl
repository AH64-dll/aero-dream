#version 460
// The spheres around the clusters of a mesh that was bent.
#include "render/frame.glsl"
layout(local_size_x = 64) in;
layout(push_constant, scalar) uniform Push { Clusters clusters; Words corners; Vertices vertices; Spheres to; uint count; float finest; } push;

void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i >= push.count) return;
    // Its vertices weren't bent, since nobody is near enough to see it.
    if (push.clusters.at[i].above_error <= push.finest) return;
    uint first = push.clusters.at[i].first_vertex, count = push.clusters.at[i].vertices;
    vec3 least = vec3(1e30), most = vec3(-1e30);
    for (uint k = 0u; k < count; k++) {
        vec3 p = push.vertices.at[push.corners.at[first + k]].position;
        least = min(least, p);
        most = max(most, p);
    }
    push.to.at[i] = vec4((least + most) * 0.5, length(most - least) * 0.50005);
}
