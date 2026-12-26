#version 460
#extension GL_EXT_mesh_shader : require
#include "render/frame.glsl"

// Lush layered grass: 0-25 m varied-length blades + dry straw + clover/wildflower spots;
// 25-80 m short fur fading smoothly into the matched ground albedo; shortens & clears along paths;
// traveling multi-scale wind gusts synced to `sky.wind`.
layout(local_size_x = 32) in;
layout(triangles, max_vertices = 192, max_primitives = 64) out;

struct GrassPatch {
    vec2 corner;
    float span;
    float min_y;
    float max_y;
    float density;
    uint seed;
    uint pad;
    float heights[25];
    uint path_mask[7];
};

struct GrassEnv {
    vec4 wind;
    vec4 walkers[16];
    vec4 blasts[8];
    uvec4 counts;
};

layout(buffer_reference, scalar) readonly buffer PatchList { GrassPatch at[]; };
layout(buffer_reference, scalar) readonly buffer EnvBuf { GrassEnv d; };
layout(push_constant, scalar) uniform Push {
    Frame frame;
    PatchList patches;
    EnvBuf env;
    float time;
    float time_before;
    uint patch_count;
    uint pad;
} push;

layout(location = 0) out vec3 out_color[];
layout(location = 1) out vec3 out_normal[];
layout(location = 2) out vec2 out_motion[];
layout(location = 3) out vec3 out_backlit[];

float ghash(uint x) {
    x = (x ^ (x >> 16)) * 0x85ebca6bu;
    x = (x ^ (x >> 13)) * 0xc2b2ae35u;
    return float((x ^ (x >> 16)) & 0xffffu) / 65535.0;
}

float sample_patch_h(GrassPatch p, vec2 uv) {
    vec2 g = clamp(uv, 0.0, 1.0) * 4.0;
    ivec2 i0 = min(ivec2(floor(g)), ivec2(3));
    vec2 f = g - vec2(i0);
    int r0 = i0.y * 5 + i0.x;
    int r1 = r0 + 5;
    float a = mix(p.heights[r0], p.heights[r0 + 1], f.x);
    float b = mix(p.heights[r1], p.heights[r1 + 1], f.x);
    return mix(a, b, f.y);
}

float unpack_pm(GrassPatch p, int idx) {
    uint word = p.path_mask[idx >> 2];
    return float((word >> ((idx & 3) * 8)) & 255u) / 255.0;
}

float sample_patch_path(GrassPatch p, vec2 uv) {
    vec2 g = clamp(uv, 0.0, 1.0) * 4.0;
    ivec2 i0 = min(ivec2(floor(g)), ivec2(3));
    vec2 f = g - vec2(i0);
    int r0 = i0.y * 5 + i0.x;
    int r1 = r0 + 5;
    float a = mix(unpack_pm(p, r0), unpack_pm(p, r0 + 1), f.x);
    float b = mix(unpack_pm(p, r1), unpack_pm(p, r1 + 1), f.x);
    return mix(a, b, f.y);
}

// Traveling multi-scale wind gusts synced with trees and impostors via `sky.wind`.
vec3 sway_offset(vec2 world_xz, float h, float t, vec3 wind, GrassEnv env, float phase) {
    float spd = min(length(wind.xz), 22.0);
    vec2 wdir = spd > 0.05 ? wind.xz / spd : vec2(1.0, 0.2);
    vec2 cross_dir = vec2(-wdir.y, wdir.x);
    float down = dot(world_xz, wdir);
    float across = dot(world_xz, cross_dir);
    float wave_spd = 4.5 + spd * 1.15;
    float squall = 0.50 + 0.50 * sin((down - t * wave_spd) * 0.075 + across * 0.032);
    float eddy = sin((down - t * wave_spd * 1.45) * 0.24 + across * 0.19);
    float flutter = sin(t * (2.6 + spd * 0.18) + phase * 6.283 + dot(world_xz, vec2(0.7, -0.5)));
    float gust = 0.35 + squall * 0.90 + eddy * 0.28 + flutter * 0.22;
    vec2 bend = wdir * (spd * 0.052 * h * gust) + cross_dir * (spd * 0.014 * h * eddy);
    uint nw = min(env.counts.x, 16u);
    for (uint w = 0u; w < nw; w++) {
        vec4 wk = env.walkers[w];
        vec2 dv = world_xz - wk.xz;
        float d = length(dv);
        float r = max(wk.w, 0.6);
        if (d < r) {
            float push_k = (1.0 - d / r) * h * 0.95;
            vec2 dir = d > 1e-3 ? dv / d : vec2(1.0, 0.0);
            bend += dir * push_k;
        }
    }
    uint nb = min(env.counts.y, 8u);
    for (uint b = 0u; b < nb; b++) {
        vec4 bl = env.blasts[b];
        vec2 dv = world_xz - bl.xz;
        float d = length(dv);
        float r = max(bl.w, 1.0);
        if (d < r) {
            float flat_k = (1.0 - d / r) * h * 1.45;
            vec2 dir = d > 1e-3 ? dv / d : vec2(1.0, 0.0);
            bend += dir * flat_k;
        }
    }
    float len = length(bend);
    float drop = -min(len * len / max(h * 1.35, 0.05), h * 0.85);
    return vec3(bend.x, drop, bend.y);
}

void main() {
    uint pi = gl_WorkGroupID.x;
    uint gi = gl_WorkGroupID.y;
    if (pi >= push.patch_count) {
        SetMeshOutputsEXT(0, 0);
        return;
    }
    Frame f = push.frame;
    GrassPatch p = push.patches.at[pi];
    vec3 center = vec3(p.corner.x + p.span * 0.5, (p.min_y + p.max_y) * 0.5, p.corner.y + p.span * 0.5);
    float dist = length(center - f.eye);
    // Dense sod 0-26 m (32 groups per 10 m patch = ~10.2 tufts/m²), mid 26-48 m (14), fur 48-84 m (5).
    float max_groups = dist < 26.0 ? 32.0 : dist < 48.0 ? 14.0 : dist < 84.0 ? 5.0 : 0.0;
    if (float(gi) >= max_groups) {
        SetMeshOutputsEXT(0, 0);
        return;
    }
    float fur_t = smoothstep(22.0, 38.0, dist);
    float end_fade = smoothstep(84.0, 56.0, dist);
    uint keep_tufts = uint(clamp(round(32.0 * p.density * smoothstep(86.0, 44.0, dist)), 0.0, 32.0));
    SetMeshOutputsEXT(keep_tufts * 6u, keep_tufts * 2u);
    uint i = gl_LocalInvocationIndex;
    if (i >= keep_tufts) return;

    GrassEnv env = push.env.d;
    uint s = p.seed ^ (gi * 0x27d4eb2du) ^ (i * 0x165667b1u);
    vec2 raw_uv = vec2(ghash(s), ghash(s ^ 0x9e3779b9u));
    vec2 cl_uv = vec2(ghash(p.seed ^ ((gi & 7u) * 919u) ^ ((i & 3u) * 353u)),
                      ghash(p.seed ^ ((gi & 7u) * 1721u) ^ ((i & 3u) * 733u)));
    vec2 uv = clamp(mix(raw_uv, cl_uv + (raw_uv - 0.5) * 0.28, 0.38), 0.0, 1.0);
    vec2 wxz = p.corner + uv * p.span;
    float base_y = sample_patch_h(p, uv);
    float path_w = sample_patch_path(p, uv);

    // Grass gets shorter and sparser cleanly toward trodden paths and bare rock.
    float path_keep = 1.0 - smoothstep(0.18, 0.56, path_w);
    if (path_keep < 0.06 || ghash(s ^ 0x2468u) > path_keep) {
        // Collapse cleanly beneath ground without diverging workgroup outputs.
        for (uint b = 0u; b < 2u; b++) {
            uint v = (i * 2u + b) * 3u;
            uint t_idx = i * 2u + b;
            vec4 clip_z = vec4(2.0, 2.0, 2.0, 1.0);
            gl_MeshVerticesEXT[v].gl_Position = clip_z;
            gl_MeshVerticesEXT[v + 1u].gl_Position = clip_z;
            gl_MeshVerticesEXT[v + 2u].gl_Position = clip_z;
            out_color[v] = vec3(0.0); out_color[v + 1u] = vec3(0.0); out_color[v + 2u] = vec3(0.0);
            out_normal[v] = vec3(0.0, 1.0, 0.0); out_normal[v + 1u] = vec3(0.0, 1.0, 0.0); out_normal[v + 2u] = vec3(0.0, 1.0, 0.0);
            out_motion[v] = vec2(0.0); out_motion[v + 1u] = vec2(0.0); out_motion[v + 2u] = vec2(0.0);
            out_backlit[v] = vec3(0.0); out_backlit[v + 1u] = vec3(0.0); out_backlit[v + 2u] = vec3(0.0);
            gl_PrimitiveTriangleIndicesEXT[t_idx] = uvec3(v, v + 1u, v + 2u);
        }
        return;
    }

    float local_dist = length(vec3(wxz.x, base_y, wxz.y) - f.eye);
    float widen = 1.0 + 2.8 * smoothstep(14.0, 76.0, local_dist);
    float h_seed = ghash(s ^ 0x51a7u);
    // Varied meadow heights: short turf, mid grass, tall seed stalks; short fur beyond 25 m.
    float h_near = 0.14 + 0.34 * h_seed * h_seed + 0.16 * h_seed;
    float h_fur = 0.075 + 0.055 * h_seed;
    float h = mix(h_near, h_fur, fur_t) * end_fade * mix(0.28, 1.0, path_keep);
    float w = (0.14 + 0.08 * ghash(s ^ 0x1234u)) * widen;
    float yaw = ghash(s ^ 0xabcdefu) * 6.283185;
    float phase = ghash(s ^ 0x3333u);

    vec3 root = vec3(wxz.x, base_y - 0.025, wxz.y);
    vec3 wind_now = sway_offset(wxz, h, push.time, env.wind.xyz, env, phase);
    vec3 wind_old = sway_offset(wxz, h, push.time_before, env.wind.xyz, env, phase);

    // Mean color matches `ground.glsl` blade_mean (0.046..0.072, 0.082..0.108, 0.018..0.024).
    float tint_var = 0.78 + 0.44 * ghash(s ^ 0x7777u);
    float dry = smoothstep(0.72, 0.96, ghash(s ^ 0x4411u));
    float spot_n = 0.5 + 0.5 * sin(wxz.x * 0.27 + sin(wxz.y * 0.21) * 1.4);
    bool is_clover_spot = spot_n > 0.78 && path_w < 0.08 && fur_t < 0.5;
    float fl_roll = ghash(s ^ 0xf10eu);
    vec3 c_base = mix(vec3(0.028, 0.056, 0.012), vec3(0.058, 0.048, 0.018), dry * 0.65) * tint_var;
    vec3 c_tip = mix(vec3(0.068, 0.118, 0.022), vec3(0.145, 0.118, 0.036), dry) * tint_var;
    if (is_clover_spot) {
        c_base = vec3(0.024, 0.056, 0.012);
        if (fl_roll > 0.91) {
            c_tip = vec3(0.28, 0.27, 0.22); // subtle soft cream clover blossom
            h *= 0.56;
        } else if (fl_roll > 0.84) {
            c_tip = vec3(0.32, 0.24, 0.045); // warm buttercup fleck
            h *= 0.62;
        } else if (fl_roll > 0.80) {
            c_tip = vec3(0.18, 0.13, 0.24); // muted meadow violet
            h *= 0.58;
        } else {
            c_tip = vec3(0.054, 0.112, 0.020);
        }
        w *= 1.15;
    }

    vec4 clip_root = f.steady * vec4(root, 1.0);
    vec4 clip_root_old = f.steady_before * vec4(root, 1.0);
    vec2 mot_root = (clip_root.xy / max(clip_root.w, 1e-4) - clip_root_old.xy / max(clip_root_old.w, 1e-4)) * 0.5;

    float lean_k = 0.30 + 0.32 * ghash(s ^ 0x8899u);
    for (uint b = 0u; b < 2u; b++) {
        float byaw = yaw + float(b) * 1.62 + 0.25;
        vec2 side = vec2(cos(byaw), sin(byaw)) * (w * 0.5);
        float bh = h * (b == 0u ? 1.0 : 0.74);
        vec3 tip_lean = vec3(sin(byaw) * bh * lean_k, bh, cos(byaw) * bh * lean_k);
        vec3 tip_now = root + tip_lean + wind_now * (b == 0u ? 1.0 : 0.78);
        vec3 tip_old = root + tip_lean + wind_old * (b == 0u ? 1.0 : 0.78);
        vec3 l = root - vec3(side.x, 0.0, side.y);
        vec3 r = root + vec3(side.x, 0.0, side.y);
        vec3 n = normalize(vec3(-side.y * 0.38, 1.0, side.x * 0.38));
        float back = pow(max(dot(normalize(f.eye - tip_now), -f.sun), 0.0), 3.0) * max(f.sun.y, 0.0);
        vec3 backlit = c_tip * f.sun_color * (0.58 * back * cloud_shade(f, root));
        vec4 clip_tip = f.steady * vec4(tip_now, 1.0);
        vec4 clip_old = f.steady_before * vec4(tip_old, 1.0);
        vec2 mot_tip = (clip_tip.xy / max(clip_tip.w, 1e-4) - clip_old.xy / max(clip_old.w, 1e-4)) * 0.5;
        uint v = (i * 2u + b) * 3u;
        uint t_idx = i * 2u + b;
        gl_MeshVerticesEXT[v].gl_Position = f.matrix * vec4(l, 1.0);
        gl_MeshVerticesEXT[v + 1u].gl_Position = f.matrix * vec4(r, 1.0);
        gl_MeshVerticesEXT[v + 2u].gl_Position = f.matrix * vec4(tip_now, 1.0);
        out_color[v] = c_base;
        out_color[v + 1u] = c_base;
        out_color[v + 2u] = c_tip;
        out_normal[v] = n;
        out_normal[v + 1u] = n;
        out_normal[v + 2u] = normalize(n + vec3(0.0, 0.42, 0.0));
        out_motion[v] = mot_root;
        out_motion[v + 1u] = mot_root;
        out_motion[v + 2u] = mot_tip;
        out_backlit[v] = vec3(0.0);
        out_backlit[v + 1u] = vec3(0.0);
        out_backlit[v + 2u] = backlit;
        gl_PrimitiveTriangleIndicesEXT[t_idx] = uvec3(v, v + 1u, v + 2u);
    }
}
