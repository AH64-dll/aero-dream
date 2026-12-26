//! Vertex and fragment shaders for `GpuPoolFx` (fire, 6-way smoke, dust Mie, water Fresnel, magic).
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
}} pc;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec4 v_col;
layout(location = 2) flat out uvec4 v_meta; // tex, cols, rows, kind_mode
layout(location = 3) out vec4 v_misc;       // age_t, add_mix, soft_depth, view_z
layout(location = 4) out vec3 v_world;

void main() {{
    uint slot = pc.sorted.v[gl_InstanceIndex];
    PoolParticle gp = pc.parts.v[slot];
    if (gp.vel_life.w <= 0.0) {{ gl_Position = vec4(2.0, 2.0, 2.0, 1.0); return; }}
    uint meta = floatBitsToUint(gp.misc.w);
    uint ei = meta & 0x3ffu;
    PoolRow row = pc.rows.v[ei];
    float t = clamp(gp.pos_age.w / gp.vel_life.w, 0.0, 1.0);
    uint lut_b = row.state.w * 64u;
    float tf = t * 63.0; uint i0 = uint(tf); uint i1 = min(i0 + 1u, 63u); float fr = tf - float(i0);
    float sz = gp.misc.x * mix(pc.size_luts.v[lut_b + i0], pc.size_luts.v[lut_b + i1], fr);
    vec4 col = mix(pc.col_luts.v[lut_b + i0], pc.col_luts.v[lut_b + i1], fr) * row.tint;
    // Smooth birth/death fade removes popping.
    float birth = smoothstep(0.0, 0.09, t);
    float death = smoothstep(1.0, 0.78, t);
    col.a *= birth * death;

    vec2 quad[6] = vec2[6](
        vec2(-0.5, -0.5), vec2(0.5, -0.5), vec2(0.5, 0.5),
        vec2(-0.5, -0.5), vec2(0.5, 0.5), vec2(-0.5, 0.5)
    );
    vec2 q = quad[gl_VertexIndex];
    vec3 right = pc.cam.v.cam_right_soft.xyz;
    vec3 up = pc.cam.v.cam_up_tex.xyz;
    float c = cos(gp.misc.y); float sn = sin(gp.misc.y);
    vec3 pos = gp.pos_age.xyz;
    vec3 wp;
    if ((row.flip_cfg.w & 4u) != 0u && length(gp.vel_life.xyz) > 0.1) {{
        vec3 dir = normalize(gp.vel_life.xyz);
        vec3 view = normalize(pc.cam.v.cam_pos_thick.xyz - pos);
        vec3 side = cross(view, dir);
        side = dot(side, side) > 1e-5 ? normalize(side) : right;
        float len = max(sz * (1.0 + length(gp.vel_life.xyz) * row.render_cfg.x * 0.2), sz);
        wp = pos + side * (q.x * sz * 0.65) + dir * (q.y * len);
    }} else {{
        vec2 rq = vec2(q.x * c - q.y * sn, q.x * sn + q.y * c) * sz;
        wp = pos + right * rq.x + up * rq.y;
    }}
    vec4 clip = pc.cam.v.view_proj * vec4(wp, 1.0);
    gl_Position = clip;
    v_uv = q + 0.5;
    v_col = col;
    v_meta = uvec4(row.flip_cfg.x, row.flip_cfg.y, row.flip_cfg.z, uint(row.render_cfg.z));
    v_misc = vec4(t, row.light_cfg.w, row.spin_fric.w, clip.w);
    v_world = wp;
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
}} pc;

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec4 v_col;
layout(location = 2) flat in uvec4 v_meta;
layout(location = 3) in vec4 v_misc;
layout(location = 4) in vec3 v_world;
layout(location = 0) out vec4 out_color;

void main() {{
    uint tex = v_meta.x; uint cols = max(v_meta.y, 1u); uint rows = max(v_meta.z, 1u);
    uint mode = v_meta.w;
    float total_f = float(cols * rows);
    float f = clamp(v_misc.x, 0.0, 0.999) * total_f;
    uint f0 = uint(f); uint f1 = min(f0 + 1u, cols * rows - 1u); float bf = fract(f);
    vec2 cell = vec2(1.0 / float(cols), 1.0 / float(rows));
    vec2 uv0 = (vec2(float(f0 % cols), float(f0 / cols)) + v_uv) * cell;
    vec2 uv1 = (vec2(float(f1 % cols), float(f1 / cols)) + v_uv) * cell;
    vec4 s0 = look_level(tex, SMOOTH_CLAMP, uv0, 0.0);
    vec4 s1 = look_level(tex, SMOOTH_CLAMP, uv1, 0.0);
    vec4 smp = mix(s0, s1, bf);
    if (smp.a * v_col.a < 0.004) discard;

    // Soft depth intersection fade scaled by distance/size so 5 cm and 100 m stay seamless.
    float soft_k = 1.0;
    uint depth_tex = floatBitsToUint(pc.cam.v.cam_up_tex.w);
    if (depth_tex != 0u && v_misc.z > 0.0) {{
        vec2 whole = max(vec2(pc.cam.v.light_dir_w.w, pc.cam.v.light_col_h.w), vec2(1.0));
        vec2 suv = gl_FragCoord.xy / whole;
        ivec2 px = ivec2(suv * vec2(textureSize(textures[nonuniformEXT(depth_tex)], 0)));
        float sd = texelFetch(textures[nonuniformEXT(depth_tex)], px, 0).r;
        if (sd > 0.0) {{
            float sw = p_lin_depth(pc.cam.v.inv_view_proj, suv, sd);
            float dz = sw - v_misc.w;
            if (dz <= 0.0) discard;
            float fade_dist = max(v_misc.z * clamp(v_misc.w * 0.12, 0.25, 4.0), 0.03);
            float t = clamp(dz / fade_dist, 0.0, 1.0);
            soft_k = t * t * (3.0 - 2.0 * t);
        }}
    }}
    vec3 ldir = normalize(pc.cam.v.light_dir_w.xyz);
    vec3 lcol = pc.cam.v.light_col_h.rgb;
    uint sun_tex = floatBitsToUint(pc.cam.v.ambient_pad.w);
    if (sun_tex != 0u) {{
        vec2 whole = max(vec2(pc.cam.v.light_dir_w.w, pc.cam.v.light_col_h.w), vec2(1.0));
        float vis = look_level(sun_tex, SMOOTH_CLAMP, gl_FragCoord.xy / whole, 0.0).r;
        lcol *= mix(0.28, 1.0, clamp(vis, 0.0, 1.0));
    }}
    vec3 amb = pc.cam.v.ambient_pad.rgb;
    uint sky_tex = floatBitsToUint(pc.cam.v.extra.y);
    if (sky_tex != 0u) {{
        vec3 sdir = normalize(vec3(0.0, 0.7, 0.3));
        vec2 suv = vec2(atan(sdir.z, sdir.x) / 6.2831853 + 0.5, acos(clamp(sdir.y, -1.0, 1.0)) / 3.1415926);
        amb = look_level(sky_tex, SMOOTH_REPEAT, suv, 5.0).rgb * pc.cam.v.extra.z * 0.45;
    }}
    vec3 vdir = normalize(pc.cam.v.cam_pos_thick.xyz - v_world);
    vec3 right = pc.cam.v.cam_right_soft.xyz;
    vec3 up = pc.cam.v.cam_up_tex.xyz;
    vec3 fwd = normalize(cross(right, up));
    vec3 rgb = smp.rgb * v_col.rgb;
    float gain = pc.cam.v.extra.x;
    float mask_a = smp.a;

    if (mode == 1u) {{
        // Fire: rich deep-orange tongue edge into hot gold core (glows through bloom).
        float core = pow(max(smp.a, 1e-4), 1.55) * clamp(1.0 - v_misc.x * 0.7, 0.0, 1.0);
        rgb = mix(vec3(0.90, 0.16, 0.015), vec3(1.0, 0.82, 0.28), core) * (gain * (0.7 + core * 1.1));
    }} else if (mode == 5u) {{
        // Magic / portal: soft luminous core with rich colored halo (no hollow ring bubbles).
        vec2 qc = v_uv * 2.0 - 1.0;
        float r2 = dot(qc, qc);
        float glow = exp(-r2 * 3.8);
        float core = exp(-r2 * 14.0);
        mask_a = clamp(glow * 0.92, 0.0, 1.0);
        rgb = mix(v_col.rgb * 0.9, vec3(0.88, 0.96, 1.0), core) * (gain * (0.85 + core * 1.2));
    }} else if (mode == 6u) {{
        // Sparks: hot stretched ember needle glowing cleanly through bloom.
        vec2 qc = v_uv * 2.0 - 1.0;
        float spark = exp(-(qc.x * qc.x * 16.0 + qc.y * qc.y * 2.6));
        mask_a = max(mask_a, spark);
        rgb = mix(rgb, vec3(1.0, 0.96, 0.82), spark * 0.65) * (gain * 1.55);
    }} else if (mode == 8u) {{
        // Rain: sleek antialiased tapered water streak along velocity.
        vec2 qc = v_uv * 2.0 - 1.0;
        float streak = (1.0 - smoothstep(0.18, 0.65, abs(qc.x))) * (1.0 - smoothstep(0.35, 1.0, abs(qc.y)));
        mask_a = streak * 0.8;
        rgb = mix(vec3(0.55, 0.72, 0.90), vec3(0.95, 0.98, 1.0), streak) * (amb * 0.65 + lcol * 0.55 + 0.08);
    }} else if (mode == 9u) {{
        // Snow: soft feathered crystal flake with gentle sun sparkle.
        vec2 qc = v_uv * 2.0 - 1.0;
        float d = length(qc);
        mask_a = smoothstep(0.95, 0.12, d);
        rgb = v_col.rgb * (amb * 0.85 + lcol * (0.75 + 0.35 * mask_a));
    }} else if (mode == 10u) {{
        // Autumn leaf: tapered elliptical blade with midrib shading.
        vec2 qc = v_uv * 2.0 - 1.0;
        float pinch = mix(0.22, 0.92, 1.0 - qc.y * qc.y);
        float edge = length(vec2(qc.x / max(pinch, 0.15), qc.y * 1.05));
        mask_a = smoothstep(0.92, 0.72, edge);
        float vein = 1.0 - 0.25 * smoothstep(0.08, 0.0, abs(qc.x));
        rgb = v_col.rgb * vein * (amb * 0.65 + lcol * 0.75);
    }} else {{
        vec3 dyn_l = vec3(0.0);
        uint nl = min(pc.cnt.v.light_count, 16u);
        for (uint li = 0u; li < nl; li++) {{
            FxLight l = pc.lights.v[li];
            vec3 d = l.pos_radius.xyz - v_world;
            float dist2 = dot(d, d);
            float r2 = l.pos_radius.w * l.pos_radius.w;
            if (dist2 < r2) {{
                float att = 1.0 - dist2 / r2;
                dyn_l += l.color_intensity.rgb * (l.color_intensity.w * att * att / (dist2 + 1.2)) * 0.14;
            }}
        }}
        dyn_l = min(dyn_l, vec3(1.6));
        if (mode == 2u) {{
            // Smoke: gradient normal lighting with Beer-Lambert self-shadow + forward scatter + fire bounce.
            vec2 e = cell * 0.08;
            float ax = look_level(tex, SMOOTH_CLAMP, uv0 + vec2(e.x, 0.0), 0.0).a
                     - look_level(tex, SMOOTH_CLAMP, uv0 - vec2(e.x, 0.0), 0.0).a;
            float ay = look_level(tex, SMOOTH_CLAMP, uv0 + vec2(0.0, e.y), 0.0).a
                     - look_level(tex, SMOOTH_CLAMP, uv0 - vec2(0.0, e.y), 0.0).a;
            vec2 qc = v_uv * 2.0 - 1.0;
            vec3 n = normalize(right * (-ax * 2.8 + qc.x * 0.45) + up * (ay * 2.8 - qc.y * 0.45) + fwd * 0.72);
            float ndl = max(dot(n, ldir), 0.0);
            float scatter = pow(max(dot(-vdir, ldir), 1e-4), 4.0) * (1.0 - smp.a * 0.6) * 0.45;
            float shadow_self = exp(-smp.a * 1.55);
            rgb *= (amb * 0.58 + lcol * (ndl * 0.42 * shadow_self + 0.08 + scatter) + dyn_l * 1.8);
        }} else if (mode == 3u) {{
            // Dust in sunbeams: warm soft golden Mie forward scattering.
            vec2 qc = v_uv * 2.0 - 1.0;
            float soft_dot = exp(-dot(qc, qc) * 3.2);
            mask_a = max(mask_a * 0.6, soft_dot * 0.75);
            float mie = pow(max(dot(-vdir, ldir), 1e-4), 3.0);
            rgb = mix(v_col.rgb, vec3(1.0, 0.88, 0.62), 0.55) * (amb * 0.65 + lcol * (0.9 + mie * 3.0) + dyn_l * 0.6);
        }} else if (mode == 4u) {{
            // Water splash: blue-tinted refractive body + crisp Fresnel rim & sun specular glint.
            vec2 qc = v_uv * 2.0 - 1.0;
            vec3 n = normalize(right * qc.x + up * (-qc.y) + fwd * sqrt(max(1.0 - dot(qc, qc), 0.12)));
            float fres = pow(max(1.0 - max(dot(n, vdir), 0.0), 1e-4), 3.0);
            vec3 h = normalize(ldir + vdir);
            float spec = pow(max(dot(n, h), 1e-4), 36.0);
            rgb = mix(vec3(0.28, 0.58, 0.80), rgb, 0.45) * (amb + lcol * 0.62)
                + lcol * (spec * 1.6 + fres * 0.55) + dyn_l * 0.3;
        }} else if (mode == 7u) {{
            // Explosion: incandescent orange-gold bloom core cooling into dark billowing soot.
            float heat = clamp(1.0 - v_misc.x * 2.25, 0.0, 1.0);
            vec3 soot = vec3(0.055, 0.050, 0.050) * (amb * 0.7 + lcol * 0.42 + dyn_l * 0.7);
            vec3 fire_c = mix(vec3(0.92, 0.18, 0.015), vec3(1.0, 0.84, 0.32), pow(max(heat * smp.a, 1e-4), 1.35));
            rgb = mix(soot, fire_c * max(gain * 0.58, 1.25), smoothstep(0.08, 0.72, heat));
        }} else {{
            rgb *= (amb + lcol * 0.75 + dyn_l);
        }}
    }}

    float a = clamp(mask_a * v_col.a * soft_k, 0.0, 1.0);
    if (mode == 3u) a = clamp(a * 1.85, 0.0, 1.0);
    float add = clamp(v_misc.y, 0.0, 1.0);
    out_color = vec4(rgb * a, a * (1.0 - add));
}}
"#
    )
}

/// Fullscreen triangle vertex shader for depth-aware half-resolution particle merge.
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

/// Bilateral depth-aware upsample merging half-res particles onto the full-res scene.
pub fn pool_merge_frag_glsl() -> &'static str {
    r#"#version 460
#include "aero.glsl"
layout(push_constant, scalar) uniform Push {
    uint half_tex;
    uint depth_tex;
    vec2 inv_half;
    vec2 full_size;
    float edge_sharp;
    uint pad;
} pc;
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;
void main() {
    if (pc.depth_tex == 0u) {
        out_color = look_level(pc.half_tex, SMOOTH_CLAMP, v_uv, 0.0);
        return;
    }
    ivec2 fpx = ivec2(clamp(v_uv * pc.full_size, vec2(0.0), pc.full_size - 1.0));
    float d_full = texelFetch(textures[nonuniformEXT(pc.depth_tex)], fpx, 0).r;
    vec2 hpos = v_uv / pc.inv_half - 0.5;
    vec2 base = floor(hpos);
    vec2 f = fract(hpos);
    ivec2 hmax = ivec2(textureSize(textures[nonuniformEXT(pc.half_tex)], 0)) - 1;
    vec4 sum = vec4(0.0);
    float wsum = 0.0;
    for (int y = 0; y <= 1; y++) {
        for (int x = 0; x <= 1; x++) {
            ivec2 hp = clamp(ivec2(base) + ivec2(x, y), ivec2(0), hmax);
            vec4 c = texelFetch(textures[nonuniformEXT(pc.half_tex)], hp, 0);
            ivec2 dp = min(hp * 2 + ivec2(1), ivec2(pc.full_size) - 1);
            float d_h = texelFetch(textures[nonuniformEXT(pc.depth_tex)], dp, 0).r;
            float wb = ((x == 0) ? (1.0 - f.x) : f.x) * ((y == 0) ? (1.0 - f.y) : f.y);
            float wd = exp(-abs(d_h - d_full) * pc.edge_sharp);
            float w = wb * max(wd, 0.002);
            sum += c * w;
            wsum += w;
        }
    }
    out_color = (wsum > 1e-5) ? (sum / wsum) : vec4(0.0);
}
"#
}
