//! GLSL 4.60 shaders for GPU particle spawning, simulation, depth collision, sorting, and rendering.

/// Shared scalar-layout struct definitions matching `gpu_types.rs` and `gpu.rs`.
const FX_COMMON: &str = r#"
struct GpuParticle {
    vec4 pos_age;
    vec4 vel_life;
    vec4 misc;
};

struct FxAttractor {
    vec4 pos_radius;
    vec4 strength;
};

struct FxSubRule {
    uint trigger;
    uint emitter_index;
    uint count;
    uint pad;
};

struct FxSubEvent {
    vec4 pos_count;
    uvec4 meta;
};

struct FxLight {
    vec4 pos_radius;
    vec4 color_intensity;
};

struct FxCounters {
    uint dead_top;
    uint sub_events;
    uint lights;
    uint sort_count;
    uint spawn_cursor;
    uint pad0;
    uint pad1;
    uint pad2;
};

struct FxConfig {
    vec4 gravity_drag;
    vec4 wind_dt;
    vec4 origin_time;
    vec4 direction_turb;
    vec4 life_speed;
    vec4 size_rot;
    vec4 spin_bounce;
    vec4 shape_a;
    vec4 shape_b;
    vec4 light_cfg;
    vec4 render_cfg;
    uvec4 flip_cfg;
    uvec4 counts;
};

struct FxCamera {
    mat4 view_proj;
    mat4 inv_view_proj;
    vec4 cam_pos_thick;
    vec4 cam_right_soft;
    vec4 cam_up_tex;
    vec4 light_dir_w;
    vec4 light_col_h;
    vec4 ambient_pad;
    vec4 extra;
};

struct FxRibbonVert {
    vec4 pos_width;
    vec4 color;
    vec4 uv_misc;
};

layout(buffer_reference, scalar) readonly buffer CfgBuf { FxConfig v; };
layout(buffer_reference, scalar) readonly buffer CamBuf { FxCamera v; };
layout(buffer_reference, scalar) buffer ParticleBuf { GpuParticle v[]; };
layout(buffer_reference, scalar) buffer U32Buf { uint v[]; };
layout(buffer_reference, scalar) buffer CountersBuf { FxCounters v; };
layout(buffer_reference, scalar) readonly buffer Vec3Buf { vec3 v[]; };
layout(buffer_reference, scalar) readonly buffer AttrBuf { FxAttractor v[]; };
layout(buffer_reference, scalar) readonly buffer RuleBuf { FxSubRule v[]; };
layout(buffer_reference, scalar) buffer SubEvBuf { FxSubEvent v[]; };
layout(buffer_reference, scalar) buffer LightBuf { FxLight v[]; };
layout(buffer_reference, scalar) buffer SortBuf { uvec2 v[]; };
layout(buffer_reference, scalar) readonly buffer FloatBuf { float v[]; };
layout(buffer_reference, scalar) readonly buffer Vec4Buf { vec4 v[]; };
layout(buffer_reference, scalar) readonly buffer RibbonBuf { FxRibbonVert v[]; };

uint fx_hash(uint x) {
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}

float fx_rand(inout uint state) {
    state = fx_hash(state + 0x9e3779b9u);
    return float(state & 0x00ffffffu) * (1.0 / 16777216.0);
}

vec3 fx_rand_dir(inout uint state) {
    float z = fx_rand(state) * 2.0 - 1.0;
    float a = fx_rand(state) * 6.2831853;
    float r = sqrt(max(1.0 - z * z, 0.0));
    return vec3(r * cos(a), z, r * sin(a));
}

float fx_vnoise(vec3 p) {
    vec3 i = floor(p);
    vec3 f = p - i;
    f = f * f * (3.0 - 2.0 * f);
    uint ix = uint(int(i.x));
    uint iy = uint(int(i.y));
    uint iz = uint(int(i.z));
    uint n000 = fx_hash(ix * 73856093u ^ iy * 19349663u ^ iz * 83492791u);
    uint n100 = fx_hash((ix + 1u) * 73856093u ^ iy * 19349663u ^ iz * 83492791u);
    uint n010 = fx_hash(ix * 73856093u ^ (iy + 1u) * 19349663u ^ iz * 83492791u);
    uint n110 = fx_hash((ix + 1u) * 73856093u ^ (iy + 1u) * 19349663u ^ iz * 83492791u);
    uint n001 = fx_hash(ix * 73856093u ^ iy * 19349663u ^ (iz + 1u) * 83492791u);
    uint n101 = fx_hash((ix + 1u) * 73856093u ^ iy * 19349663u ^ (iz + 1u) * 83492791u);
    uint n011 = fx_hash(ix * 73856093u ^ (iy + 1u) * 19349663u ^ (iz + 1u) * 83492791u);
    uint n111 = fx_hash((ix + 1u) * 73856093u ^ (iy + 1u) * 19349663u ^ (iz + 1u) * 83492791u);
    float s = 2.0 / 65535.0;
    float x00 = mix(float(n000 & 0xffffu) * s - 1.0, float(n100 & 0xffffu) * s - 1.0, f.x);
    float x10 = mix(float(n010 & 0xffffu) * s - 1.0, float(n110 & 0xffffu) * s - 1.0, f.x);
    float x01 = mix(float(n001 & 0xffffu) * s - 1.0, float(n101 & 0xffffu) * s - 1.0, f.x);
    float x11 = mix(float(n011 & 0xffffu) * s - 1.0, float(n111 & 0xffffu) * s - 1.0, f.x);
    float y0 = mix(x00, x10, f.y);
    float y1 = mix(x01, x11, f.y);
    return mix(y0, y1, f.z);
}
"#;

pub fn fx_spawn_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
layout(local_size_x = 64) in;
{FX_COMMON}
layout(push_constant, scalar) uniform Push {{
    CfgBuf cfg;
    ParticleBuf particles;
    U32Buf dead;
    CountersBuf counters;
    Vec3Buf mesh_verts;
    U32Buf mesh_indices;
    RuleBuf sub_rules;
    SubEvBuf sub_events;
    uint spawn_count;
    uint seed;
    uint origin_override;
    uint pad;
}} pc;

void main() {{
    uint tid = gl_GlobalInvocationID.x;
    if (tid >= pc.spawn_count) return;
    FxConfig cfg = pc.cfg.v;

    uint cur = pc.counters.v.dead_top;
    while (cur > 0u) {{
        uint prev = atomicCompSwap(pc.counters.v.dead_top, cur, cur - 1u);
        if (prev == cur) break;
        cur = prev;
    }}
    if (cur == 0u) return;
    uint slot = pc.dead.v[cur - 1u];
    if (slot >= cfg.counts.x) return;

    uint rng = fx_hash(pc.seed ^ (tid * 747796405u) ^ (slot * 2891336453u));
    uint shape = cfg.flip_cfg.z;
    vec3 base_dir = cfg.direction_turb.xyz;
    vec3 p_off = vec3(0.0);
    vec3 dir = base_dir;

    if (shape == 1u) {{
        // Cone
        float theta = fx_rand(rng) * 6.2831853;
        float r = sqrt(fx_rand(rng)) * cfg.shape_a.y;
        float spread = fx_rand(rng) * cfg.shape_a.x;
        vec3 up = (abs(base_dir.y) < 0.9) ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
        vec3 t = normalize(cross(base_dir, up));
        vec3 b = cross(base_dir, t);
        vec3 radial = t * cos(theta) + b * sin(theta);
        p_off = radial * r;
        dir = normalize(base_dir * cos(spread) + radial * sin(spread));
    }} else if (shape == 2u) {{
        // Box
        vec3 h = cfg.shape_a.xyz;
        p_off = vec3(
            (fx_rand(rng) * 2.0 - 1.0) * h.x,
            (fx_rand(rng) * 2.0 - 1.0) * h.y,
            (fx_rand(rng) * 2.0 - 1.0) * h.z
        );
    }} else if (shape == 3u) {{
        // Sphere (volume or shell)
        vec3 d = fx_rand_dir(rng);
        float rr = (cfg.shape_a.y > 0.5) ? cfg.shape_a.x : (cfg.shape_a.x * pow(fx_rand(rng), 0.3333333));
        p_off = d * rr;
        dir = d;
    }} else if (shape == 4u) {{
        // Line
        p_off = mix(cfg.shape_a.xyz, cfg.shape_b.xyz, fx_rand(rng));
    }} else if (shape == 5u && cfg.counts.w > 0u) {{
        // Mesh surface triangles
        uint ti = (fx_hash(rng) % cfg.counts.w) * 3u;
        vec3 a = pc.mesh_verts.v[pc.mesh_indices.v[ti]];
        vec3 b = pc.mesh_verts.v[pc.mesh_indices.v[ti + 1u]];
        vec3 c = pc.mesh_verts.v[pc.mesh_indices.v[ti + 2u]];
        float u = fx_rand(rng);
        float v = fx_rand(rng);
        if (u + v > 1.0) {{ u = 1.0 - u; v = 1.0 - v; }}
        p_off = a + (b - a) * u + (c - a) * v;
        vec3 n = cross(b - a, c - a);
        dir = (dot(n, n) > 1e-6) ? normalize(n) : base_dir;
    }}

    vec3 pos = cfg.origin_time.xyz + p_off;
    float spd = mix(cfg.life_speed.z, cfg.life_speed.w, fx_rand(rng));
    float lf = max(mix(cfg.life_speed.x, cfg.life_speed.y, fx_rand(rng)), 0.01);
    float sz = mix(cfg.size_rot.x, cfg.size_rot.y, fx_rand(rng));
    float rot = mix(cfg.size_rot.z, cfg.size_rot.w, fx_rand(rng));
    float spin = mix(cfg.spin_bounce.x, cfg.spin_bounce.y, fx_rand(rng));
    uint p_seed = fx_hash(rng);

    GpuParticle gp;
    gp.pos_age = vec4(pos, 0.0);
    gp.vel_life = vec4(dir * spd, lf);
    gp.misc = vec4(sz, rot, spin, uintBitsToFloat(p_seed));
    pc.particles.v[slot] = gp;

    uint rc = cfg.counts.z;
    for (uint ri = 0u; ri < rc; ri++) {{
        FxSubRule rule = pc.sub_rules.v[ri];
        if (rule.trigger == 0u) {{
            uint ev_i = atomicAdd(pc.counters.v.sub_events, 1u);
            if (ev_i < 4096u) {{
                FxSubEvent ev;
                ev.pos_count = vec4(pos, uintBitsToFloat(rule.count));
                ev.meta = uvec4(rule.emitter_index, 0u, rule.count, 0u);
                pc.sub_events.v[ev_i] = ev;
            }}
        }}
    }}
}}
"#
    )
}

pub fn fx_sim_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
layout(local_size_x = 128) in;
{FX_COMMON}
layout(push_constant, scalar) uniform Push {{
    CfgBuf cfg;
    CamBuf cam;
    ParticleBuf particles;
    U32Buf dead;
    CountersBuf counters;
    AttrBuf attractors;
    RuleBuf sub_rules;
    SubEvBuf sub_events;
    LightBuf lights;
    SortBuf sort_pairs;
}} pc;

vec3 unproject(mat4 inv_vp, vec2 uv, float z) {{
    vec4 ndc = vec4(uv * 2.0 - 1.0, z, 1.0);
    vec4 w = inv_vp * ndc;
    return w.xyz / max(abs(w.w), 1e-6);
}}

void emit_sub(uint trig, vec3 pos, FxConfig cfg) {{
    uint rc = cfg.counts.z;
    for (uint ri = 0u; ri < rc; ri++) {{
        FxSubRule rule = pc.sub_rules.v[ri];
        if (rule.trigger == trig) {{
            uint ev_i = atomicAdd(pc.counters.v.sub_events, 1u);
            if (ev_i < 4096u) {{
                FxSubEvent ev;
                ev.pos_count = vec4(pos, uintBitsToFloat(rule.count));
                ev.meta = uvec4(rule.emitter_index, trig, rule.count, 0u);
                pc.sub_events.v[ev_i] = ev;
            }}
        }}
    }}
}}

void main() {{
    uint i = gl_GlobalInvocationID.x;
    FxConfig cfg = pc.cfg.v;
    uint cap = cfg.counts.x;
    if (i >= cap) return;

    uint flags = cfg.flip_cfg.w;
    bool do_sort = (flags & 1u) != 0u;

    GpuParticle p = pc.particles.v[i];
    float age = p.pos_age.w;
    float life = p.vel_life.w;
    if (age >= life) {{
        if (do_sort) pc.sort_pairs.v[i] = uvec2(0u, 0xffffffffu);
        return;
    }}

    float dt = cfg.wind_dt.w;
    age += dt;
    if (age >= life) {{
        p.pos_age.w = life;
        pc.particles.v[i] = p;
        uint dt_i = atomicAdd(pc.counters.v.dead_top, 1u);
        if (dt_i < cap) pc.dead.v[dt_i] = i;
        if (cfg.counts.z > 0u) emit_sub(2u, p.pos_age.xyz, cfg);
        if (do_sort) pc.sort_pairs.v[i] = uvec2(0u, 0xffffffffu);
        return;
    }}

    vec3 pos = p.pos_age.xyz;
    vec3 vel = p.vel_life.xyz;
    vec3 acc = cfg.gravity_drag.xyz + cfg.wind_dt.xyz;

    uint ac = cfg.counts.y;
    for (uint ai = 0u; ai < ac; ai++) {{
        FxAttractor a = pc.attractors.v[ai];
        vec3 delta = a.pos_radius.xyz - pos;
        float d2 = dot(delta, delta) + 0.01;
        if (a.pos_radius.w <= 0.0 || d2 <= a.pos_radius.w * a.pos_radius.w) {{
            float inv_d = inversesqrt(d2);
            acc += delta * (inv_d * a.strength.x / d2);
        }}
    }}

    float turb = cfg.direction_turb.w;
    if (turb > 0.0) {{
        float t = cfg.origin_time.w;
        vec3 sp = pos * cfg.light_cfg.w;
        float nx = fx_vnoise(sp + vec3(0.0, t, 0.0));
        float ny = fx_vnoise(sp + vec3(7.1, 0.0, t));
        float nz = fx_vnoise(sp + vec3(0.0, 13.3, t));
        acc += vec3(nx, ny, nz) * turb;
    }}

    float damp = max(0.0, 1.0 - cfg.gravity_drag.w * dt);
    vel = vel * damp + acc * dt;
    vec3 next_pos = pos + vel * dt;

    FxCamera cam = pc.cam.v;
    uint depth_tex = floatBitsToUint(cam.cam_up_tex.w);
    if ((flags & 64u) != 0u && depth_tex != 0u) {{
        vec4 clip = cam.view_proj * vec4(next_pos, 1.0);
        if (clip.w > 1e-4) {{
            vec3 ndc = clip.xyz / clip.w;
            vec2 uv = ndc.xy * 0.5 + 0.5;
            if (uv.x >= 0.0 && uv.x < 1.0 && uv.y >= 0.0 && uv.y < 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0) {{
                ivec2 depth_size = textureSize(textures[nonuniformEXT(depth_tex)], 0);
                int w = depth_size.x;
                int h = depth_size.y;
                ivec2 px = clamp(ivec2(uv * vec2(float(w), float(h))), ivec2(0), ivec2(w - 1, h - 1));
                float sz = texelFetch(textures[nonuniformEXT(depth_tex)], px, 0).r;
                if (sz > 0.0 && ndc.z < sz) {{
                    vec3 hit_w = unproject(cam.inv_view_proj, uv, sz);
                    float gap = length(hit_w - next_pos);
                    if (gap <= max(cam.cam_pos_thick.w, 0.05)) {{
                        if ((flags & 128u) != 0u) {{
                            p.pos_age.w = life;
                            pc.particles.v[i] = p;
                            uint dt_i = atomicAdd(pc.counters.v.dead_top, 1u);
                            if (dt_i < cap) pc.dead.v[dt_i] = i;
                            if (cfg.counts.z > 0u) emit_sub(1u, hit_w, cfg);
                            if (do_sort) pc.sort_pairs.v[i] = uvec2(0u, 0xffffffffu);
                            return;
                        }}
                        ivec2 px_x = clamp(px + ivec2(1, 0), ivec2(0), ivec2(w - 1, h - 1));
                        ivec2 px_y = clamp(px + ivec2(0, 1), ivec2(0), ivec2(w - 1, h - 1));
                        float sz_x = texelFetch(textures[nonuniformEXT(depth_tex)], px_x, 0).r;
                        float sz_y = texelFetch(textures[nonuniformEXT(depth_tex)], px_y, 0).r;
                        vec3 wx = unproject(cam.inv_view_proj, (vec2(px_x) + 0.5) / vec2(float(w), float(h)), max(sz_x, sz));
                        vec3 wy = unproject(cam.inv_view_proj, (vec2(px_y) + 0.5) / vec2(float(w), float(h)), max(sz_y, sz));
                        vec3 n = cross(wy - hit_w, wx - hit_w);
                        if (dot(n, n) < 1e-8) {{ n = vec3(0.0, 1.0, 0.0); }} else {{ n = normalize(n); }}
                        if (dot(n, cam.cam_pos_thick.xyz - hit_w) < 0.0) n = -n;
                        next_pos = hit_w + n * 0.015;
                        vec3 vn = n * dot(vel, n);
                        vec3 vt = vel - vn;
                        vel = vt * clamp(1.0 - cfg.spin_bounce.w, 0.0, 1.0) - vn * cfg.spin_bounce.z;
                        if (cfg.counts.z > 0u) emit_sub(1u, hit_w, cfg);
                    }}
                }}
            }}
        }}
    }}

    p.pos_age = vec4(next_pos, age);
    p.vel_life = vec4(vel, life);
    p.misc.y = p.misc.y + p.misc.z * dt;
    pc.particles.v[i] = p;

    if (cfg.light_cfg.x > 0.0) {{
        uint sd = floatBitsToUint(p.misc.w);
        float roll = float(sd & 0xffffffu) * (1.0 / 16777216.0);
        if (roll < cfg.light_cfg.x) {{
            uint li = atomicAdd(pc.counters.v.lights, 1u);
            if (li < 64u) {{
                FxLight fl;
                fl.pos_radius = vec4(next_pos, cfg.light_cfg.y);
                fl.color_intensity = vec4(1.0, 0.72, 0.35, cfg.light_cfg.z * (1.0 - age / life));
                pc.lights.v[li] = fl;
            }}
        }}
    }}

    if (do_sort) {{
        vec3 dcam = next_pos - cam.cam_pos_thick.xyz;
        float dist2 = max(dot(dcam, dcam), 1e-6);
        pc.sort_pairs.v[i] = uvec2(floatBitsToUint(dist2), i);
    }}
}}
"#
    )
}

pub fn fx_sort_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
layout(local_size_x = 128) in;
{FX_COMMON}
layout(push_constant, scalar) uniform Push {{
    SortBuf pairs;
    uint count;
    uint k;
    uint j;
    uint pad;
}} pc;

void main() {{
    uint i = gl_GlobalInvocationID.x;
    if (i >= pc.count) return;
    uint ixj = i ^ pc.j;
    if (ixj <= i || ixj >= pc.count) return;
    uvec2 a = pc.pairs.v[i];
    uvec2 b = pc.pairs.v[ixj];
    // Sort descending by distance^2 so far particles draw first (back-to-front).
    bool want_desc = (i & pc.k) == 0u;
    if ((want_desc && a.x < b.x) || (!want_desc && a.x > b.x)) {{
        pc.pairs.v[i] = b;
        pc.pairs.v[ixj] = a;
    }}
}}
"#
    )
}

pub fn fx_render_vert_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
{FX_COMMON}
layout(push_constant, scalar) uniform Push {{
    CfgBuf cfg;
    CamBuf cam;
    ParticleBuf particles;
    SortBuf sort_pairs;
    FloatBuf size_lut;
    Vec4Buf color_lut;
    LightBuf lights;
    CountersBuf counters;
    uint flip_tex;
    uint use_sort;
}} pc;

layout(location = 0) out vec2 out_uv;
layout(location = 1) out vec4 out_color;
layout(location = 2) out vec3 out_world;
layout(location = 3) flat out float out_age;
layout(location = 4) flat out float out_life_t;
layout(location = 5) flat out float out_add_mix;

void main() {{
    uint inst = uint(gl_InstanceIndex);
    uint idx = (pc.use_sort != 0u) ? pc.sort_pairs.v[inst].y : inst;
    FxConfig cfg = pc.cfg.v;
    if (idx >= cfg.counts.x) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}
    GpuParticle p = pc.particles.v[idx];
    float age = p.pos_age.w;
    float life = max(p.vel_life.w, 1e-4);
    if (age >= life) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}

    uint vid = uint(gl_VertexIndex);
    vec2 corners[6] = vec2[6](
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(-1.0, -1.0), vec2(1.0, 1.0), vec2(-1.0, 1.0)
    );
    vec2 c = corners[vid];
    float t = clamp(age / life, 0.0, 1.0);
    uint lut_i = min(uint(t * 63.0), 62u);
    float lut_f = fract(t * 63.0);
    float sz_curve = mix(pc.size_lut.v[lut_i], pc.size_lut.v[lut_i + 1u], lut_f);
    vec4 col = mix(pc.color_lut.v[lut_i], pc.color_lut.v[lut_i + 1u], lut_f);
    float sz = max(p.misc.x * sz_curve, 0.001);

    FxCamera cam = pc.cam.v;
    vec3 right = cam.cam_right_soft.xyz;
    vec3 up = cam.cam_up_tex.xyz;
    vec3 wpos = p.pos_age.xyz;

    float stretch = cfg.render_cfg.y;
    vec3 offset;
    if ((cfg.flip_cfg.w & 8u) != 0u && stretch > 0.0) {{
        vec3 vel = p.vel_life.xyz;
        vec2 sv = vec2(dot(vel, right), dot(vel, up));
        float sl = length(sv);
        vec2 ax = (sl > 1e-3) ? (sv / sl) : vec2(0.0, 1.0);
        vec2 perp = vec2(-ax.y, ax.x);
        float len = max(sz, sz * (1.0 + sl * stretch * 0.14));
        vec2 local = ax * (c.x * len) + perp * (c.y * sz * 0.45);
        offset = right * local.x + up * local.y;
    }} else {{
        float cs = cos(p.misc.y);
        float sn = sin(p.misc.y);
        vec2 rc = vec2(c.x * cs - c.y * sn, c.x * sn + c.y * cs) * sz;
        offset = right * rc.x + up * rc.y;
    }}

    vec3 vp = wpos + offset;
    gl_Position = cam.view_proj * vec4(vp, 1.0);
    out_uv = c * 0.5 + 0.5;
    out_uv.y = 1.0 - out_uv.y;
    out_color = col;
    out_world = vp;
    out_age = age;
    out_life_t = t;
    out_add_mix = cfg.render_cfg.w;
}}
"#
    )
}

pub fn fx_render_frag_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
{FX_COMMON}
layout(push_constant, scalar) uniform Push {{
    CfgBuf cfg;
    CamBuf cam;
    ParticleBuf particles;
    SortBuf sort_pairs;
    FloatBuf size_lut;
    Vec4Buf color_lut;
    LightBuf lights;
    CountersBuf counters;
    uint flip_tex;
    uint use_sort;
}} pc;

layout(location = 0) in vec2 in_uv;
layout(location = 1) in vec4 in_color;
layout(location = 2) in vec3 in_world;
layout(location = 3) flat in float in_age;
layout(location = 4) flat in float in_life_t;
layout(location = 5) flat in float in_add_mix;
layout(location = 0) out vec4 out_color;

float lin_depth_from_ndc(mat4 inv_vp, vec2 uv, float z) {{
    vec4 w = inv_vp * vec4(uv * 2.0 - 1.0, z, 1.0);
    return length(w.xyz / max(abs(w.w), 1e-6) - pc.cam.v.cam_pos_thick.xyz);
}}

void main() {{
    FxConfig cfg = pc.cfg.v;
    uint flags = cfg.flip_cfg.w;
    uint cols = max(cfg.flip_cfg.x, 1u);
    uint rows = max(cfg.flip_cfg.y, 1u);
    uint total_frames = cols * rows;
    float fps = max(cfg.render_cfg.z, 0.01);
    float f_raw = ((flags & 16u) != 0u)
        ? mod(in_age * fps, float(total_frames))
        : clamp(in_life_t * float(total_frames - 1u), 0.0, float(total_frames - 1u));
    uint f0 = min(uint(floor(f_raw)), total_frames - 1u);
    uint f1 = ((flags & 16u) != 0u) ? ((f0 + 1u) % total_frames) : min(f0 + 1u, total_frames - 1u);
    float frac = fract(f_raw);

    vec2 cell = vec2(1.0 / float(cols), 1.0 / float(rows));
    vec2 pad_uv = clamp(in_uv, vec2(0.008), vec2(0.992));
    vec2 uv0 = (vec2(float(f0 % cols), float(f0 / cols)) + pad_uv) * cell;
    vec2 uv1 = (vec2(float(f1 % cols), float(f1 / cols)) + pad_uv) * cell;
    vec4 tex0 = look_level(pc.flip_tex, SMOOTH_CLAMP, uv0, 0.0);
    vec4 tex1 = look_level(pc.flip_tex, SMOOTH_CLAMP, uv1, 0.0);
    vec4 tex = mix(tex0, tex1, frac);

    float a = tex.a * in_color.a;
    if (a <= 0.002) discard;

    FxCamera cam = pc.cam.v;
    // Soft particle fade against optional reversed-Z scene depth image.
    uint depth_tex = floatBitsToUint(cam.cam_up_tex.w);
    if (depth_tex != 0u && cam.cam_right_soft.w > 0.0) {{
        vec2 whole = max(vec2(cam.light_dir_w.w, cam.light_col_h.w), vec2(1.0));
        ivec2 px = ivec2(gl_FragCoord.xy / whole * vec2(textureSize(textures[nonuniformEXT(depth_tex)], 0)));
        float sz = texelFetch(textures[nonuniformEXT(depth_tex)], px, 0).r;
        if (sz > 0.0) {{
            vec2 suv = gl_FragCoord.xy / max(vec2(cam.light_dir_w.w, cam.light_col_h.w), vec2(1.0));
            float d_scene = lin_depth_from_ndc(cam.inv_view_proj, suv, sz);
            float d_frag = length(in_world - cam.cam_pos_thick.xyz);
            float fade = clamp((d_scene - d_frag) / max(cam.cam_right_soft.w, 0.05), 0.0, 1.0);
            if (d_frag > d_scene) discard;
            a *= fade * fade * (3.0 - 2.0 * fade);
        }}
    }}
    if (a <= 0.002) discard;

    vec3 rgb = tex.rgb * in_color.rgb;
    if ((flags & 4u) != 0u) {{
        // Hemisphere billboard normal lighting + wrap diffuse + rim + active particle lights.
        vec2 q = in_uv * 2.0 - 1.0;
        float nz = sqrt(max(1.0 - clamp(dot(q, q), 0.0, 1.0), 0.0));
        vec3 to_cam = normalize(cam.cam_pos_thick.xyz - in_world);
        vec3 n = normalize(cam.cam_right_soft.xyz * q.x - cam.cam_up_tex.xyz * q.y + to_cam * nz);
        vec3 ldir = normalize(cam.light_dir_w.xyz);
        float wrap = clamp((dot(n, ldir) + 0.45) / 1.45, 0.0, 1.0);
        float rim = pow(max(1.0 - nz, 0.0), 2.5) * 0.35;
        uint sky = floatBitsToUint(cam.extra.y);
        vec3 around = sky != 0u ? look_level(sky, SMOOTH_CLAMP, vec2(0.5, 0.2), 5.0).rgb * cam.extra.z : cam.ambient_pad.xyz;
        vec3 lit = around + cam.light_col_h.xyz * (wrap * 0.85 + rim);
        uint lc = min(pc.counters.v.lights, 16u);
        for (uint li = 0u; li < lc; li++) {{
            FxLight fl = pc.lights.v[li];
            vec3 d = fl.pos_radius.xyz - in_world;
            float dist2 = dot(d, d) + 0.25;
            float rad = max(fl.pos_radius.w, 0.5);
            float att = clamp(1.0 - dist2 / (rad * rad), 0.0, 1.0);
            lit += fl.color_intensity.xyz * (fl.color_intensity.w * att * att / dist2) * 0.35;
        }}
        rgb *= lit;
    }} else {{
        rgb *= cam.extra.x;
    }}

    // Smoothly blend between alpha-over (smoke/soot) and additive glow (fire/sparks/magic).
    out_color = vec4(rgb * a, a * (1.0 - clamp(in_add_mix, 0.0, 1.0)));
}}
"#
    )
}

pub fn fx_ribbon_vert_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
{FX_COMMON}
layout(push_constant, scalar) uniform Push {{
    CamBuf cam;
    RibbonBuf verts;
    uint count;
    float time;
    uint beam_mode;
    uint pad;
}} pc;

layout(location = 0) out vec2 out_uv;
layout(location = 1) out vec4 out_color;
layout(location = 2) flat out vec2 out_style;

void main() {{
    uint seg = uint(gl_InstanceIndex);
    if (seg + 1u >= pc.count) {{
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }}
    uint vid = uint(gl_VertexIndex);
    FxRibbonVert a = pc.verts.v[seg];
    FxRibbonVert b = pc.verts.v[seg + 1u];
    uint i_prev = (seg > 0u) ? (seg - 1u) : seg;
    uint i_next = (seg + 2u < pc.count) ? (seg + 2u) : (seg + 1u);
    vec3 p_prev = pc.verts.v[i_prev].pos_width.xyz;
    vec3 p_next = pc.verts.v[i_next].pos_width.xyz;

    FxCamera cam = pc.cam.v;
    // Average adjacent segment tangents at each shared vertex to avoid miter notches.
    vec3 t_a = (seg > 0u) ? (b.pos_width.xyz - p_prev) : (b.pos_width.xyz - a.pos_width.xyz);
    vec3 t_b = (seg + 2u < pc.count) ? (p_next - a.pos_width.xyz) : (b.pos_width.xyz - a.pos_width.xyz);
    t_a = (dot(t_a, t_a) > 1e-8) ? normalize(t_a) : vec3(1.0, 0.0, 0.0);
    t_b = (dot(t_b, t_b) > 1e-8) ? normalize(t_b) : vec3(1.0, 0.0, 0.0);

    vec3 to_cam_a = normalize(cam.cam_pos_thick.xyz - a.pos_width.xyz);
    vec3 to_cam_b = normalize(cam.cam_pos_thick.xyz - b.pos_width.xyz);
    vec3 side_a = cross(t_a, to_cam_a);
    vec3 side_b = cross(t_b, to_cam_b);
    side_a = (dot(side_a, side_a) > 1e-6) ? normalize(side_a) : cam.cam_up_tex.xyz;
    side_b = (dot(side_b, side_b) > 1e-6) ? normalize(side_b) : cam.cam_up_tex.xyz;
    if (dot(side_a, side_b) < 0.0) side_b = -side_b;

    // 6 vertices -> quad (a-, b-, b+, a-, b+, a+).
    uint end_b = (vid == 1u || vid == 2u || vid == 4u) ? 1u : 0u;
    float sgn = (vid == 2u || vid == 4u || vid == 5u) ? 1.0 : -1.0;
    FxRibbonVert v = (end_b != 0u) ? b : a;
    vec3 side = (end_b != 0u) ? side_b : side_a;
    vec3 wpos = v.pos_width.xyz + side * (sgn * v.pos_width.w);
    gl_Position = cam.view_proj * vec4(wpos, 1.0);
    out_uv = vec2(v.uv_misc.x, sgn * 0.5 + 0.5);
    out_color = v.color;
    out_style = v.uv_misc.zw;
}}
"#
    )
}

pub fn fx_ribbon_frag_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
{FX_COMMON}
layout(push_constant, scalar) uniform Push {{
    CamBuf cam;
    RibbonBuf verts;
    uint count;
    float time;
    uint beam_mode;
    uint pad;
}} pc;

layout(location = 0) in vec2 in_uv;
layout(location = 1) in vec4 in_color;
layout(location = 2) flat in vec2 in_style;
layout(location = 0) out vec4 out_color;

void main() {{
    float d = abs(in_uv.y * 2.0 - 1.0);
    float sharp = max(in_style.x, 1.5);
    float boost = max(in_style.y, 1.0);
    float glow = pow(max(1.0 - d, 0.0), sharp * 0.65);
    float core = exp(-d * d * sharp * 5.0);
    float pulse = 1.0;
    float end_fade = 1.0;
    if (pc.beam_mode != 0u) {{
        pulse = 0.85 + 0.2 * sin(in_uv.x * 24.0 - pc.time * 18.0);
        end_fade = smoothstep(0.0, 0.04, in_uv.x) * smoothstep(1.0, 0.96, in_uv.x);
    }}
    vec3 rgb = mix(in_color.rgb, vec3(1.0, 0.98, 1.0), core * 0.72) * (glow * 0.75 + core * boost) * pulse * pc.cam.v.extra.x;
    float a = clamp((glow * 0.85 + core) * in_color.a * end_fade, 0.0, 1.0);
    if (a <= 0.002) discard;
    out_color = vec4(rgb * a, a * ((pc.beam_mode != 0u) ? 0.05 : 0.45));
}}
"#
    )
}
