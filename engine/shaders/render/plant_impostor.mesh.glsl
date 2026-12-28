#version 460
#extension GL_EXT_mesh_shader : require
#include "render/plant_impostor.glsl"

// Draws up to 32 of the far trees in view.
layout(local_size_x = 32) in;
layout(triangles, max_vertices = 128, max_primitives = 64) out;

layout(location = 0) out vec2 out_uv[];
layout(location = 1) out vec2 out_motion[];
layout(location = 2) flat out float out_yaw[];
layout(location = 3) flat out float out_fade[];
layout(location = 4) flat out float out_tint[];

void main() {
    uint base = gl_WorkGroupID.x * 32u;
    uint total = push.args.count;
    if (base >= total) {
        SetMeshOutputsEXT(0, 0);
        return;
    }
    uint emit = min(total - base, 32u);
    SetMeshOutputsEXT(emit * 4u, emit * 2u);
    uint i = gl_LocalInvocationIndex;
    if (i >= emit) return;
    Tree tree = tree_at(base + i);
    uint v = i * 4u;
    for (uint k = 0u; k < 4u; k++) {
        gl_MeshVerticesEXT[v + k].gl_Position = tree.places[k];
        out_uv[v + k] = tree.uvs[k];
        out_motion[v + k] = tree.motions[k];
        out_yaw[v + k] = tree.yaw;
        out_fade[v + k] = tree.fade;
        out_tint[v + k] = tree.tint;
    }
    gl_PrimitiveTriangleIndicesEXT[i * 2u] = uvec3(v, v + 1u, v + 2u);
    gl_PrimitiveTriangleIndicesEXT[i * 2u + 1u] = uvec3(v + 1u, v + 3u, v + 2u);
}
