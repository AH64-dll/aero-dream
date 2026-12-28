#version 460
// Frustum- and distance-culls up to 65k horizon forest impostors into a compact visible list.
#include "render/frame.glsl"
layout(local_size_x = 64) in;

struct ImpostorTree { vec3 pos; uint packed; };
struct Indirect { uint x; uint y; uint z; uint count; uvec4 draw; };

layout(buffer_reference, scalar) readonly buffer TreeList { ImpostorTree at[]; };
layout(buffer_reference, scalar) buffer VisList { uint at[]; };
layout(buffer_reference, scalar) buffer DrawArgs { Indirect d; };
layout(push_constant, scalar) uniform Push {
    Frame frame;
    TreeList trees;
    VisList vis;
    DrawArgs args;
    uint tree_count;
    float near_fade;
    float far_fade;
    uint view;
} push;

void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i >= push.tree_count) return;
    ImpostorTree t = push.trees.at[i];
    float scale = 0.5 + float((t.packed >> 8u) & 255u) / 255.0 * 1.5;
    vec3 center = t.pos + vec3(0.0, 5.5 * scale, 0.0);
    float rad = 6.8 * scale;
    float dist = length(center - push.frame.eye);
    if (dist < push.near_fade || dist > push.far_fade) return;
    View v = push.frame.views.at[push.view];
    for (int p = 0; p < 5; p++) {
        if (dot(v.planes[p].xyz, center) + v.planes[p].w < -rad) return;
    }
    uint slot = atomicAdd(push.args.d.count, 1u);
    push.vis.at[slot] = i;
    // 32 trees per mesh workgroup.
    uint groups = (slot + 32u) >> 5u;
    atomicMax(push.args.d.x, groups);
    // Cards without mesh shaders draw an instance a tree.
    atomicMax(push.args.d.draw.y, slot + 1u);
}
