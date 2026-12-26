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

vec4 mat3_to_quat(mat3 m) {
    float t = m[0][0] + m[1][1] + m[2][2];
    if (t > 0.0) {
        float s = 0.5 / sqrt(t + 1.0);
        return vec4((m[1][2] - m[2][1]) * s, (m[2][0] - m[0][2]) * s, (m[0][1] - m[1][0]) * s, 0.25 / s);
    } else if (m[0][0] > m[1][1] && m[0][0] > m[2][2]) {
        float s = 2.0 * sqrt(1.0 + m[0][0] - m[1][1] - m[2][2]);
        return vec4(0.25 * s, (m[1][0] + m[0][1]) / s, (m[2][0] + m[0][2]) / s, (m[1][2] - m[2][1]) / s);
    } else if (m[1][1] > m[2][2]) {
        float s = 2.0 * sqrt(1.0 + m[1][1] - m[0][0] - m[2][2]);
        return vec4((m[1][0] + m[0][1]) / s, 0.25 * s, (m[2][1] + m[1][2]) / s, (m[2][0] - m[0][2]) / s);
    }
    float s = 2.0 * sqrt(1.0 + m[2][2] - m[0][0] - m[1][1]);
    return vec4((m[2][0] + m[0][2]) / s, (m[2][1] + m[1][2]) / s, 0.25 * s, (m[0][1] - m[1][0]) / s);
}

void mat4_to_dq(mat4 m, out vec4 r, out vec4 d) {
    r = normalize(mat3_to_quat(mat3(m)));
    vec3 t = m[3].xyz;
    d = 0.5 * vec4(
         t.x * r.w + t.y * r.z - t.z * r.y,
        -t.x * r.z + t.y * r.w + t.z * r.x,
         t.x * r.y - t.y * r.x + t.z * r.w,
        -t.x * r.x - t.y * r.y - t.z * r.z
    );
}

vec3 qrot(vec4 q, vec3 v) {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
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
        mat4 m0 = bone(bones.x);
        vec3 sc = vec3(length(m0[0].xyz), length(m0[1].xyz), length(m0[2].xyz));
        bool rigid = max(abs(sc.x - 1.0), max(abs(sc.y - 1.0), abs(sc.z - 1.0))) < 1e-3;
        if (rigid) {
            vec4 r0, d0, rs = vec4(0.0), ds = vec4(0.0);
            mat4_to_dq(m0, r0, d0);
            for (int k = 0; k < 4; k++) {
                if (w[k] <= 1e-6) continue;
                vec4 rk, dk;
                mat4_to_dq(k == 0 ? m0 : bone(bones[k]), rk, dk);
                float s = dot(r0, rk) < 0.0 ? -w[k] : w[k];
                rs += rk * s;
                ds += dk * s;
            }
            float inv = inversesqrt(max(dot(rs, rs), 1e-12));
            rs *= inv; ds *= inv;
            vec3 t = 2.0 * (-ds.w * rs.xyz + rs.w * ds.xyz - cross(ds.xyz, rs.xyz));
            v.position = qrot(rs, v.position) + t;
            normal = qrot(rs, normal);
        } else {
            mat4 m = m0 * w.x + bone(bones.y) * w.y + bone(bones.z) * w.z + bone(bones.w) * w.w;
            v.position = (m * vec4(v.position, 1)).xyz;
            // Right for any scale: normals turn with the cofactors.
            normal = normal.x * cross(m[1].xyz, m[2].xyz) + normal.y * cross(m[2].xyz, m[0].xyz) + normal.z * cross(m[0].xyz, m[1].xyz);
        }
    }
    v.normal = fold(normal);
    push.to.at[i] = v;
}
