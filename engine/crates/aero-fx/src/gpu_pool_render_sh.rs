//! Vertex, fragment, and linear-depth bilateral merge shaders for `GpuPoolFx`.
//! Features unified 3D cloud shadowing + internal glow, world-space continuous noise erosion,
//! `air_seen.comp.glsl`-matched materials, 7-layer explosions, and half/quarter-res LOD.
use crate::gpu_pool_shaders::POOL_COMMON;

pub fn pool_render_vert_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
{POOL_COMMON}
layout(push_constant, scalar) uniform Push {{
    PRowBuf rows;
    PPartBuf parts;
    PU32Buf sorted;
    PFltBuf size_luts;
    PVec4Buf col_luts;
    PLightBuf lights;
    PCntBuf cnt;
    PCamBuf cam;
    PU32Buf cloud_dens;
    PU32Buf cloud_glow;
}} pc;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec4 v_col;
layout(location = 2) flat out uvec4 v_meta; // tex, cols, rows, render_mode
layout(location = 3) out vec4 v_misc;       // age_t, add_mix, world_sz, view_z
layout(location = 4) out vec3 v_world;
layout(location = 5) flat out uvec2 v_vol;  // rlub_tex, bf_mv_tex
layout(location = 6) flat out float v_radpx; // projected screen radius in pixels

void main() {{
    uint slot = pc.sorted.v[gl_InstanceIndex];
    PoolParticle gp = pc.parts.v[slot];
    if (gp.vel_life.w <= 0.0) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}
    uint meta = floatBitsToUint(gp.misc.w);
    uint ei = meta & 0x3ffu;
    uint role = (meta >> 16u) & 0x7u;
    PoolRow row = pc.rows.v[ei];
    float t = clamp(gp.pos_age.w / gp.vel_life.w, 0.0, 1.0);
    uint lut_b = row.state.w * 64u;
    float tf = t * 63.0; uint i0 = uint(tf); uint i1 = min(i0 + 1u, 63u); float fr = tf - float(i0);
    uint base_mode = uint(row.render_cfg.z);
    uint mode = base_mode;
    float sz = gp.misc.x * mix(pc.size_luts.v[lut_b + i0], pc.size_luts.v[lut_b + i1], fr);
    vec4 col = mix(pc.col_luts.v[lut_b + i0], pc.col_luts.v[lut_b + i1], fr) * row.tint;
    float add_mix = row.light_cfg.w;
    bool stretch_vel = (row.flip_cfg.w & 4u) != 0u;
    float stretch_k = row.render_cfg.x;
    bool is_rain_splash = (base_mode == 8u && gp.vel_life.w <= 0.25);
    float squash_x = 1.0;
    float squash_y = 1.0;

    if (base_mode == 7u) {{
        // Map each explosion sub-role to its dedicated shader path and visual envelope.
        if (role == 0u) {{
            mode = 11u;
            sz = gp.misc.x * (1.0 + t * 0.55);
            col = vec4(1.0, 0.94, 0.78, (1.0 - t * t) * 0.95);
            add_mix = 1.0;
        }} else if (role == 1u) {{
            mode = 7u;
            sz = gp.misc.x * (0.68 + pow(t, 0.55) * 1.65);
            col = vec4(0.55, 0.55, 0.55, smoothstep(0.0, 0.06, t) * smoothstep(1.0, 0.52, t) * 0.88);
        }} else if (role == 2u) {{
            mode = 3u;
            sz = gp.misc.x * (0.72 + pow(t, 0.48) * 1.65);
            squash_x = 1.28; squash_y = 0.72;
            col = vec4(0.46, 0.40, 0.33, smoothstep(0.0, 0.08, t) * smoothstep(1.0, 0.35, t) * 0.52);
        }} else if (role == 3u) {{
            mode = 6u;
            sz = gp.misc.x;
            col = vec4(1.0, mix(0.88, 0.25, t), mix(0.45, 0.04, t), (1.0 - t) * 0.95);
            add_mix = 0.94; stretch_vel = true; stretch_k = 1.85;
        }} else if (role == 4u) {{
            mode = 12u;
            sz = gp.misc.x;
            col = vec4(0.10, 0.09, 0.09, smoothstep(1.0, 0.82, t));
            add_mix = 0.0;
        }} else if (role == 5u) {{
            // Delay smoke column fade-in so the early fireball shines through unobstructed.
            mode = 2u;
            sz = gp.misc.x * (0.72 + pow(t, 0.65) * 1.9);
            float col_in = smoothstep(0.16, 0.36, t);
            float col_out = smoothstep(1.0, 0.52, t);
            vec3 soot_mix = mix(vec3(0.14, 0.13, 0.12), vec3(0.42, 0.41, 0.40), smoothstep(0.25, 0.78, t));
            col = vec4(soot_mix, col_in * col_out * 0.72);
        }} else if (role == 6u) {{
            mode = 2u;
            sz = gp.misc.x * (0.85 + t * 1.9);
            col = vec4(0.32, 0.30, 0.28, smoothstep(0.0, 0.12, t) * smoothstep(1.0, 0.20, t) * 0.24);
        }} else {{
            mode = 6u;
            sz = gp.misc.x * (0.85 + 0.35 * sin(t * 18.0 + float(slot)));
            col = vec4(1.0, mix(0.65, 0.22, t), 0.05, smoothstep(0.0, 0.08, t) * smoothstep(1.0, 0.35, t) * 0.88);
            add_mix = 0.92; stretch_vel = false;
        }}
    }} else if (is_rain_splash) {{
        mode = 3u;
        col = vec4(0.68, 0.76, 0.84, (1.0 - t) * 0.26);
        squash_x = 1.6; squash_y = 0.42;
        stretch_vel = false;
    }} else {{
        float birth = smoothstep(0.0, 0.08, t);
        float death = smoothstep(1.0, 0.68, t);
        col.a *= birth * death;
    }}

    vec3 pos = gp.pos_age.xyz;
    vec3 cam_pos = pc.cam.v.cam_pos_thick.xyz;
    vec3 right = pc.cam.v.cam_right_soft.xyz;
    vec3 up = pc.cam.v.cam_up_tex.xyz;
    vec3 fwd = normalize(cross(right, up));
    float view_z = dot(pos - cam_pos, -fwd);
    if (view_z < -sz) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}

    // Gently squash smoke/dust puffs near ground plane so they roll rather than bisect the floor.
    bool is_cloud = (mode == 2u || mode == 3u || mode == 7u);
    if (is_cloud && pos.y < sz * 0.65 && pos.y >= -0.25) {{
        float g = clamp(1.0 - pos.y / max(sz * 0.65, 0.1), 0.0, 1.0);
        squash_x *= mix(1.0, 1.32, g);
        squash_y *= mix(1.0, 0.68, g);
    }}

    // Smooth near-camera fade keeps walking through smoke velvety and avoids fillrate spikes.
    float near_fade = is_cloud ? smoothstep(0.18, 1.10, max(view_z, 0.0)) : 1.0;
    col.a *= near_fade;
    if (col.a < 0.008) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}

    // Project approximate screen radius (px) for LOD split, sub-pixel culling, and overdraw cap.
    vec2 vp_sz = max(vec2(pc.cam.v.light_dir_w.w, pc.cam.v.light_col_h.w), vec2(1.0));
    float proj_scale = max(abs(pc.cam.v.view_proj[1][1]), 0.5);
    float rad_px = sz * 0.5 * squash_x * proj_scale * vp_sz.y / max(view_z, 0.25);
    if (rad_px < 0.65 && mode != 6u && mode != 8u) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}

    // Adaptive overdraw decimation deep inside thick clouds: fewer & larger puffs read as one body.
    if (is_cloud) {{
        float ld = p_cloud_read(pc.cloud_dens, pos, pc.cam.v.cloud_origin);
        if (ld > 18.0) {{
            if ((slot & 3u) != 0u) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}
            sz *= 1.52;
            col.a = min(col.a * 1.12, 0.92);
        }} else if (ld > 8.5) {{
            if ((slot & 1u) != 0u) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}
            sz *= 1.26;
            col.a = min(col.a * 1.06, 0.90);
        }}
    }}

    // Two-tier resolution split: lod_mode 1 = half-res, lod_mode 2 = quarter-res (near & large clouds).
    uint lod_mode = uint(pc.cam.v.near_cfg.z + 0.5);
    bool is_mega = is_cloud && (rad_px >= 90.0 || (view_z < 5.5 && sz >= 0.9));
    if ((lod_mode == 1u && is_mega) || (lod_mode == 2u && !is_mega)) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}
    // Cap absurd screen-filling near quads so camera-inside-smoke stays <= 3 ms at 1080p.
    float max_rad = (lod_mode == 2u) ? (vp_sz.y * 0.48) : (vp_sz.y * 0.72);
    if (is_cloud && rad_px > max_rad) {{
        float clamp_k = max_rad / max(rad_px, 1.0);
        sz *= clamp_k;
        rad_px = max_rad;
    }}

    vec2 quad[6] = vec2[6](
        vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(0.5, 0.5),
        vec2(-0.5, -0.5), vec2(0.5, 0.5), vec2(-0.5, 0.5)
    );
    vec2 q = quad[gl_VertexIndex];
    float c = cos(gp.misc.y); float sn = sin(gp.misc.y);
    vec3 wp;
    if (!is_rain_splash && stretch_vel && length(gp.vel_life.xyz) > 0.1) {{
        vec3 dir = normalize(gp.vel_life.xyz);
        vec3 view = normalize(cam_pos - pos);
        vec3 side = cross(view, dir);
        side = dot(side, side) > 1e-5 ? normalize(side) : right;
        float len = max(sz * (1.0 + length(gp.vel_life.xyz) * stretch_k * 0.18), sz);
        // Clamp minimum screen width so distant sparks/rain never break into dotted pixels at half-res.
        float min_w = (mode == 6u || mode == 8u) ? (2.6 * max(view_z, 0.25) / (proj_scale * vp_sz.y)) : 0.0;
        float w = max(sz * 0.60, min_w);
        wp = pos + side * (q.x * w) + dir * (q.y * len);
    }} else {{
        vec2 rq = vec2(q.x * c - q.y * sn, q.x * sn + q.y * c);
        wp = pos + right * (rq.x * sz * squash_x) + up * (rq.y * sz * squash_y);
    }}
    vec4 clip = pc.cam.v.view_proj * vec4(wp, 1.0);
    gl_Position = clip;
    v_uv = q + 0.5;
    v_col = col;
    uint packed_vol = floatBitsToUint(row.render_cfg.w);
    v_vol = uvec2(packed_vol & 0xffffu, (packed_vol >> 16u) & 0xffffu);
    v_meta = uvec4(row.flip_cfg.x, row.flip_cfg.y, row.flip_cfg.z, mode);
    v_misc = vec4(t, add_mix, sz * max(squash_x, squash_y), max(clip.w, 0.05));
    v_world = wp;
    v_radpx = rad_px;
}}
"#
    )
}

pub fn pool_render_frag_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
{POOL_COMMON}
layout(push_constant, scalar) uniform Push {{
    PRowBuf rows;
    PPartBuf parts;
    PU32Buf sorted;
    PFltBuf size_luts;
    PVec4Buf col_luts;
    PLightBuf lights;
    PCntBuf cnt;
    PCamBuf cam;
    PU32Buf cloud_dens;
    PU32Buf cloud_glow;
}} pc;

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec4 v_col;
layout(location = 2) flat in uvec4 v_meta;
layout(location = 3) in vec4 v_misc;
layout(location = 4) in vec3 v_world;
layout(location = 5) flat in uvec2 v_vol;
layout(location = 6) flat in float v_radpx;
layout(location = 0) out vec4 out_color;

vec3 blackbody(float heat) {{
    // ACES-friendly saturated combustion ramp: dark soot -> crimson -> fierce orange -> gold -> white core.
    float h = clamp(heat, 0.0, 1.35);
    vec3 soot = vec3(0.035, 0.030, 0.028);
    vec3 red = vec3(0.95, 0.11, 0.008);
    vec3 orange = vec3(1.0, 0.30, 0.022);
    vec3 gold = vec3(1.0, 0.64, 0.10);
    vec3 white = vec3(1.0, 0.94, 0.78);
    vec3 c = mix(soot, red, smoothstep(0.08, 0.28, h));
    c = mix(c, orange, smoothstep(0.24, 0.52, h));
    c = mix(c, gold, smoothstep(0.50, 0.86, h));
    return mix(c, white, smoothstep(0.86, 1.24, h));
}}

// Dual-lobe Henyey-Greenstein phase matching `shaders/render/air_seen.comp.glsl`.
float hg_phase(float g, float cos_t) {{
    float g2 = g * g;
    return (1.0 - g2) / (12.5663706 * pow(max(1.0 + g2 - 2.0 * g * cos_t, 1e-3), 1.5));
}}

float light_6way(vec3 dir_local, vec4 rlub, vec2 bf) {{
    float tx = (dir_local.x > 0.0) ? rlub.r : rlub.g;
    float ty = (dir_local.y > 0.0) ? rlub.b : rlub.a;
    float tz = (dir_local.z > 0.0) ? bf.x : bf.y;
    vec3 w = dir_local * dir_local;
    return clamp(w.x * tx + w.y * ty + w.z * tz, 0.18, 1.0);
}}

void main() {{
    uint tex = v_meta.x; uint cols = max(v_meta.y, 1u); uint rows = max(v_meta.z, 1u);
    uint mode = v_meta.w;
    bool is_cloud = (mode == 2u || mode == 3u || mode == 7u);

    // Fast analytic modes avoid flipbook sampling altogether.
    vec4 smp = vec4(1.0);
    vec4 rlub = vec4(0.78);
    vec2 bf_z = vec2(0.78);
    uint lod_mode = uint(pc.cam.v.near_cfg.z + 0.5);
    bool use_detail = (v_vol.x != 0u && v_vol.y != 0u) && is_cloud
        && v_misc.w < 20.0 && v_radpx >= 24.0 && lod_mode != 2u;

    if (mode == 11u || mode == 5u || mode == 6u || mode == 8u || mode == 9u || mode == 10u || mode == 12u) {{
        smp = vec4(1.0);
    }} else {{
        float total_f = float(cols * rows);
        float f = clamp(v_misc.x, 0.0, 0.999) * total_f;
        uint f0 = uint(f); uint f1 = min(f0 + 1u, cols * rows - 1u); float bf = fract(f);
        vec2 cell = vec2(1.0 / float(cols), 1.0 / float(rows));
        vec2 o0 = vec2(float(f0 % cols), float(f0 / cols));
        if (use_detail) {{
            vec4 mv0_s = look_level(v_vol.y, SMOOTH_CLAMP, (o0 + v_uv) * cell, 0.0);
            vec2 mv0 = (mv0_s.ba * 2.0 - 1.0) * 0.06;
            vec2 o1 = vec2(float(f1 % cols), float(f1 / cols));
            vec2 uv_a = clamp(v_uv - mv0 * bf, vec2(0.01), vec2(0.99));
            vec2 uv_b = clamp(v_uv + mv0 * (1.0 - bf), vec2(0.01), vec2(0.99));
            vec4 s0 = look_level(tex, SMOOTH_CLAMP, (o0 + uv_a) * cell, 0.0);
            vec4 s1 = look_level(tex, SMOOTH_CLAMP, (o1 + uv_b) * cell, 0.0);
            smp = mix(s0, s1, bf);
            if (smp.a * v_col.a < 0.009) discard;
            rlub = look_level(v_vol.x, SMOOTH_CLAMP, (o0 + uv_a) * cell, 0.0);
            bf_z = mv0_s.rg;
        }} else {{
            // Fast 1-fetch path for far/small/quarter-res puffs.
            smp = look_level(tex, SMOOTH_CLAMP, (o0 + v_uv) * cell, 0.0);
            if (smp.a * v_col.a < 0.009) discard;
        }}
    }}

    // Soft depth intersection scaled by actual puff diameter (no hard horizontal stairs on floor!).
    float soft_k = 1.0;
    uint depth_tex = floatBitsToUint(pc.cam.v.cam_up_tex.w);
    if (depth_tex != 0u && mode != 11u) {{
        vec2 whole = max(vec2(pc.cam.v.light_dir_w.w, pc.cam.v.light_col_h.w), vec2(1.0));
        ivec2 dsz = textureSize(textures[nonuniformEXT(depth_tex)], 0);
        ivec2 px = clamp(ivec2((gl_FragCoord.xy / whole) * vec2(dsz)), ivec2(0), dsz - 1);
        float sd = texelFetch(textures[nonuniformEXT(depth_tex)], px, 0).r;
        if (sd > 0.0) {{
            vec2 d_uv = (vec2(px) + 0.5) / vec2(dsz);
            float sw = p_lin_depth(pc.cam.v.inv_view_proj, d_uv, sd);
            float dz = sw - v_misc.w;
            if (dz <= 0.0) discard;
            float fade_scale = is_cloud ? 0.68 : 0.32;
            float fade_dist = max(v_misc.z * fade_scale, is_cloud ? 0.22 : 0.05);
            float t_s = clamp(dz / fade_dist, 0.0, 1.0);
            soft_k = t_s * t_s * (3.0 - 2.0 * t_s);
            if (soft_k < 0.006) discard;
        }}
    }}

    vec3 ldir = normalize(pc.cam.v.light_dir_w.xyz);
    vec3 lcol = pc.cam.v.light_col_h.rgb;
    vec3 amb = pc.cam.v.ambient_pad.rgb;
    uint sky_tex = floatBitsToUint(pc.cam.v.extra.y);
    if (sky_tex != 0u && is_cloud) {{
        vec3 sdir = vec3(0.0, 0.92, 0.39);
        vec2 suv = vec2(atan(sdir.z, sdir.x) / 6.2831853 + 0.5, acos(clamp(sdir.y, -1.0, 1.0)) / 3.1415926);
        amb = look_level(sky_tex, SMOOTH_REPEAT, suv, 5.0).rgb * pc.cam.v.extra.z * 0.56;
    }}
    uint sun_tex = floatBitsToUint(pc.cam.v.ambient_pad.w);
    if (sun_tex != 0u && is_cloud) {{
        vec2 whole = max(vec2(pc.cam.v.light_dir_w.w, pc.cam.v.light_col_h.w), vec2(1.0));
        float vis = look_level(sun_tex, SMOOTH_CLAMP, gl_FragCoord.xy / whole, 0.0).r;
        lcol *= mix(0.28, 1.0, clamp(vis, 0.0, 1.0));
    }}

    vec3 right = pc.cam.v.cam_right_soft.xyz;
    vec3 up = pc.cam.v.cam_up_tex.xyz;
    vec3 fwd = normalize(cross(right, up));
    vec3 vdir = normalize(pc.cam.v.cam_pos_thick.xyz - v_world);
    vec3 ldir_local = vec3(dot(ldir, right), dot(ldir, up), dot(ldir, fwd));
    vec3 rgb = v_col.rgb;
    float gain = pc.cam.v.extra.x;
    float mask_a = smp.a;

    if (mode == 11u) {{
        // Instant explosion flash burst with strict radial zero-border fade (never a diamond/square).
        vec2 qc = v_uv * 2.0 - 1.0;
        float r2 = dot(qc, qc);
        float edge = smoothstep(0.95, 0.30, sqrt(r2));
        mask_a = exp(-r2 * 7.5) * edge;
        rgb = vec3(1.0, 0.88, 0.56) * (max(gain, 1.5) * (2.2 + exp(-r2 * 16.0) * 3.2));
    }} else if (mode == 1u) {{
        // Fire: saturated licking orange-amber tongues with hot core (resists ACES peach washout).
        float heat = clamp(smp.r * 1.08 * (1.0 - v_misc.x * 0.68), 0.0, 1.15);
        rgb = blackbody(heat) * (0.24 + heat * 1.25) * clamp(gain * 0.16, 0.42, 1.18);
        mask_a = smoothstep(0.16, 0.64, smp.a);
    }} else if (mode == 5u) {{
        vec2 qc = v_uv * 2.0 - 1.0;
        float r2 = dot(qc, qc);
        float glow = exp(-r2 * 3.8);
        float core = exp(-r2 * 14.0);
        mask_a = clamp(glow * 0.92, 0.0, 1.0);
        rgb = mix(v_col.rgb * 0.9, vec3(0.88, 0.96, 1.0), core) * (gain * (0.85 + core * 1.2));
    }} else if (mode == 6u) {{
        // Sparks & embers (soft core prevents diagonal pixel-skipping at half-res).
        vec2 qc = v_uv * 2.0 - 1.0;
        float spark = exp(-(qc.x * qc.x * 5.5 + qc.y * qc.y * 2.6));
        mask_a = spark;
        rgb = mix(v_col.rgb, vec3(1.0, 0.96, 0.84), spark * 0.58) * (max(gain, 1.0) * 1.45);
    }} else if (mode == 12u) {{
        // Angular dark tumbling shrapnel shard (no hollow orange ring/donut).
        vec2 qc = v_uv * 2.0 - 1.0;
        float ang = atan(qc.y, qc.x);
        float poly = 0.62 + 0.18 * cos(ang * 3.0 + 0.7) + 0.10 * sin(ang * 5.0);
        float d = length(vec2(qc.x * 1.18, qc.y * 0.85)) / max(poly, 0.35);
        mask_a = smoothstep(0.95, 0.65, d);
        float face = clamp(0.45 + dot(normalize(vec2(qc.x, -qc.y) + 1e-4), vec2(0.5, 0.7)) * 0.45, 0.15, 1.0);
        rgb = vec3(0.055, 0.050, 0.046) * (amb * 0.8 + lcol * 0.6 * face + 0.04);
    }} else if (mode == 8u) {{
        // Rain streak: crisp delicate backlit streaks.
        vec2 qc = v_uv * 2.0 - 1.0;
        float streak = (1.0 - smoothstep(0.04, 0.24, abs(qc.x))) * (1.0 - smoothstep(0.20, 1.0, abs(qc.y)));
        mask_a = streak * 0.42;
        rgb = mix(vec3(0.66, 0.74, 0.84), vec3(0.92, 0.96, 1.0), streak) * (amb * 0.75 + lcol * 0.42 + 0.08);
    }} else if (mode == 9u) {{
        vec2 qc = v_uv * 2.0 - 1.0;
        mask_a = smoothstep(0.95, 0.12, length(qc));
        rgb = v_col.rgb * (amb * 0.85 + lcol * (0.75 + 0.35 * mask_a));
    }} else if (mode == 10u) {{
        vec2 qc = v_uv * 2.0 - 1.0;
        float pinch = mix(0.22, 0.92, 1.0 - qc.y * qc.y);
        float edge = length(vec2(qc.x / max(pinch, 0.15), qc.y * 1.05));
        mask_a = smoothstep(0.92, 0.72, edge);
        float vein = 1.0 - 0.25 * smoothstep(0.08, 0.0, abs(qc.x));
        rgb = v_col.rgb * vein * (amb * 0.65 + lcol * 0.75);
    }} else if (is_cloud) {{
        // Unified cloud shading shared across smoke, dust, and explosion soot.
        // 1. Scale-adaptive continuous 3D world-space noise dissolves circular puff boundaries at 1 m and 30 m.
        uint n3d = floatBitsToUint(pc.cam.v.near_cfg.w);
        float wn = 0.5;
        if (n3d != 0u) {{
            float n_freq = 0.46 / clamp(v_misc.z * 0.36, 0.65, 14.0);
            vec3 np = v_world * n_freq + vec3(0.0, -pc.cam.v.extra.w * 0.06, 0.0);
            float n0 = textureLod(sampler3D(texture_volumes[nonuniformEXT(n3d)], samplers[SMOOTH_REPEAT]), np, 0.0).r;
            float n1 = textureLod(sampler3D(texture_volumes[nonuniformEXT(n3d)], samplers[SMOOTH_REPEAT]), np * 2.3 + vec3(0.31, 0.17, 0.47), 0.0).r;
            wn = n0 * 0.62 + n1 * 0.38;
        }}
        float eroded = smp.a * (0.42 + 1.18 * wn) - (0.56 - wn) * 0.34;
        mask_a = smoothstep(0.04, 0.56, eroded);
        if (mask_a * v_col.a < 0.008) discard;

        // 2. Shared 3D cloud density shadow raymarch (smooth trilinear, matches `air_lit.comp.glsl`).
        vec4 co = pc.cam.v.cloud_origin;
        float cell_m = max(co.w, 0.25);
        float tau = p_cloud_read(pc.cloud_dens, v_world + ldir * (cell_m * 0.9), co) * 0.62
            + p_cloud_read(pc.cloud_dens, v_world + ldir * (cell_m * 2.3), co) * 0.82
            + p_cloud_read(pc.cloud_dens, v_world + ldir * (cell_m * 4.4), co) * 0.92;
        float sun_cloud = mix(exp(-tau * 0.65), exp(-tau * 0.20), 0.32);
        float up_tau = p_cloud_read(pc.cloud_dens, v_world + vec3(0.0, cell_m * 1.4, 0.0), co);
        float sky_occ = mix(0.22, 1.0, exp(-up_tau * 0.28));
        float glow_raw = p_cloud_read(pc.cloud_glow, v_world, co) * 0.6
            + p_cloud_read(pc.cloud_glow, v_world + vec3(0.0, -cell_m * 0.7, 0.0), co) * 0.4;
        float glow_k = (mode == 3u) ? 0.085 : 0.12;
        vec3 inner_glow = vec3(1.0, 0.46, 0.11) * min(glow_raw * glow_k, 1.35);

        // 3. Dual-lobe HG phase matching `air_seen.comp.glsl` + subtle 6-way crevice lighting.
        float toward = dot(-vdir, ldir);
        float hg = mix(hg_phase(-0.2, toward), hg_phase(0.65, toward), 0.6) * 2.8;
        float sun_6 = use_detail ? light_6way(ldir_local, rlub, bf_z) : 0.84;
        float sun_term = sun_cloud * sun_6 * (0.64 + hg * 0.48);

        // 4. Local lamp/flash lighting from slots 0..nl.
        vec3 dyn_l = vec3(0.0);
        uint nl = min(pc.cnt.v.light_count, 12u);
        for (uint li = 0u; li < nl; li++) {{
            FxLight l = pc.lights.v[li];
            vec3 d = l.pos_radius.xyz - v_world;
            float dist2 = dot(d, d);
            float r2 = l.pos_radius.w * l.pos_radius.w;
            if (dist2 < r2 && dist2 > 1e-4) {{
                float att = 1.0 - dist2 / r2;
                dyn_l += l.color_intensity.rgb * (l.color_intensity.w * att * att / (dist2 + 1.8)) * 0.07;
            }}
        }}
        dyn_l = min(dyn_l, vec3(1.3));

        vec3 total_l = amb * (0.34 + 0.66 * sky_occ) + lcol * sun_term + dyn_l + inner_glow;
        if (mode == 2u) {{
            // Smoke: exact `air_seen` linear neutral grey, soft charcoal underbelly near cloud base.
            vec3 base = v_col.rgb * (0.82 + 0.18 * smp.r) * mix(0.65, 1.0, sky_occ);
            rgb = base * total_l;
        }} else if (mode == 3u) {{
            // Dust: exact `air_seen` linear earth tone `(0.46, 0.40, 0.33)`.
            rgb = v_col.rgb * (total_l * (0.90 + 0.14 * hg));
        }} else {{
            // Explosion fireball: white -> gold -> orange -> crimson fissures -> dark charcoal soot -> smoke.
            float age_t = v_misc.x;
            float heat = clamp(smp.r * (1.18 - age_t * 1.62) + (wn - 0.50) * 0.42, 0.0, 1.24);
            vec3 soot_c = mix(vec3(0.018, 0.016, 0.015), vec3(0.36, 0.35, 0.34), smoothstep(0.45, 0.95, age_t));
            vec3 lit_soot = soot_c * (0.65 + 0.35 * smp.g) * total_l;
            vec3 fire_c = blackbody(heat) * (0.30 + heat * 1.12) * clamp(gain * 0.24, 0.65, 1.32);
            rgb = mix(lit_soot, fire_c, smoothstep(0.20, 0.64, heat));
        }}
        // Gentle horizon aerial lift prevents hard dark cut-out rims against bright sky.
        float dist_k = clamp(v_misc.w / 140.0, 0.0, 0.32);
        rgb = mix(rgb, amb * 1.15, dist_k * (1.0 - mask_a * 0.5));
        float qb = smoothstep(0.0, 0.10, min(min(v_uv.x, 1.0 - v_uv.x), min(v_uv.y, 1.0 - v_uv.y)));
        mask_a *= qb;
    }} else if (mode == 4u) {{
        vec2 qc = v_uv * 2.0 - 1.0;
        vec3 n = normalize(right * qc.x + up * (-qc.y) + fwd * sqrt(max(1.0 - dot(qc, qc), 0.12)));
        float fres = pow(max(1.0 - max(dot(n, vdir), 0.0), 1e-4), 3.0);
        vec3 h = normalize(ldir + vdir);
        float spec = pow(max(dot(n, h), 1e-4), 36.0);
        rgb = mix(vec3(0.28, 0.58, 0.80), rgb, 0.45) * (amb + lcol * 0.62)
            + lcol * (spec * 1.4 + fres * 0.5);
    }} else {{
        rgb *= (amb + lcol * 0.75);
    }}

    float a = clamp(mask_a * v_col.a * soft_k, 0.0, 1.0);
    float add = clamp(v_misc.y, 0.0, 1.0);
    out_color = vec4(rgb * a, a * (1.0 - add));
}}
"#
    )
}

/// Fullscreen triangle vertex shader for linear-depth bilateral particle merge.
pub fn pool_merge_vert_glsl() -> &'static str {
    r#"#version 460
#include "aero.glsl"
layout(location = 0) out vec2 v_uv;
void main() {
    vec2 p = vec2((gl_VertexIndex << 1) & 2, gl_VertexIndex & 2);
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#
}

/// Bilateral linear-depth upsample merging half-res or quarter-res particles onto the full-res scene.
pub fn pool_merge_frag_glsl() -> &'static str {
    r#"#version 460
#include "aero.glsl"
layout(push_constant, scalar) uniform Push {
    uint half_tex;
    uint depth_tex;
    vec2 inv_half;
    vec2 full_size;
    float near_plane;
    uint step_px;
} pc;
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;
float lin_z(float d, float np) {
    return (np > 0.0 && d > 1e-6) ? (np / d) : 1e5;
}
void main() {
    if (pc.depth_tex == 0u) {
        out_color = look_level(pc.half_tex, SMOOTH_CLAMP, v_uv, 0.0);
        return;
    }
    ivec2 fsz = ivec2(pc.full_size);
    ivec2 fpx = ivec2(clamp(v_uv * pc.full_size, vec2(0.0), pc.full_size - 1.0));
    float d_full = texelFetch(textures[nonuniformEXT(pc.depth_tex)], fpx, 0).r;
    float z_full = lin_z(d_full, pc.near_plane);
    vec2 hpos = v_uv / pc.inv_half - 0.5;
    vec2 base = floor(hpos);
    vec2 f = fract(hpos);
    ivec2 hmax = ivec2(textureSize(textures[nonuniformEXT(pc.half_tex)], 0)) - 1;
    int st = max(int(pc.step_px), 1);
    vec4 sum = vec4(0.0);
    float wsum = 0.0;
    for (int y = 0; y <= 1; y++) {
        for (int x = 0; x <= 1; x++) {
            ivec2 hp = clamp(ivec2(base) + ivec2(x, y), ivec2(0), hmax);
            vec4 c = texelFetch(textures[nonuniformEXT(pc.half_tex)], hp, 0);
            ivec2 dp = min(hp * st + ivec2(st / 2), fsz - 1);
            float d_h = texelFetch(textures[nonuniformEXT(pc.depth_tex)], dp, 0).r;
            float z_h = lin_z(d_h, pc.near_plane);
            float wb = ((x == 0) ? (1.0 - f.x) : f.x) * ((y == 0) ? (1.0 - f.y) : f.y);
            float wd = exp(-abs(z_h - z_full) / max(z_full * 0.14, 0.22));
            float w = wb * max(wd, 0.004);
            sum += c * w;
            wsum += w;
        }
    }
    out_color = (wsum > 1e-5) ? (sum / wsum) : vec4(0.0);
}
"#
}
