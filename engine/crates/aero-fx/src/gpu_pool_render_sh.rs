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

    if (mode == 1u) {{
        // Fire: rich deep-orange tongue edge into hot gold core (no flat white clipping).
        float core = pow(max(smp.a, 1e-4), 1.65) * clamp(1.0 - v_misc.x * 0.72, 0.0, 1.0);
        rgb = mix(vec3(0.88, 0.14, 0.015), vec3(1.0, 0.78, 0.24), core) * (gain * (0.65 + core * 0.85));
    }} else if (mode == 5u || mode == 6u) {{
        // Magic / sparks: emissive tinted core without wasted dynamic-light loop.
        vec3 base_m = (mode == 5u) ? mix(vec3(0.28, 0.36, 1.0), vec3(0.72, 0.92, 1.0), smp.a) : rgb;
        rgb = base_m * (gain * (mode == 5u ? 0.95 : 1.35));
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
        dyn_l = min(dyn_l, vec3(1.4));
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
            // Dust in sunbeams: warm golden Mie forward scattering.
            float mie = pow(max(dot(-vdir, ldir), 1e-4), 3.0);
            rgb = mix(rgb, vec3(1.0, 0.88, 0.62), 0.55) * (amb * 0.6 + lcol * (0.85 + mie * 3.0) + dyn_l * 0.5);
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
            // Explosion: incandescent orange-gold core cooling swiftly into dark billowing soot.
            float heat = clamp(1.0 - v_misc.x * 2.35, 0.0, 1.0);
            vec3 soot = vec3(0.055, 0.050, 0.050) * (amb * 0.7 + lcol * 0.42 + dyn_l * 0.7);
            vec3 fire_c = mix(vec3(0.85, 0.16, 0.015), vec3(1.0, 0.76, 0.26), pow(max(heat * smp.a, 1e-4), 1.4));
            rgb = mix(soot, fire_c * min(gain, 1.45) * 0.78, smoothstep(0.10, 0.75, heat));
        }} else {{
            rgb *= (amb + lcol * 0.75 + dyn_l);
        }}
    }}

    float a = clamp(smp.a * v_col.a * soft_k, 0.0, 1.0);
    if (mode == 3u) a = clamp(a * 2.5, 0.0, 1.0);
    float add = clamp(v_misc.y, 0.0, 1.0);
    out_color = vec4(rgb * a, a * (1.0 - add));
}}
"#
    )
}
