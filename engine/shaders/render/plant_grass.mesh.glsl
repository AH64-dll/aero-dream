#version 460
#extension GL_EXT_mesh_shader : require
#include "render/frame.glsl"

// Lush camera-biased grass tufts: up to 24 groups near the eye (1,536 leaning curved blades per 16 m patch),
// rich olive/emerald/golden-straw variation, organic clumping, wind gusts, walker push, and blast flattening.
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
    float pad2[3];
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

vec3 sway_offset(vec2 world_xz, float h, float t, vec3 wind, GrassEnv env, float phase) {
    float spd = length(wind.xz);
    vec2 wdir = spd > 0.05 ? wind.xz / spd : vec2(1.0, 0.2);
    float gust = 0.55 + 0.45 * sin(t * (1.8 + spd * 0.14) + dot(world_xz, vec2(0.18, 0.14)) + phase * 6.283);
    vec2 bend = wdir * (spd * 0.048 * h * gust);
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
    // Concentrate blades heavily near the eye (24 groups < 20 m, 12 < 36 m, 6 < 58 m, 3 < 92 m).
    float max_groups = dist < 20.0 ? 24.0 : dist < 36.0 ? 12.0 : dist < 58.0 ? 6.0 : dist < 92.0 ? 3.0 : 0.0;
    if (float(gi) >= max_groups) {
        SetMeshOutputsEXT(0, 0);
        return;
    }
    float fade = smoothstep(92.0, 22.0, dist);
    uint keep_tufts = uint(clamp(round(32.0 * p.density * smoothstep(94.0, 48.0, dist)), 0.0, 32.0));
    SetMeshOutputsEXT(keep_tufts * 6u, keep_tufts * 2u);
    uint i = gl_LocalInvocationIndex;
    if (i >= keep_tufts) return;

    GrassEnv env = push.env.d;
    uint s = p.seed ^ (gi * 0x27d4eb2du) ^ (i * 0x165667b1u);
    // Clump tufts organically around 8 virtual tuft centers per group for dense natural sod patches.
    vec2 raw_uv = vec2(ghash(s), ghash(s ^ 0x9e3779b9u));
    vec2 cl_uv = vec2(ghash(p.seed ^ ((gi & 7u) * 919u) ^ ((i & 3u) * 353u)), ghash(p.seed ^ ((gi & 7u) * 1721u) ^ ((i & 3u) * 733u)));
    vec2 uv = clamp(mix(raw_uv, cl_uv + (raw_uv - 0.5) * 0.24, 0.45), 0.0, 1.0);
    vec2 wxz = p.corner + uv * p.span;
    float base_y = sample_patch_h(p, uv);
    float local_dist = length(vec3(wxz.x, base_y, wxz.y) - f.eye);
    float widen = 1.0 + 2.4 * smoothstep(12.0, 80.0, local_dist);
    float h_seed = ghash(s ^ 0x51a7u);
    float h = (0.24 + 0.36 * h_seed * h_seed + 0.14 * h_seed) * mix(0.24, 1.0, fade);
    float w = (0.105 + 0.055 * ghash(s ^ 0x1234u)) * widen;
    float yaw = ghash(s ^ 0xabcdefu) * 6.283185;
    float phase = ghash(s ^ 0x3333u);

    vec3 root = vec3(wxz.x, base_y - 0.035, wxz.y);
    vec3 wind_now = sway_offset(wxz, h, push.time, env.wind.xyz, env, phase);
    vec3 wind_old = sway_offset(wxz, h, push.time_before, env.wind.xyz, env, phase);

    // Rich meadow palette: deep shaded roots, fresh emerald-olive midtones, occasional golden dry tips.
    float tint_var = 0.78 + 0.44 * ghash(s ^ 0x7777u);
    float dry = smoothstep(0.68, 0.96, ghash(s ^ 0x4411u));
    vec3 c_base = mix(vec3(0.036, 0.068, 0.014), vec3(0.072, 0.058, 0.022), dry * 0.7) * tint_var;
    vec3 c_tip = mix(vec3(0.145, 0.215, 0.042), vec3(0.245, 0.195, 0.070), dry) * tint_var;
    vec4 clip_root = f.steady * vec4(root, 1.0);
    vec4 clip_root_old = f.steady_before * vec4(root, 1.0);
    vec2 mot_root = (clip_root.xy / max(clip_root.w, 1e-4) - clip_root_old.xy / max(clip_root_old.w, 1e-4)) * 0.5;

    // Two crossed strongly-leaning blades per tuft create full overlapping sod from eye level.
    float lean_k = 0.34 + 0.28 * ghash(s ^ 0x8899u);
    for (uint b = 0u; b < 2u; b++) {
        float byaw = yaw + float(b) * 1.62 + 0.25;
        vec2 side = vec2(cos(byaw), sin(byaw)) * (w * 0.5);
        float bh = h * (b == 0u ? 1.0 : 0.78);
        vec3 tip_lean = vec3(sin(byaw) * bh * lean_k, bh, cos(byaw) * bh * lean_k);
        vec3 tip_now = root + tip_lean + wind_now * (b == 0u ? 1.0 : 0.80);
        vec3 tip_old = root + tip_lean + wind_old * (b == 0u ? 1.0 : 0.80);
        vec3 l = root - vec3(side.x, 0.0, side.y);
        vec3 r = root + vec3(side.x, 0.0, side.y);
        vec3 n = normalize(vec3(-side.y * 0.38, 1.0, side.x * 0.38));
        float back = pow(max(dot(normalize(f.eye - tip_now), -f.sun), 0.0), 3.0) * max(f.sun.y, 0.0);
        vec3 backlit = c_tip * f.sun_color * (0.52 * back * cloud_shade(f, root));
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
