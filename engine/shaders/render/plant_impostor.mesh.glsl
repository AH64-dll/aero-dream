#version 460
#extension GL_EXT_mesh_shader : require
#include "render/frame.glsl"

// Draws 32 frustum-culled 8-direction tree impostor billboards per workgroup directly into the G-buffer.
layout(local_size_x = 32) in;
layout(triangles, max_vertices = 128, max_primitives = 64) out;

struct ImpostorTree { vec3 pos; uint packed; };
struct ImpFrame { float half_w; float min_y; float max_y; float row; };

layout(buffer_reference, scalar) readonly buffer TreeList { ImpostorTree at[]; };
layout(buffer_reference, scalar) readonly buffer VisList { uint at[]; };
layout(buffer_reference, scalar) readonly buffer CountBuf { uint x; uint y; uint z; uint count; };
layout(buffer_reference, scalar) readonly buffer FrameBuf { ImpFrame at[6]; };

layout(push_constant, scalar) uniform Push {
    Frame frame;
    TreeList trees;
    VisList vis;
    CountBuf args;
    FrameBuf frames;
    uint color_tex;
    uint normal_tex;
    float time;
    float time_before;
    float near_start;
    float near_end;
    float far_start;
    float far_end;
    vec2 wind;
} push;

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

    Frame f = push.frame;
    ImpostorTree tr = push.trees.at[push.vis.at[base + i]];
    uint sp = min(tr.packed & 255u, 5u);
    float scale = 0.5 + float((tr.packed >> 8u) & 255u) / 255.0 * 1.5;
    float yaw = float((tr.packed >> 16u) & 255u) / 255.0 * 6.283185;
    float tint = 0.85 + float((tr.packed >> 24u) & 255u) / 255.0 * 0.30;

    ImpFrame fr = push.frames.at[sp];
    float hw = fr.half_w * scale;
    float h = (fr.max_y - fr.min_y) * scale;
    float mid_y = (fr.min_y + fr.max_y) * 0.5 * scale;
    float hh = h * 0.54;

    vec3 root = tr.pos;
    vec3 to_eye = f.eye - (root + vec3(0.0, mid_y, 0.0));
    float dist = length(to_eye);
    float fade_in = smoothstep(push.near_start, push.near_end, dist);
    float fade_out = smoothstep(push.far_end, push.far_start, dist);
    float fade = fade_in * fade_out;

    // Pick closest of 8 baked azimuth views using integer wrap (no float remainder across GPUs).
    float cam_ang = atan(to_eye.x, to_eye.z) - yaw;
    int dir_raw = int(floor(cam_ang * 1.27323954 + 0.5));
    uint dir_i = uint(dir_raw) & 7u;
    float u0 = float(dir_i) * 0.125;
    float u1 = u0 + 0.125;
    float v0 = fr.row * 0.125;
    float v1 = v0 + 0.125;

    // Horizontal camera-facing billboard right vector with gentle aerial pitch tilt so high shots stay full.
    vec2 r2 = normalize(vec2(to_eye.z, -to_eye.x) + vec2(1e-5, 0.0));
    vec3 right = vec3(r2.x, 0.0, r2.y);
    float pitch_k = clamp((to_eye.y / max(dist, 1.0) - 0.35) * 0.65, 0.0, 0.40);
    vec3 up_dir = normalize(mix(vec3(0.0, 1.0, 0.0), normalize(to_eye - right * dot(to_eye, right)), pitch_k));

    // Traveling multi-scale wind gusts synced with near 3D trees and grass via `sky.wind`.
    float spd = min(length(push.wind), 22.0);
    vec2 wdir = spd > 0.05 ? push.wind / spd : vec2(1.0, 0.0);
    vec2 cross_dir = vec2(-wdir.y, wdir.x);
    float down = dot(root.xz, wdir);
    float across = dot(root.xz, cross_dir);
    float wave_spd = 4.5 + spd * 1.15;
    float g_now = 0.42 + 0.78 * (0.5 + 0.5 * sin((down - push.time * wave_spd) * 0.075 + across * 0.032))
                + 0.26 * sin((down - push.time * wave_spd * 1.45) * 0.24 + across * 0.19)
                + 0.22 * sin(push.time * (0.95 + spd * 0.09) + root.x * 0.17 + root.z * 0.21);
    float g_old = 0.42 + 0.78 * (0.5 + 0.5 * sin((down - push.time_before * wave_spd) * 0.075 + across * 0.032))
                + 0.26 * sin((down - push.time_before * wave_spd * 1.45) * 0.24 + across * 0.19)
                + 0.22 * sin(push.time_before * (0.95 + spd * 0.09) + root.x * 0.17 + root.z * 0.21);
    vec3 woff = vec3(wdir.x, 0.0, wdir.y) * (0.042 * spd * scale * g_now);
    vec3 woff_old = vec3(wdir.x, 0.0, wdir.y) * (0.042 * spd * scale * g_old);

    vec3 mid = root + vec3(0.0, mid_y, 0.0);
    vec3 p0 = mid - right * hw - up_dir * hh;
    vec3 p1 = mid + right * hw - up_dir * hh;
    vec3 p2 = mid - right * hw + up_dir * hh + woff;
    vec3 p3 = mid + right * hw + up_dir * hh + woff;
    vec3 p2_old = mid - right * hw + up_dir * hh + woff_old;
    vec3 p3_old = mid + right * hw + up_dir * hh + woff_old;

    vec4 c0 = f.steady * vec4(p0, 1.0);
    vec4 c0o = f.steady_before * vec4(p0, 1.0);
    vec2 m_bot = (c0.xy / max(c0.w, 1e-4) - c0o.xy / max(c0o.w, 1e-4)) * 0.5;
    vec4 c2 = f.steady * vec4(p2, 1.0);
    vec4 c2o = f.steady_before * vec4(p2_old, 1.0);
    vec2 m_top = (c2.xy / max(c2.w, 1e-4) - c2o.xy / max(c2o.w, 1e-4)) * 0.5;

    uint v = i * 4u;
    uint t_idx = i * 2u;
    gl_MeshVerticesEXT[v].gl_Position = f.matrix * vec4(p0, 1.0);
    gl_MeshVerticesEXT[v + 1u].gl_Position = f.matrix * vec4(p1, 1.0);
    gl_MeshVerticesEXT[v + 2u].gl_Position = f.matrix * vec4(p2, 1.0);
    gl_MeshVerticesEXT[v + 3u].gl_Position = f.matrix * vec4(p3, 1.0);
    out_uv[v] = vec2(u0, v1);
    out_uv[v + 1u] = vec2(u1, v1);
    out_uv[v + 2u] = vec2(u0, v0);
    out_uv[v + 3u] = vec2(u1, v0);
    out_motion[v] = m_bot;
    out_motion[v + 1u] = m_bot;
    out_motion[v + 2u] = m_top;
    out_motion[v + 3u] = m_top;
    for (uint k = 0u; k < 4u; k++) {
        out_yaw[v + k] = yaw;
        out_fade[v + k] = fade;
        out_tint[v + k] = tint;
    }
    gl_PrimitiveTriangleIndicesEXT[t_idx] = uvec3(v, v + 1u, v + 2u);
    gl_PrimitiveTriangleIndicesEXT[t_idx + 1u] = uvec3(v + 1u, v + 3u, v + 2u);
}
