//! GLSL 4.60 shaders for the single-pool multi-emitter GPU particle system (zero per-emitter dispatches).

/// Shared scalar-layout structs, RNG, noise, and slice helpers matching `gpu_pool.rs`.
pub(crate) const POOL_COMMON: &str = r#"
struct PoolParticle {
    vec4 pos_age;   // xyz = world pos, w = age
    vec4 vel_life;  // xyz = vel, w = life (<=0 means dead)
    vec4 misc;      // x = base_size, y = rot, z = spin, w = bitcast(emitter10 | gen6<<10 | seed16<<16)
};

struct PoolRow {
    vec4 gravity_drag;      // xyz = gravity, w = drag
    vec4 wind_turb;         // xyz = wind, w = turb_strength
    vec4 origin_tscale;     // xyz = origin, w = turb_scale
    vec4 dir_bounce;        // xyz = normalized dir, w = bounce
    vec4 life_speed;        // [life_min, life_max, speed_min, speed_max]
    vec4 size_rot;          // [size_min, size_max, rot_min, rot_max]
    vec4 spin_fric;         // [spin_min, spin_max, friction, soft_depth]
    vec4 shape_a;           // cone(ang,r), box(hx,hy,hz), sphere(r,shell), line(start)
    vec4 shape_b;           // line(end)
    vec4 light_cfg;         // [chance, radius, intensity, additive_mix]
    vec4 render_cfg;        // [stretch, flip_fps, kind_mode, lit_flag]
    vec4 tint;              // RGBA multiplier
    uvec4 flip_cfg;         // [tex_handle, cols, rows, flags]
    uvec4 state;            // [active, gen6, shape_kind, lut_slot]
};

struct SpawnJob {
    uint emitter;
    uint count;
    uint seed;
    uint offset;
};

struct PoolCounters {
    uint dead_top;
    uint live_count;
    uint light_count;
    uint evicted;
    uint total_sorted;
    uint pad0;
    uint pad1;
    uint pad2;
};

struct DrawCmd {
    uint vertex_count;
    uint instance_count;
    uint first_vertex;
    uint first_instance;
};

struct FxLight {
    vec4 pos_radius;
    vec4 color_intensity;
};

struct PoolCam {
    mat4 view_proj;
    mat4 inv_view_proj;
    vec4 cam_pos_thick;
    vec4 cam_right_soft;
    vec4 cam_up_tex;
    vec4 light_dir_w;
    vec4 light_col_h;
    vec4 ambient_pad;
    vec4 extra;             // [gain, sky_tex, sky_light, time]
};

layout(buffer_reference, scalar) buffer PPartBuf { PoolParticle v[]; };
layout(buffer_reference, scalar) readonly buffer PRowBuf { PoolRow v[]; };
layout(buffer_reference, scalar) readonly buffer PJobBuf { SpawnJob v[]; };
layout(buffer_reference, scalar) buffer PU32Buf { uint v[]; };
layout(buffer_reference, scalar) buffer PCntBuf { PoolCounters v; };
layout(buffer_reference, scalar) buffer PCmdBuf { DrawCmd v[]; };
layout(buffer_reference, scalar) buffer PLightBuf { FxLight v[]; };
layout(buffer_reference, scalar) readonly buffer PCamBuf { PoolCam v; };
layout(buffer_reference, scalar) readonly buffer PFltBuf { float v[]; };
layout(buffer_reference, scalar) readonly buffer PVec4Buf { vec4 v[]; };

uint p_hash(uint x) {
    x ^= x >> 16u; x *= 0x7feb352du;
    x ^= x >> 15u; x *= 0x846ca68bu;
    x ^= x >> 16u; return x;
}
float p_rand(inout uint s) {
    s = p_hash(s + 0x9e3779b9u);
    return float(s & 0x00ffffffu) * (1.0 / 16777216.0);
}
vec3 p_rand_dir(inout uint s) {
    float z = p_rand(s) * 2.0 - 1.0;
    float a = p_rand(s) * 6.2831853;
    float r = sqrt(max(1.0 - z * z, 0.0));
    return vec3(r * cos(a), z, r * sin(a));
}
float p_noise(vec3 p) {
    vec3 i = floor(p); vec3 f = p - i; f = f * f * (3.0 - 2.0 * f);
    uint ix = uint(int(i.x)); uint iy = uint(int(i.y)); uint iz = uint(int(i.z));
    uint n000 = p_hash(ix * 73856093u ^ iy * 19349663u ^ iz * 83492791u);
    uint n100 = p_hash((ix + 1u) * 73856093u ^ iy * 19349663u ^ iz * 83492791u);
    uint n010 = p_hash(ix * 73856093u ^ (iy + 1u) * 19349663u ^ iz * 83492791u);
    uint n110 = p_hash((ix + 1u) * 73856093u ^ (iy + 1u) * 19349663u ^ iz * 83492791u);
    uint n001 = p_hash(ix * 73856093u ^ iy * 19349663u ^ (iz + 1u) * 83492791u);
    uint n101 = p_hash((ix + 1u) * 73856093u ^ iy * 19349663u ^ (iz + 1u) * 83492791u);
    uint n011 = p_hash(ix * 73856093u ^ (iy + 1u) * 19349663u ^ (iz + 1u) * 83492791u);
    uint n111 = p_hash((ix + 1u) * 73856093u ^ (iy + 1u) * 19349663u ^ (iz + 1u) * 83492791u);
    float k = 2.0 / 65535.0;
    float x00 = mix(float(n000 & 0xffffu) * k - 1.0, float(n100 & 0xffffu) * k - 1.0, f.x);
    float x10 = mix(float(n010 & 0xffffu) * k - 1.0, float(n110 & 0xffffu) * k - 1.0, f.x);
    float x01 = mix(float(n001 & 0xffffu) * k - 1.0, float(n101 & 0xffffu) * k - 1.0, f.x);
    float x11 = mix(float(n011 & 0xffffu) * k - 1.0, float(n111 & 0xffffu) * k - 1.0, f.x);
    return mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
}
// 32 log-depth slices: 0 = farthest (120 m+), 31 = nearest (0.05 m) for back-to-front draw order.
uint p_depth_slice(float dist_m) {
    float d = max(dist_m, 0.05);
    float norm = clamp(log(d / 0.05) / log(120.0 / 0.05), 0.0, 0.9999);
    return 31u - min(uint(norm * 32.0), 31u);
}
float p_lin_depth(mat4 inv_vp, vec2 uv, float d) {
    vec4 wp = inv_vp * vec4(uv * 2.0 - 1.0, d, 1.0);
    return abs(wp.w) > 1e-6 ? 1.0 / wp.w : 1e6;
}
"#;

pub fn pool_spawn_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
layout(local_size_x = 64) in;
{POOL_COMMON}
layout(push_constant, scalar) uniform Push {{
    PRowBuf rows;
    PPartBuf parts;
    PU32Buf dead;
    PCntBuf cnt;
    PJobBuf jobs;
    PCamBuf cam;
    uint job_count;
    uint total_spawns;
    uint cap;
    uint pad;
}} pc;

void main() {{
    uint tid = gl_GlobalInvocationID.x;
    if (tid >= pc.total_spawns || pc.job_count == 0u) return;
    uint lo = 0u; uint hi = pc.job_count - 1u;
    while (lo < hi) {{
        uint mid = (lo + hi + 1u) >> 1u;
        if (pc.jobs.v[mid].offset <= tid) lo = mid; else hi = mid - 1u;
    }}
    SpawnJob job = pc.jobs.v[lo];
    if (tid >= job.offset + job.count) return;
    PoolRow row = pc.rows.v[job.emitter];
    if (row.state.x == 0u) return;

    uint cur = pc.cnt.v.dead_top;
    while (cur > 0u) {{
        uint prev = atomicCompSwap(pc.cnt.v.dead_top, cur, cur - 1u);
        if (prev == cur) break;
        cur = prev;
    }}
    uint slot = 0u;
    uint rng = p_hash(job.seed ^ (tid * 747796405u) ^ (job.emitter * 2891336453u));
    if (cur > 0u) {{
        slot = pc.dead.v[cur - 1u];
        if (slot >= pc.cap) return;
    }} else {{
        // Pool full: probe 4 strided slots and evict least visible particle.
        vec3 cp = pc.cam.v.cam_pos_thick.xyz;
        uint stride = max(pc.cap / 4u, 1u) | 1u;
        uint start = p_hash(rng) % pc.cap;
        float best_score = 1e30;
        slot = start;
        for (uint k = 0u; k < 4u; k++) {{
            uint cand = (start + k * stride) % pc.cap;
            PoolParticle gp = pc.parts.v[cand];
            float score = -1.0;
            if (gp.vel_life.w > 0.0) {{
                vec3 dd = gp.pos_age.xyz - cp;
                float rem = max(1.0 - gp.pos_age.w / gp.vel_life.w, 0.0);
                score = gp.misc.x * rem / (dot(dd, dd) + 0.5);
            }}
            if (score < best_score) {{ best_score = score; slot = cand; }}
        }}
        atomicAdd(pc.cnt.v.evicted, 1u);
    }}

    uint shape = row.state.z;
    vec3 bd = row.dir_bounce.xyz;
    vec3 off = vec3(0.0);
    vec3 dir = bd;
    if (shape == 1u) {{
        float th = p_rand(rng) * 6.2831853;
        float r = sqrt(p_rand(rng)) * row.shape_a.y;
        float sp = p_rand(rng) * row.shape_a.x;
        vec3 up = abs(bd.y) < 0.9 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
        vec3 t = normalize(cross(bd, up)); vec3 b = cross(bd, t);
        vec3 rad = t * cos(th) + b * sin(th);
        off = rad * r; dir = normalize(bd * cos(sp) + rad * sin(sp));
    }} else if (shape == 2u) {{
        vec3 h = row.shape_a.xyz;
        off = vec3(p_rand(rng)*2.0-1.0, p_rand(rng)*2.0-1.0, p_rand(rng)*2.0-1.0) * h;
    }} else if (shape == 3u) {{
        vec3 d = p_rand_dir(rng);
        float rr = row.shape_a.y > 0.5 ? row.shape_a.x : row.shape_a.x * pow(p_rand(rng), 0.3333);
        off = d * rr; dir = d;
    }} else if (shape == 4u) {{
        off = mix(row.shape_a.xyz, row.shape_b.xyz, p_rand(rng));
    }}
    vec3 pos = row.origin_tscale.xyz + off;
    float spd = mix(row.life_speed.z, row.life_speed.w, p_rand(rng));
    float lf = max(mix(row.life_speed.x, row.life_speed.y, p_rand(rng)), 0.02);
    float sz = mix(row.size_rot.x, row.size_rot.y, p_rand(rng));
    float rot = mix(row.size_rot.z, row.size_rot.w, p_rand(rng));
    float spin = mix(row.spin_fric.x, row.spin_fric.y, p_rand(rng));
    uint meta = (job.emitter & 0x3ffu) | ((row.state.y & 0x3fu) << 10u) | ((p_hash(rng) & 0xffffu) << 16u);
    PoolParticle out_p;
    out_p.pos_age = vec4(pos, 0.0);
    out_p.vel_life = vec4(dir * spd, lf);
    out_p.misc = vec4(sz, rot, spin, uintBitsToFloat(meta));
    pc.parts.v[slot] = out_p;
}}
"#
    )
}

pub fn pool_sim_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
layout(local_size_x = 256) in;
{POOL_COMMON}
layout(push_constant, scalar) uniform Push {{
    PRowBuf rows;
    PPartBuf parts;
    PU32Buf dead;
    PCntBuf cnt;
    PU32Buf slice_of;
    PU32Buf hist;
    PLightBuf lights;
    PCamBuf cam;
    float dt;
    uint cap;
    float time;
    uint pad;
}} pc;

shared uint wg_hist[32];

void main() {{
    uint lid = gl_LocalInvocationID.x;
    if (lid < 32u) wg_hist[lid] = 0u;
    barrier();

    uint i = gl_GlobalInvocationID.x;
    if (i < pc.cap) {{
        PoolParticle gp = pc.parts.v[i];
        uint slice = 0xffu;
        float life = gp.vel_life.w;
        if (life > 0.0) {{
            uint meta = floatBitsToUint(gp.misc.w);
            uint ei = meta & 0x3ffu;
            uint eg = (meta >> 10u) & 0x3fu;
            uint ps = meta >> 16u;
            PoolRow row = pc.rows.v[ei];
            if (row.state.y != eg || row.state.x == 0u) {{
                gp.vel_life.w = 0.0;
                pc.parts.v[i] = gp;
                uint di = atomicAdd(pc.cnt.v.dead_top, 1u);
                if (di < pc.cap) pc.dead.v[di] = i;
            }} else {{
                float age = gp.pos_age.w + pc.dt;
                if (age >= life) {{
                    gp.vel_life.w = 0.0;
                    pc.parts.v[i] = gp;
                    uint di = atomicAdd(pc.cnt.v.dead_top, 1u);
                    if (di < pc.cap) pc.dead.v[di] = i;
                }} else {{
                    vec3 pos = gp.pos_age.xyz;
                    vec3 vel = gp.vel_life.xyz;
                    vel += (row.gravity_drag.xyz + row.wind_turb.xyz * 0.65) * pc.dt;
                    if (row.wind_turb.w > 0.001) {{
                        vec3 np = pos * max(row.origin_tscale.w, 0.05) + vec3(0.0, pc.time * 0.6, 0.0);
                        vec3 turb = vec3(
                            p_noise(np + vec3(13.1, 0.0, 0.0)),
                            p_noise(np + vec3(0.0, 29.7, 0.0)),
                            p_noise(np + vec3(0.0, 0.0, 47.3))
                        );
                        vel += turb * (row.wind_turb.w * pc.dt);
                    }}
                    float drag = max(1.0 - row.gravity_drag.w * pc.dt, 0.0);
                    vel *= drag;
                    vec3 next_pos = pos + vel * pc.dt;
                    uint depth_tex = floatBitsToUint(pc.cam.v.cam_up_tex.w);
                    if ((row.flip_cfg.w & 2u) != 0u && depth_tex != 0u) {{
                        vec4 clip = pc.cam.v.view_proj * vec4(next_pos, 1.0);
                        if (clip.w > 0.05) {{
                            vec2 uv = clip.xy / clip.w * 0.5 + 0.5;
                            if (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) {{
                                float sd = look_level(depth_tex, SHARP_CLAMP, uv, 0.0).r;
                                float pd = clip.z / clip.w;
                                if (sd > 0.0 && pd < sd) {{
                                    float sw = p_lin_depth(pc.cam.v.inv_view_proj, uv, sd);
                                    if (clip.w - sw < pc.cam.v.cam_pos_thick.w) {{
                                        float sl = look_level(depth_tex, SHARP_CLAMP, uv - vec2(1.0 / pc.cam.v.light_dir_w.w, 0.0), 0.0).r;
                                        float sr = look_level(depth_tex, SHARP_CLAMP, uv + vec2(1.0 / pc.cam.v.light_dir_w.w, 0.0), 0.0).r;
                                        float su = look_level(depth_tex, SHARP_CLAMP, uv - vec2(0.0, 1.0 / pc.cam.v.light_col_h.w), 0.0).r;
                                        float sdn = look_level(depth_tex, SHARP_CLAMP, uv + vec2(0.0, 1.0 / pc.cam.v.light_col_h.w), 0.0).r;
                                        vec3 n = normalize(vec3((sl - sr) * 18.0, (sdn - su) * 18.0, 1.0));
                                        vel = reflect(vel, n) * row.dir_bounce.w;
                                        vel *= max(1.0 - row.spin_fric.z * 0.4, 0.0);
                                        next_pos = pos + n * 0.03;
                                    }}
                                }}
                            }}
                        }}
                    }}
                    gp.pos_age = vec4(next_pos, age);
                    gp.vel_life = vec4(vel, life);
                    gp.misc.y += gp.misc.z * pc.dt;
                    pc.parts.v[i] = gp;
                    float dist = length(next_pos - pc.cam.v.cam_pos_thick.xyz);
                    slice = p_depth_slice(dist);
                    atomicAdd(wg_hist[slice], 1u);
                    if (row.light_cfg.x > 0.0 && (p_hash(ps ^ ei) & 0xffu) < uint(row.light_cfg.x * 255.0)) {{
                        uint li = atomicAdd(pc.hist.v[32u], 1u);
                        if (li < 64u) {{
                            float fade = sin(clamp(age / life, 0.0, 1.0) * 3.1415926);
                            pc.lights.v[li].pos_radius = vec4(next_pos, row.light_cfg.y);
                            pc.lights.v[li].color_intensity = vec4(row.tint.rgb, row.light_cfg.z * fade);
                        }}
                    }}
                }}
            }}
        }}
        pc.slice_of.v[i] = slice;
    }}
    barrier();
    if (lid < 32u && wg_hist[lid] > 0u) {{
        atomicAdd(pc.hist.v[lid], wg_hist[lid]);
    }}
}}
"#
    )
}

pub fn pool_prefix_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
layout(local_size_x = 32) in;
{POOL_COMMON}
layout(push_constant, scalar) uniform Push {{
    PU32Buf hist;
    PU32Buf cursor;
    PCmdBuf cmds;
    PCntBuf cnt;
}} pc;

shared uint vals[32];
void main() {{
    uint tid = gl_LocalInvocationID.x;
    vals[tid] = pc.hist.v[tid];
    barrier();
    if (tid == 0u) {{
        uint sum = 0u;
        for (uint s = 0u; s < 32u; s++) {{
            uint c = vals[s];
            pc.cursor.v[s] = sum;
            DrawCmd dc;
            dc.vertex_count = 6u; dc.instance_count = c;
            dc.first_vertex = 0u; dc.first_instance = sum;
            pc.cmds.v[s] = dc;
            sum += c;
        }}
        DrawCmd all_dc;
        all_dc.vertex_count = 6u; all_dc.instance_count = sum;
        all_dc.first_vertex = 0u; all_dc.first_instance = 0u;
        pc.cmds.v[32u] = all_dc;
        pc.cnt.v.live_count = sum;
        pc.cnt.v.total_sorted = sum;
        pc.cnt.v.light_count = pc.hist.v[32u];
    }}
}}
"#
    )
}

pub fn pool_scatter_glsl() -> String {
    format!(
        r#"#version 460
#include "aero.glsl"
layout(local_size_x = 256) in;
{POOL_COMMON}
layout(push_constant, scalar) uniform Push {{
    PU32Buf slice_of;
    PU32Buf cursor;
    PU32Buf sorted;
    uint cap;
    uint pad;
}} pc;

shared uint lh[32];
shared uint loff[32];
void main() {{
    uint lid = gl_LocalInvocationID.x;
    if (lid < 32u) lh[lid] = 0u;
    barrier();
    uint i = gl_GlobalInvocationID.x;
    uint s = (i < pc.cap) ? pc.slice_of.v[i] : 0xffu;
    uint rank = 0u;
    if (s < 32u) rank = atomicAdd(lh[s], 1u);
    barrier();
    if (lid < 32u && lh[lid] > 0u) loff[lid] = atomicAdd(pc.cursor.v[lid], lh[lid]);
    barrier();
    if (s < 32u) pc.sorted.v[loff[s] + rank] = i;
}}
"#
    )
}
