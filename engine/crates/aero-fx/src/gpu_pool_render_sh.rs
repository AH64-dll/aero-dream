//! Vertex, fragment, and linear-depth bilateral merge shaders for `GpuPoolFx`.
//! Delivers: zero-disc eroded smoke/ribbons, timed outside-in cooling fireballs,
//! lobed/shadowed ground-colored dust rings, uneven HDR bloom flashes, burning fire
//! (blue base, detached tongues, above smoke, sparks), 64-hit material bursts, and spare/iGPU fast path.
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
layout(location = 6) flat out vec4 v_extra; // rad_px, real_age_s, role_or_kind, origin_sc

// How much is seen of what is at a place, through the smoke before it.
float p_seen_through_air(vec3 from, vec3 to) {{
    float lost = 0.0;
    PAirs airs = PAirs(pc.cam.v.airs.xy);
    vec3 way = to - from;
    way = mix(way, vec3(1e-5), lessThan(abs(way), vec3(1e-5)));
    float reach = length(way);
    for (uint n = 0u; n < pc.cam.v.airs.z && lost < 5.0; n++) {{
        PAir a = airs.at[n];
        vec3 whole = vec3(a.size) * a.cell;
        vec3 t0 = (a.corner - from) / way, t1 = (a.corner + whole - from) / way;
        vec3 low = min(t0, t1), high = max(t0, t1);
        float near = max(max(low.x, low.y), max(low.z, 0.0)), far = min(min(high.x, high.y), min(high.z, 1.0));
        if (far <= near) continue;
        float gap = (far - near) / 10.0, sum = 0.0;
        for (int i = 0; i < 10; i++) {{
            vec3 uvw = (from + way * (near + gap * (float(i) + 0.5)) - a.corner) / whole;
            vec4 s = textureLod(sampler3D(texture_volumes[nonuniformEXT(a.smoke)], samplers[SMOOTH_CLAMP]), uvw, 0.0);
            sum += max(s.x, 0.0) + max(s.y, 0.0) + max(s.z, 0.0);
        }}
        lost += sum * gap * reach;
    }}
    return exp(-lost * 1.2);
}}

void main() {{
    uint slot = pc.sorted.v[gl_InstanceIndex];
    PoolParticle gp = pc.parts.v[slot];
    if (gp.vel_life.w <= 0.0 || gp.pos_age.w < 0.0) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}
    uint meta = floatBitsToUint(gp.misc.w);
    uint ei = meta & 0x3ffu;
    uint role = (meta >> 16u) & 0x7u;
    uint flag1 = (meta >> 19u) & 0x1u;
    PoolRow row = pc.rows.v[ei];
    float age_s = gp.pos_age.w;
    float t = clamp(age_s / gp.vel_life.w, 0.0, 1.0);
    uint lut_b = row.state.w * 64u;
    float tf = t * 63.0; uint i0 = uint(tf); uint i1 = min(i0 + 1u, 63u); float fr = tf - float(i0);
    uint base_mode = uint(row.render_cfg.z);
    uint mode = base_mode;
    uint tex_use = row.flip_cfg.x;
    uint smoke_tex = pc.cam.v.aux_cfg.x;
    bool is_spare = (pc.cam.v.aux_cfg.z != 0u);
    float sz = gp.misc.x * mix(pc.size_luts.v[lut_b + i0], pc.size_luts.v[lut_b + i1], fr);
    vec4 col = mix(pc.col_luts.v[lut_b + i0], pc.col_luts.v[lut_b + i1], fr) * row.tint;
    float add_mix = row.light_cfg.w;
    bool stretch_vel = (row.flip_cfg.w & 4u) != 0u;
    float stretch_k = row.render_cfg.x;
    bool is_rain_splash = (base_mode == 8u && gp.vel_life.w <= 0.25);
    float squash_x = 1.0;
    float squash_y = 1.0;
    float origin_sc = clamp(row.size_rot.y / 1.65, 0.15, 35.0);
    vec3 pos = gp.pos_age.xyz;
    vec3 orig = row.origin_tscale.xyz;

    if (base_mode == 7u) {{
        // Explosion timed layers: exact seconds-based envelopes!
        if (role == 0u) {{
            // Uneven HDR flash core (drives bloom lens glow, never a big round disc).
            mode = 11u;
            sz = gp.misc.x * (0.95 + t * 0.45);
            col = vec4(1.0, 0.96, 0.84, pow(max(1.0 - t, 0.0), 2.2));
            add_mix = 1.0;
        }} else if (role == 1u) {{
            // Fireball dome: full brightness at 0.03 s! Fast grow to 0.25 s, then slower.
            mode = 7u;
            float grow = (age_s < 0.25)
                ? mix(0.46, 1.38, pow(clamp(age_s / 0.25, 0.0, 1.0), 0.58))
                : 1.38 + (age_s - 0.25) * 0.55;
            sz = gp.misc.x * grow;
            float a_out = smoothstep(1.0, 0.44, t);
            col = vec4(0.55, 0.55, 0.55, a_out);
        }} else if (role == 2u) {{
            // Dust ring: body (NOT pancake!), samples real ground color from opaque G-buffer.
            mode = 3u;
            if (smoke_tex != 0u) tex_use = smoke_tex;
            sz = gp.misc.x * (0.68 + pow(t, 0.52) * 1.45);
            squash_x = 1.12; squash_y = 0.88;
            vec3 ground_c = vec3(0.46, 0.40, 0.33);
            uint sc_tex = pc.cam.v.aux_cfg.y;
            if (sc_tex != 0u) {{
                vec4 gc = pc.cam.v.view_proj * vec4(vec3(pos.x, max(orig.y - 0.05, pos.y - sz * 0.35), pos.z), 1.0);
                if (gc.w > 0.05) {{
                    vec2 guv = gc.xy / gc.w * 0.5 + 0.5;
                    if (guv.x > 0.01 && guv.x < 0.99 && guv.y > 0.01 && guv.y < 0.99) {{
                        vec3 srgb = look_level(sc_tex, SMOOTH_CLAMP, guv, 0.0).rgb;
                        vec3 lin = srgb * srgb;
                        ground_c = mix(vec3(0.46, 0.40, 0.33), clamp(lin * 1.15, vec3(0.10), vec3(0.85)), 0.65);
                    }}
                }}
            }}
            col = vec4(ground_c, smoothstep(0.0, 0.06, t) * smoothstep(1.0, 0.34, t) * 0.5);
        }} else if (role == 3u) {{
            mode = 6u;
            // Integer hash avoids GPU-dependent fract(sin) while varying streak length and brightness.
            uint sh = (slot * 747796405u) + 2891336453u;
            sh = ((sh >> ((sh >> 28u) + 4u)) ^ sh) * 277803737u;
            sh ^= sh >> 22u;
            float sv = float(sh & 0xffffffu) * (1.0 / 16777216.0);
            sz = gp.misc.x * (0.55 + 0.55 * sv);
            col = vec4(1.0, mix(0.62, 0.12, sqrt(t)), mix(0.22, 0.02, sqrt(t)), (1.0 - t * t) * (0.48 + 0.34 * sv));
            add_mix = 0.42; stretch_vel = true; stretch_k = 1.15 + 1.15 * sv;
        }} else if (role == 4u) {{
            mode = 12u;
            sz = gp.misc.x;
            col = vec4(0.10, 0.09, 0.08, smoothstep(1.0, 0.80, t));
            add_mix = 0.0;
        }} else if (role == 5u) {{
            // Mushroom smoke column: real neutral Smoke flipbook, thick opaque heart, feathery rim.
            mode = 2u;
            if (smoke_tex != 0u) tex_use = smoke_tex;
            sz = gp.misc.x * (0.78 + pow(t, 0.62) * 1.95);
            float col_in = smoothstep(0.0, 0.12, t);
            float col_out = smoothstep(1.0, 0.42, t);
            vec3 soot_mix = mix(vec3(0.11, 0.10, 0.10), vec3(0.45, 0.44, 0.43), smoothstep(0.14, 0.65, t));
            col = vec4(soot_mix, col_in * col_out * 0.88);
        }} else if (role == 6u) {{
            // Debris ribbon smoke trail: velocity-stretched, dark at stone, widens & tears to nothing!
            mode = 14u;
            if (smoke_tex != 0u) tex_use = smoke_tex;
            sz = gp.misc.x * (0.72 + t * 2.15);
            float a = smoothstep(0.0, 0.05, t) * pow(max(1.0 - t, 0.0), 1.45) * 0.52;
            vec3 tc = mix(vec3(0.09, 0.08, 0.08), vec3(0.42, 0.41, 0.40), smoothstep(0.0, 0.55, t));
            col = vec4(tc, a);
            stretch_vel = true; stretch_k = 3.2;
        }} else {{
            mode = 6u;
            sz = gp.misc.x * (0.70 + 0.30 * sin(t * 16.0 + float(slot)));
            // Taper embers softly past 0.7 s so smoke columns never fill with lingering yellow dots.
            float ember_a = smoothstep(0.0, 0.05, t) * pow(smoothstep(1.0, 0.22, t), 1.45) * 0.72;
            col = vec4(1.0, mix(0.62, 0.18, t), 0.04, ember_a);
            add_mix = 0.88; stretch_vel = false;
        }}
    }} else if (base_mode == 1u) {{
        // Burning fire sub-roles.
        if (role == 1u) {{
            // Blue-cyan-violet foot core tucked softly at the base of the flame.
            mode = 15u;
            sz = gp.misc.x * (0.68 + t * 0.16);
            col = vec4(0.20, 0.50, 1.0, smoothstep(0.0, 0.14, t) * smoothstep(1.0, 0.30, t) * 0.48);
            add_mix = 0.25;
            squash_x = 0.88; squash_y = 0.52;
        }} else if (role == 2u) {{
            // Dark wispy smoke rising ABOVE flames (never glowing white!).
            mode = 2u;
            if (smoke_tex != 0u) tex_use = smoke_tex;
            sz = gp.misc.x * (0.9 + pow(t, 0.65) * 2.4);
            col = vec4(0.18, 0.17, 0.17, smoothstep(0.0, 0.30, t) * smoothstep(1.0, 0.30, t) * 0.24);
            add_mix = 0.0;
        }} else if (role == 3u) {{
            // Dancing bright sparks.
            mode = 6u;
            sz = gp.misc.x;
            col = vec4(1.0, mix(0.55, 0.16, t), 0.05, smoothstep(0.0, 0.08, t) * (1.0 - t) * 0.95);
            add_mix = 0.94; stretch_vel = true; stretch_k = 1.2;
        }} else {{
            // Thin tall licking flame tongues that pinch & detach (zero add_mix avoids night whiteout!).
            mode = 1u;
            sz = gp.misc.x * mix(0.80, 1.10, sin(t * 2.4));
            squash_x = 0.68; squash_y = 1.56;
            col = vec4(1.0, 0.72, 0.30, smoothstep(0.0, 0.08, t) * smoothstep(1.0, 0.28, t) * 0.82);
            add_mix = 0.0;
        }}
    }} else if (base_mode == 13u) {{
        // Material-aware hit bursts (flag1 == 1 means secondary soft dust wisp).
        if (flag1 == 1u || role == 6u) {{
            mode = 3u;
            if (smoke_tex != 0u) tex_use = smoke_tex;
            sz = gp.misc.x * (0.7 + t * 1.6);
            vec3 dc = (role == 2u) ? vec3(0.58, 0.26, 0.18)
                : (role == 3u) ? vec3(0.46, 0.34, 0.22)
                : (role == 6u) ? vec3(0.40, 0.32, 0.22)
                : vec3(0.48, 0.46, 0.43);
            col = vec4(dc, smoothstep(0.0, 0.10, t) * smoothstep(1.0, 0.28, t) * 0.48);
            add_mix = 0.0;
        }} else if (role == 0u) {{
            // Metal sparks.
            mode = 6u;
            sz = gp.misc.x;
            col = vec4(1.0, mix(0.92, 0.35, t), mix(0.52, 0.05, t), (1.0 - t));
            add_mix = 0.95; stretch_vel = true; stretch_k = 2.0;
        }} else if (role == 1u || role == 2u) {{
            // Stone / brick chips.
            mode = 12u;
            sz = gp.misc.x;
            vec3 cc = (role == 2u) ? vec3(0.56, 0.22, 0.14) : vec3(0.42, 0.40, 0.37);
            col = vec4(cc, smoothstep(1.0, 0.72, t));
            add_mix = 0.0;
        }} else if (role == 3u) {{
            // Wood splinters.
            mode = 12u;
            sz = gp.misc.x;
            squash_x = 1.9; squash_y = 0.36;
            col = vec4(0.42, 0.27, 0.14, smoothstep(1.0, 0.72, t));
            add_mix = 0.0;
        }} else if (role == 4u) {{
            // Glass glitter!
            mode = 16u;
            sz = gp.misc.x * (0.8 + 0.4 * sin(t * 26.0 + float(slot)));
            col = vec4(0.84, 0.95, 1.0, (1.0 - t * 0.85));
            add_mix = 0.78;
        }} else {{
            // Water droplets.
            mode = 4u;
            sz = gp.misc.x;
            col = vec4(0.76, 0.90, 1.0, (1.0 - t * 0.65) * 0.88);
            add_mix = 0.12; stretch_vel = true; stretch_k = 0.85;
        }}
    }} else if (is_rain_splash) {{
        mode = 3u;
        if (smoke_tex != 0u) tex_use = smoke_tex;
        col = vec4(0.68, 0.76, 0.84, (1.0 - t) * 0.26);
        squash_x = 1.6; squash_y = 0.42;
        stretch_vel = false;
    }} else if (base_mode == 10u) {{
        // Leaves tumble, and no two have the same colour.
        float own = fract(float(slot) * 0.618034);
        float turn = sin(age_s * (3.0 + own * 4.0) + own * 40.0);
        squash_x = max(abs(turn), 0.12);
        col.rgb = mix(col.rgb * vec3(0.85, 0.55, 0.5), col.rgb * vec3(0.95, 1.35, 1.2), own) * (turn > 0.0 ? 1.0 : 0.75);
        col.a = smoothstep(0.0, 0.05, t) * smoothstep(1.0, 0.92, t);
    }} else {{
        float birth = smoothstep(0.0, 0.08, t);
        float death = smoothstep(1.0, 0.68, t);
        col.a *= birth * death;
    }}

    vec3 cam_pos = pc.cam.v.cam_pos_thick.xyz;
    vec3 right = pc.cam.v.cam_right_soft.xyz;
    vec3 up = pc.cam.v.cam_up_tex.xyz;
    vec3 fwd = normalize(cross(right, up));
    float view_z = dot(pos - cam_pos, -fwd);
    if (view_z < -sz) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}

    // Gently flatten smoke/dust touching the ground so puffs roll instead of bisecting the floor.
    bool is_cloud = (mode == 2u || mode == 3u || mode == 7u);
    if (is_cloud && pos.y < sz * 0.48 && pos.y >= -0.25) {{
        float g = clamp(1.0 - pos.y / max(sz * 0.48, 0.1), 0.0, 1.0);
        squash_x *= mix(1.0, 1.18, g);
        squash_y *= mix(1.0, 0.82, g);
    }}

    float near_fade = is_cloud ? smoothstep(0.18, 1.05, max(view_z, 0.0)) : 1.0;
    col.a *= near_fade;
    if (pc.cam.v.airs.z > 0u) col.a *= pow(p_seen_through_air(cam_pos, pos), mode == 6u ? 0.5 : 1.0); // what glows shines through
    if (col.a < 0.008) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}

    vec2 vp_sz = max(vec2(pc.cam.v.light_dir_w.w, pc.cam.v.light_col_h.w), vec2(1.0));
    float proj_scale = max(abs(pc.cam.v.view_proj[1][1]), 0.5);
    float rad_px = sz * 0.5 * squash_x * proj_scale * vp_sz.y / max(view_z, 0.25);
    if (rad_px < 0.65 && mode != 6u && mode != 8u && mode != 16u) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}

    // Adaptive overdraw decimation deep inside dense clouds.
    if (is_cloud) {{
        float ld = p_cloud_read(pc.cloud_dens, pos, pc.cam.v.cloud_origin);
        if (ld > 18.0) {{
            if ((slot & 3u) != 0u) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}
            sz *= 1.50; col.a = min(col.a * 1.12, 0.94);
        }} else if (ld > 8.5) {{
            if ((slot & 1u) != 0u) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}
            sz *= 1.24; col.a = min(col.a * 1.06, 0.92);
        }}
    }}

    // Two-tier resolution split; on slow GPUs (`is_spare`), ALL live particles draw in one quarter-res pass!
    uint lod_mode = uint(pc.cam.v.near_cfg.z + 0.5);
    bool is_mega = is_spare || (is_cloud && (rad_px >= 90.0 || (view_z < 5.5 && sz >= 0.9)));
    if ((lod_mode == 1u && is_mega) || (lod_mode == 2u && !is_mega)) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}
    float max_rad = (lod_mode == 2u) ? (vp_sz.y * (is_spare ? 0.36 : 0.48)) : (vp_sz.y * 0.72);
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
        float vlen = length(gp.vel_life.xyz);
        float len = (mode == 14u)
            ? max(sz * 1.45, vlen * 0.22 + sz * 0.8)
            : max(sz * (1.0 + vlen * stretch_k * 0.18), sz);
        float min_w = (mode == 6u || mode == 8u) ? (3.9 * max(view_z, 0.25) / (proj_scale * vp_sz.y)) : 0.0;
        float w = (mode == 14u) ? max(sz * 0.62, 0.06) : max(sz * (mode == 6u ? 0.20 : 0.60), min_w);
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
    v_meta = uvec4(tex_use, row.flip_cfg.y, row.flip_cfg.z, mode);
    v_misc = vec4(t, add_mix, sz * max(squash_x, squash_y), max(clip.w, 0.05));
    v_world = wp;
    v_extra = vec4(rad_px, age_s, float(role + ei * 8u), origin_sc);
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
layout(location = 6) flat in vec4 v_extra;
layout(location = 0) out vec4 out_color;

vec3 blackbody(float heat) {{
    float h = clamp(heat, 0.0, 1.45);
    vec3 soot = vec3(0.025, 0.022, 0.020);
    vec3 red = vec3(0.96, 0.10, 0.008);
    vec3 orange = vec3(1.0, 0.34, 0.022);
    vec3 gold = vec3(1.0, 0.68, 0.12);
    vec3 white = vec3(1.0, 0.96, 0.84);
    vec3 c = mix(soot, red, smoothstep(0.08, 0.28, h));
    c = mix(c, orange, smoothstep(0.22, 0.50, h));
    c = mix(c, gold, smoothstep(0.48, 0.84, h));
    return mix(c, white, smoothstep(0.84, 1.24, h));
}}

float hg_phase(float g, float cos_t) {{
    float g2 = g * g;
    return (1.0 - g2) / (12.5663706 * pow(max(1.0 + g2 - 2.0 * g * cos_t, 1e-3), 1.5));
}}

float light_6way(vec3 dir_local, vec4 rlub, vec2 bf) {{
    float tx = (dir_local.x > 0.0) ? rlub.r : rlub.g;
    float ty = (dir_local.y > 0.0) ? rlub.b : rlub.a;
    float tz = (dir_local.z > 0.0) ? bf.x : bf.y;
    vec3 w = dir_local * dir_local;
    return clamp(w.x * tx + w.y * ty + w.z * tz, 0.20, 1.0);
}}

// Smooth ray-cylinder shadow cast by the explosion's rising fireball/column onto dust rings.
float column_shadow(vec3 p, vec3 orig, float sc, vec3 ldir, float age_s) {{
    vec3 d = p - orig;
    float col_h = max(2.2 * sc, (1.6 + age_s * 3.8) * sc);
    float col_r = max(0.85 * sc, (0.75 + min(age_s, 1.2) * 0.95) * sc);
    float h_len2 = dot(ldir.xz, ldir.xz);
    float proj = dot(-d.xz, ldir.xz) / max(h_len2, 1e-4);
    float in_front = smoothstep(-col_r * 0.4, col_r * 0.9, proj);
    vec3 hit = p + ldir * max(proj, 0.0);
    float y_ok = smoothstep(orig.y - col_r * 0.5, orig.y + col_r * 0.3, hit.y)
        * smoothstep(orig.y + col_h + col_r * 0.9, orig.y + col_h - col_r * 0.6, hit.y);
    float dist = length(hit.xz - orig.xz);
    float umbra = smoothstep(col_r * 0.35, col_r * 1.55, dist);
    float dense_k = clamp(0.38 + age_s * 0.22, 0.38, 0.78) * in_front * y_ok;
    return mix(1.0, 1.0 - dense_k, 1.0 - umbra);
}}

float sample_erosion(uint n3d, vec3 wp, float sz, float time, float scroll_y) {{
    if (n3d == 0u) return 0.5;
    // Two high-contrast octaves scaled to THIS puff's diameter shred round silhouettes into wisps!
    float n_freq = 1.85 / max(sz, 0.20);
    vec3 np = wp * n_freq + vec3(0.0, -time * scroll_y, 0.0);
    float n0 = textureLod(sampler3D(texture_volumes[nonuniformEXT(n3d)], samplers[SMOOTH_REPEAT]), np, 0.0).r;
    float n1 = textureLod(sampler3D(texture_volumes[nonuniformEXT(n3d)], samplers[SMOOTH_REPEAT]), np * 2.55 + vec3(0.31, 0.17, 0.47), 0.0).r;
    return n0 * 0.54 + n1 * 0.46;
}}

void main() {{
    uint tex = v_meta.x; uint cols = max(v_meta.y, 1u); uint rows = max(v_meta.z, 1u);
    uint mode = v_meta.w;
    bool is_cloud = (mode == 2u || mode == 3u || mode == 7u);
    bool is_spare = (pc.cam.v.aux_cfg.z != 0u);
    uint ei_role = uint(v_extra.z + 0.5);
    uint role = ei_role & 7u;
    uint ei = ei_role >> 3u;
    float age_s = v_extra.y;
    float sc = v_extra.w;
    uint n3d = floatBitsToUint(pc.cam.v.near_cfg.w);

    vec4 smp = vec4(1.0);
    vec4 rlub = vec4(0.78);
    vec2 bf_z = vec2(0.78);
    uint lod_mode = uint(pc.cam.v.near_cfg.z + 0.5);
    bool use_detail = !is_spare && (v_vol.x != 0u && v_vol.y != 0u) && is_cloud
        && v_misc.w < 20.0 && v_extra.x >= 24.0 && lod_mode != 2u && mode != 3u && mode != 2u;

    if (mode >= 5u && mode != 7u && mode != 14u) {{
        smp = vec4(1.0);
    }} else {{
        float total_f = float(cols * rows);
        float f = clamp(v_misc.x, 0.0, 0.999) * total_f;
        uint f0 = uint(f); uint f1 = min(f0 + 1u, cols * rows - 1u); float bf = fract(f);
        vec2 cell = vec2(1.0 / float(cols), 1.0 / float(rows));
        vec2 o0 = vec2(float(f0 % cols), float(f0 / cols));
        // FlipbookKind::Fire has flame base at v=1 and pinched tip at v=0; flip so tongues point UP!
        vec2 f_uv = (mode == 1u) ? vec2(v_uv.x, 1.0 - v_uv.y) : v_uv;
        if (use_detail) {{
            vec4 mv0_s = look_level(v_vol.y, SMOOTH_CLAMP, (o0 + f_uv) * cell, 0.0);
            vec2 mv0 = (mv0_s.ba * 2.0 - 1.0) * 0.06;
            vec2 o1 = vec2(float(f1 % cols), float(f1 / cols));
            vec2 uv_a = clamp(f_uv - mv0 * bf, vec2(0.01), vec2(0.99));
            vec2 uv_b = clamp(f_uv + mv0 * (1.0 - bf), vec2(0.01), vec2(0.99));
            smp = mix(look_level(tex, SMOOTH_CLAMP, (o0 + uv_a) * cell, 0.0), look_level(tex, SMOOTH_CLAMP, (o1 + uv_b) * cell, 0.0), bf);
            if (smp.a * v_col.a < 0.008) discard;
            rlub = look_level(v_vol.x, SMOOTH_CLAMP, (o0 + uv_a) * cell, 0.0);
            bf_z = mv0_s.rg;
        }} else {{
            smp = look_level(tex, SMOOTH_CLAMP, (o0 + f_uv) * cell, 0.0);
            if (smp.a * v_col.a < 0.008) discard;
        }}
    }}

    // Soft depth intersection scaled by actual puff diameter (no hard floor steps).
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
            float fade_scale = is_cloud ? 0.65 : 0.30;
            float fade_dist = max(v_misc.z * fade_scale, is_cloud ? 0.20 : 0.05);
            float t_s = clamp(dz / fade_dist, 0.0, 1.0);
            soft_k = t_s * t_s * (3.0 - 2.0 * t_s);
            if (soft_k < 0.006) discard;
        }}
    }}

    vec3 ldir = normalize(pc.cam.v.light_dir_w.xyz);
    vec3 lcol = pc.cam.v.light_col_h.rgb;
    vec3 amb = pc.cam.v.ambient_pad.rgb;
    uint sky_tex = floatBitsToUint(pc.cam.v.extra.y);
    if (sky_tex != 0u && (is_cloud || mode == 14u)) {{
        vec3 sdir = vec3(0.0, 0.92, 0.39);
        vec2 suv = vec2(atan(sdir.z, sdir.x) / 6.2831853 + 0.5, acos(clamp(sdir.y, -1.0, 1.0)) / 3.1415926);
        amb = look_level(sky_tex, SMOOTH_REPEAT, suv, 5.0).rgb * pc.cam.v.extra.z * 0.58;
    }}
    uint sun_tex = floatBitsToUint(pc.cam.v.ambient_pad.w);
    if (sun_tex != 0u && (is_cloud || mode == 14u)) {{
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
    // What shines by itself is as bright as the rest of the picture allows: by day it isn't lost, and at night it isn't white.
    float shine = gain;
    if ((mode == 5u || mode == 6u) && pc.cam.v.meter.xy != uvec2(0u)) {{
        float seen = PMeter(pc.cam.v.meter.xy).light;
        float eye = exp2(clamp(-1.35 + clamp(seen - 3.0, -8.0, 4.0) * 0.14 - seen, -14.0, 8.0) + uintBitsToFloat(pc.cam.v.meter.z));
        shine = clamp(gain, 0.9 / eye, 2.6 / eye);
    }}
    float mask_a = smp.a;

    if (mode == 11u) {{
        // Uneven jagged starburst flash outputting high HDR radiance for the real `bloom` pass!
        vec2 qc = v_uv * 2.0 - 1.0;
        float r = length(qc);
        float ang = atan(qc.y, qc.x) + float(ei) * 1.1;
        float rays = 0.48 + 0.34 * cos(ang * 5.0 + 0.4) + 0.24 * sin(ang * 9.0 - 0.8) + 0.16 * cos(ang * 13.0);
        float warped_r = r / max(rays, 0.24);
        float core = exp(-r * r * 18.0);
        float spikes = exp(-warped_r * warped_r * 8.5) * smoothstep(0.96, 0.22, r);
        mask_a = clamp(core * 0.95 + spikes * 0.82, 0.0, 1.0);
        // True HDR output drives `render/bloom.comp.glsl` lens glow without turning into a round disc.
        rgb = mix(vec3(1.0, 0.72, 0.26), vec3(1.0, 0.97, 0.90), core) * (max(gain, 2.0) * (2.6 + core * 14.0));
    }} else if (mode == 15u) {{
        // Subtle hydrocarbon blue-cyan foot core tucked inside the base of burning flames.
        vec2 qc = v_uv * 2.0 - 1.0;
        float r = length(vec2(qc.x * 1.15, qc.y * 1.45 + 0.12));
        mask_a = exp(-r * r * 6.5) * smoothstep(0.88, 0.2, r);
        rgb = mix(vec3(0.12, 0.38, 0.95), vec3(0.58, 0.82, 1.0), mask_a) * clamp(gain * 0.24, 0.45, 1.35);
    }} else if (mode == 1u) {{
        // Fire: saturated licking orange-amber tongues with hot inner base (zero ACES whiteout!).
        float wn = sample_erosion(n3d, v_world, v_misc.z, pc.cam.v.extra.w, 1.4);
        float raw_h = sqrt(max(smp.r, 0.0));
        float base_hot = smoothstep(0.58, 0.04, v_uv.y);
        float heat = clamp(raw_h * (0.88 - v_misc.x * 0.56) + base_hot * 0.20 + (wn - 0.5) * 0.36, 0.0, 0.96);
        rgb = blackbody(heat) * (0.20 + heat * 0.72);
        mask_a = smoothstep(0.18, 0.62, smp.a * (0.48 + 0.95 * wn));
    }} else if (mode == 5u) {{
        vec2 qc = v_uv * 2.0 - 1.0;
        float r2 = dot(qc, qc);
        float glow = exp(-r2 * 3.8);
        float core = exp(-r2 * 14.0);
        mask_a = clamp(glow * 0.92, 0.0, 1.0);
        rgb = mix(v_col.rgb * 0.9, vec3(0.88, 0.96, 1.0), core * 0.7) * (shine * (0.85 + core * 1.2));
    }} else if (mode == 6u) {{
        // Razor-tapered sparks with zero blunt rectangular quad ends!
        vec2 qc = v_uv * 2.0 - 1.0;
        float end_fade = (1.0 - smoothstep(0.42, 1.0, abs(qc.y))) * (1.0 - smoothstep(0.35, 1.0, abs(qc.x)));
        float spark = exp(-(qc.x * qc.x * 3.6 + qc.y * qc.y * 2.2)) * end_fade;
        mask_a = spark;
        float hot = spark * 0.62 * (1.0 - v_misc.x) * (1.0 - v_misc.x);
        rgb = mix(v_col.rgb, vec3(1.0, 0.86, 0.55), hot) * (shine * mix(1.75, 0.7, sqrt(v_misc.x)));
    }} else if (mode == 16u) {{
        // Glass glitter: crisp sharp specular glint that twinkles strongly.
        vec2 qc = v_uv * 2.0 - 1.0;
        float star = max(exp(-(abs(qc.x) * 8.0 + abs(qc.y) * 2.5)), exp(-(abs(qc.y) * 8.0 + abs(qc.x) * 2.5)));
        float shard = smoothstep(0.55, 0.22, abs(qc.x) * 1.3 + abs(qc.y));
        mask_a = clamp(star * 0.85 + shard * 0.75, 0.0, 1.0);
        rgb = v_col.rgb * (max(gain, 1.0) * (1.2 + star * 2.4));
    }} else if (mode == 12u) {{
        // Angular tumbling shrapnel / stone chip / brick chip / wood splinter.
        vec2 qc = v_uv * 2.0 - 1.0;
        float ang = atan(qc.y, qc.x);
        float poly = 0.62 + 0.18 * cos(ang * 3.0 + 0.7) + 0.10 * sin(ang * 5.0);
        float d = length(vec2(qc.x * 1.18, qc.y * 0.85)) / max(poly, 0.35);
        mask_a = smoothstep(0.95, 0.65, d);
        float face = clamp(0.45 + dot(normalize(vec2(qc.x, -qc.y) + 1e-4), vec2(0.5, 0.7)) * 0.45, 0.15, 1.0);
        rgb = v_col.rgb * (amb * 0.85 + lcol * 0.75 * face + 0.04);
    }} else if (mode == 14u) {{
        // Tapered continuous debris smoke ribbon: thick/dark at stone, widens, thins, and tears!
        vec2 qc = v_uv * 2.0 - 1.0;
        float along = v_uv.y; // 0 = older tail, 1 = close to flying stone
        float half_w = mix(0.95, 0.30, along);
        float across = abs(qc.x) / max(half_w, 0.12);
        float wn = sample_erosion(n3d, v_world, max(v_misc.z * 0.75, 0.18), pc.cam.v.extra.w, 0.12);
        float taper = smoothstep(0.0, 0.25, along) * smoothstep(1.0, 0.82, along);
        float body = smoothstep(1.0, 0.08, across) * taper;
        float tear = body * (0.38 + 1.15 * wn) - (0.58 - wn) * (0.48 - along * 0.22);
        mask_a = smoothstep(0.10, 0.72, tear * smp.a);
        if (mask_a * v_col.a < 0.008) discard;
        rgb = v_col.rgb * (amb * 0.72 + lcol * 0.58);
    }} else if (mode == 8u) {{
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
        // A stalk below, widest under the middle, and a tip.
        float y = qc.y * 0.5 + 0.5;
        float wide = y < 0.14 ? 0.05 : 1.15 * pow((y - 0.14) / 0.86, 0.6) * (1.0 - (y - 0.14) / 0.86) + 0.02;
        wide *= 1.0 + 0.10 * sin(y * 46.0);
        mask_a = smoothstep(0.10, -0.04, abs(qc.x) - wide) * step(y, 0.98);
        float vein = 1.0 - 0.35 * smoothstep(0.07, 0.0, abs(qc.x)) - 0.15 * smoothstep(0.35, 0.0, abs(fract(y * 6.0 - abs(qc.x) * 2.0) - 0.5));
        rgb = v_col.rgb * vein * (amb * 0.65 + lcol * 0.75);
    }} else if (is_cloud) {{
        // 1. Scale-relative continuous 3D erosion + radial soft rim: wispy cauliflower, opaque core!
        vec2 qc = v_uv * 2.0 - 1.0;
        float r2d = length(qc);
        float rim_soft = (mode == 7u) ? (1.0 - smoothstep(0.46, 0.96, r2d)) : (1.0 - smoothstep(0.28, 0.94, r2d));
        float wn = sample_erosion(n3d, v_world, v_misc.z, pc.cam.v.extra.w, 0.08);
        float eroded = smp.a * rim_soft * (0.34 + 1.55 * wn) - (0.58 - wn) * 0.36;
        float edge_lo = (mode == 7u) ? 0.04 : 0.08;
        float edge_hi = (mode == 7u) ? 0.34 : 0.62;
        mask_a = smoothstep(edge_lo, edge_hi, eroded);
        // A small puff of dust is thin: one sees through its rim, and nowhere where it ends.
        float small = mode == 7u ? 0.0 : 1.0 - smoothstep(0.35, 1.3, v_misc.z);
        float haze = max(1.0 - r2d * r2d, 0.0);
        mask_a = mix(mask_a, haze * haze * (0.30 + 0.85 * wn) * smp.a, small);
        if (mask_a * v_col.a < 0.004) discard;

        // 2. Self-shadowing: 1-tap on spare/iGPU, 3-tap raymarch on fast, plus analytical column shadow!
        vec4 co = pc.cam.v.cloud_origin;
        float cell_m = max(co.w, 0.25);
        float tau = p_cloud_read(pc.cloud_dens, v_world + ldir * (cell_m * 1.1), co) * 0.85;
        if (!is_spare) {{
            tau += p_cloud_read(pc.cloud_dens, v_world + ldir * (cell_m * 2.4), co) * 0.75
                + p_cloud_read(pc.cloud_dens, v_world + ldir * (cell_m * 4.2), co) * 0.85;
        }}
        float sun_cloud = mix(exp(-tau * 0.68), exp(-tau * 0.20), 0.30);
        vec3 orig = pc.rows.v[ei].origin_tscale.xyz;
        if (mode == 3u && role == 2u) {{
            sun_cloud *= column_shadow(v_world, orig, sc, ldir, age_s);
        }}
        float up_tau = p_cloud_read(pc.cloud_dens, v_world + vec3(0.0, cell_m * 1.4, 0.0), co);
        float sky_occ = mix(0.24, 1.0, exp(-up_tau * 0.30));

        // 3. Pure blackbody warm internal glow (gated so weak stray glow never turns sky-lit smoke pink!).
        float glow_raw = p_cloud_read(pc.cloud_glow, v_world, co);
        float glow_gate = smoothstep(0.45, 2.2, glow_raw);
        float glow_k = (mode == 3u) ? 0.095 : 0.14;
        vec3 inner_glow = vec3(1.0, 0.56, 0.14) * (glow_gate * min(glow_raw * glow_k, 1.65));

        // 4. Directional hemisphere normal shading gives dust rings & columns true lit & shaded sides!
        vec3 surf_n = normalize(right * qc.x * 0.65 + up * (-qc.y * 0.75 + 0.45) + fwd * max(sqrt(max(1.0 - r2d * r2d, 0.0)), 0.15));
        float ndl = clamp(dot(surf_n, ldir) * 0.5 + 0.5, 0.0, 1.0);
        float toward = dot(-vdir, ldir);
        float hg = mix(hg_phase(-0.2, toward), hg_phase(0.65, toward), 0.6) * 2.8;
        float sun_6 = use_detail ? light_6way(ldir_local, rlub, bf_z) : mix(0.45, 1.0, ndl);
        float sun_term = sun_cloud * sun_6 * (0.52 + ndl * 0.38 + hg * 0.46);

        vec3 dyn_l = vec3(0.0);
        uint nl = is_spare ? 0u : min(pc.cnt.v.light_count, 10u);
        for (uint li = 0u; li < nl; li++) {{
            FxLight l = pc.lights.v[li];
            vec3 d = l.pos_radius.xyz - v_world;
            float dist2 = dot(d, d);
            float r2 = l.pos_radius.w * l.pos_radius.w;
            if (dist2 < r2 && dist2 > 1e-4) {{
                float att = 1.0 - dist2 / r2;
                dyn_l += l.color_intensity.rgb * (l.color_intensity.w * att * att / (dist2 + 1.8)) * 0.075;
            }}
        }}
        dyn_l = min(dyn_l, vec3(1.5));

        vec3 total_l = amb * (0.30 + 0.70 * sky_occ * (0.72 + 0.28 * ndl)) + lcol * sun_term + dyn_l + inner_glow;
        if (mode == 2u) {{
            // Smoke: true neutral linear albedo (uses neutral `smoke_tex` so never heat-tinted!).
            vec3 base = v_col.rgb * (0.78 + 0.22 * smp.r) * mix(0.62, 1.0, sky_occ);
            rgb = base * total_l;
        }} else if (mode == 3u) {{
            // Dust ring: ground-sampled albedo with bold lit top vs shaded underside & column shadow.
            float lift = mix(0.58, 1.15, clamp(0.5 - qc.y * 0.5, 0.0, 1.0));
            rgb = v_col.rgb * lift * total_l;
        }} else {{
            // Fireball: scale-invariant outside-in cooling (matches velocity scaling sqrt(sc)!).
            float raw_h = sqrt(max(smp.r, 0.0));
            float ball_r = max(sc * 1.1 + sqrt(sc) * 1.6 * age_s, 0.35);
            float r_frac = clamp(length(v_world - orig) / ball_r, 0.0, 1.35);
            float cool_out = r_frac * smoothstep(0.06, 0.55, age_s) * 0.62;
            float time_cool = smoothstep(0.14, 1.05, age_s);
            float turb = (wn - 0.48) * 0.72;
            float heat = clamp(raw_h * (1.22 - time_cool * 0.85 - cool_out) + turb, 0.0, 1.08);
            // Deep glowing ember cracks survive until ~0.85 s while outer lobes turn charcoal soot.
            float ember_cracks = smoothstep(0.50, 0.80, wn) * (1.0 - smoothstep(0.70, 1.12, age_s)) * (1.0 - r_frac * 0.30);
            heat = max(heat, ember_cracks * 0.84);
            vec3 soot_c = mix(vec3(0.022, 0.020, 0.019), vec3(0.36, 0.35, 0.34), smoothstep(0.75, 1.85, age_s));
            vec3 lit_soot = soot_c * (0.62 + 0.38 * smp.g) * total_l;
            // Saturated ACES fuel ramp: blazing orange/crimson/gold (never flat beige-grey!).
            vec3 fire_c = blackbody(heat * 0.92) * vec3(1.0, 0.72, 0.5) * (0.36 + heat * 1.35) * (max(gain, 1.0) * 0.7);
            // Subtle white-hot inner flash core only at the very start (0..0.10 s).
            float young_core = (1.0 - smoothstep(0.02, 0.12, age_s)) * (1.0 - smoothstep(0.0, 0.72, r_frac));
            fire_c += vec3(1.0, 0.82, 0.42) * young_core * 1.8;
            rgb = mix(lit_soot, fire_c, smoothstep(0.28, 0.58, heat));
        }}
        float dist_k = clamp(v_misc.w / 900.0, 0.0, 0.30);
        rgb = mix(rgb, amb * 1.10, dist_k * (1.0 - mask_a * 0.5));
        float qb = smoothstep(0.0, 0.12, min(min(v_uv.x, 1.0 - v_uv.x), min(v_uv.y, 1.0 - v_uv.y)));
        mask_a *= qb;
    }} else if (mode == 4u) {{
        vec2 qc = v_uv * 2.0 - 1.0;
        vec3 n = normalize(right * qc.x + up * (-qc.y) + fwd * sqrt(max(1.0 - dot(qc, qc), 0.12)));
        float fres = pow(max(1.0 - max(dot(n, vdir), 0.0), 1e-4), 3.0);
        vec3 h = normalize(ldir + vdir);
        float spec = pow(max(dot(n, h), 1e-4), 36.0);
        vec3 water = mix(vec3(0.28, 0.58, 0.80), rgb, 0.45) * (amb + lcol * 0.62) + lcol * (spec * 1.4 + fres * 0.5);
        // With a strong or dark colour of its own it is paint or blood, which mirrors little.
        float most = max(max(rgb.r, rgb.g), rgb.b), least = min(min(rgb.r, rgb.g), rgb.b);
        float own = smoothstep(0.15, 0.6, max(1.0 - least / max(most, 1e-3), 1.0 - most));
        rgb = mix(water, rgb * (amb + lcol * 0.62) + lcol * (spec * 0.2 + fres * 0.03), own);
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
