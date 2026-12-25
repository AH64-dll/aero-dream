#version 460
// Moves the vertices of a mesh with its bones, and to the shapes that it is mixed from.
#include "render/frame.glsl"
layout(local_size_x = 64) in;
// Not `mat4 at[]`: the driver of AMD's GPUs then takes the first column of four matrices for the columns of one.
struct Bone { vec4 x, y, z, w; };
layout(buffer_reference, scalar) readonly buffer Bones { Bone at[]; };
layout(buffer_reference, scalar) readonly buffer Offsets { vec3 at[]; };
layout(buffer_reference, scalar) writeonly buffer Bent { Vertex at[]; };
layout(push_constant, scalar) uniform Push {
    Vertices from;
    Words joints;       // four 16-bit numbers for each vertex
    Words weights;
    Bones bones;
    Offsets offsets;    // of the place and the normal of each vertex, or 0
    Bent to;
    uint count;
    uint bone_count;    // 0 if it has none
} push;

// Unit vectors as two 16-bit numbers on an unfolded octahedron.
uint fold(vec3 n) {
    n /= max(abs(n.x) + abs(n.y) + abs(n.z), 1e-20);
    vec2 e = n.xy;
    if (n.z < 0.0) e = (1.0 - abs(n.yx)) * vec2(n.x >= 0.0 ? 1.0 : -1.0, n.y >= 0.0 ? 1.0 : -1.0);
    return packSnorm2x16(e);
}

mat4 bone(uint i) {
    Bone b = push.bones.at[i];
    return mat4(b.x, b.y, b.z, b.w);
}

void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i >= push.count) return;
    Vertex v = push.from.at[i];
    vec3 normal = unfold(v.normal);
    if (uint64_t(push.offsets) != 0) {
        v.position += push.offsets.at[i * 2u];
        normal += push.offsets.at[i * 2u + 1u];
    }
    if (push.bone_count != 0u) {
        uint a = push.joints.at[i * 2u], b = push.joints.at[i * 2u + 1u];
        uvec4 bones = min(uvec4(a & 0xffffu, a >> 16, b & 0xffffu, b >> 16), uvec4(push.bone_count - 1u));
        vec4 w = vec4(unpackUnorm2x16(push.weights.at[i * 2u]), unpackUnorm2x16(push.weights.at[i * 2u + 1u]));
        w /= max(w.x + w.y + w.z + w.w, 1e-6);
        mat4 m = bone(bones.x) * w.x + bone(bones.y) * w.y + bone(bones.z) * w.z + bone(bones.w) * w.w;
        v.position = (m * vec4(v.position, 1)).xyz;
        // Right for any scale: normals turn with the cofactors.
        normal = normal.x * cross(m[1].xyz, m[2].xyz) + normal.y * cross(m[2].xyz, m[0].xyz) + normal.z * cross(m[0].xyz, m[1].xyz);
    }
    v.normal = fold(normal);
    push.to.at[i] = v;
}
