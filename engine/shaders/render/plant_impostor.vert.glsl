#version 460
#include "render/plant_impostor.glsl"

// A corner of a far tree, for cards without mesh shaders. An instance is a tree of two triangles.
layout(location = 0) out vec2 out_uv;
layout(location = 1) out vec2 out_motion;
layout(location = 2) flat out float out_yaw;
layout(location = 3) flat out float out_fade;
layout(location = 4) flat out float out_tint;

void main() {
    Tree tree = tree_at(uint(gl_InstanceIndex));
    uint corner = uint(gl_VertexIndex), k = corner < 3u ? corner : corner == 3u ? 1u : corner == 4u ? 3u : 2u;
    gl_Position = tree.places[k];
    out_uv = tree.uvs[k];
    out_motion = tree.motions[k];
    out_yaw = tree.yaw;
    out_fade = tree.fade;
    out_tint = tree.tint;
}
