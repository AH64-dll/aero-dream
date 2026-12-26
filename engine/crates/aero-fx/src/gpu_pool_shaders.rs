//! GLSL 4.60 shaders for the single-pool multi-emitter GPU particle system:
//! 7-layer explosions, shared 32x16x32 cloud shadow/glow grid, and moving-body wake physics.

/// Shared scalar-layout structs, RNG, cloud grid helpers, and slice helpers matching `gpu_pool_types.rs`.
pub(crate) const POOL_COMMON: &str = r#"
struct PoolParticle {
    vec4 pos_age;   // xyz = world pos, w = age
    vec4 vel_life;  // xyz = vel, w = life (<=0 means dead)
    vec4 misc;      // x = base_size, y = rot, z = spin, w = bitcast(emitter10 | gen6<<10 | role3<<16 | seed13<<19)
};

struct FxBody {
    vec4 pos_radius; // xyz = world pos, w = radius
    vec4 vel_halfh;  // xyz = velocity, w = half height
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
    vec4 render_cfg;        // [stretch, flip_fps, kind_mode, packed_vol_tex]
    vec4 tint;              // RGBA multiplier
    uvec4 flip_cfg;         // [tex_handle, cols, rows, flags]
    uvec4 state;            // [active, gen6, shape_kind, lut_slot]
};

struct SpawnJob {
    uint emitter;   // low 10 = slot, bits 16..19 = role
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
    vec4 cloud_origin;      // [min_x, min_y, min_z, cell_m]
    vec4 near_cfg;          // [near_plane, bitcast(body_count), lod_mode, bitcast(noise_3d_tex)]
};

layout(buffer_reference, scalar) buffer PPartBuf { PoolParticle v[]; };
layout(buffer_reference, scalar) readonly buffer PRowBuf { PoolRow v[]; };
layout(buffer_reference, scalar) readonly buffer PJobBuf { SpawnJob v[]; };
layout(buffer_reference, scalar) readonly buffer PBodyBuf { FxBody v[]; };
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
int p_cloud_idx(vec3 wp, vec4 co) {
    vec3 g = (wp - co.xyz) / max(co.w, 0.25);
    ivec3 c = ivec3(floor(g));
    if (c.x < 0 || c.x >= 32 || c.y < 0 || c.y >= 16 || c.z < 0 || c.z >= 32) return -1;
    return c.x + (c.z << 5) + (c.y << 10);
}
float p_cloud_cell(PU32Buf buf, ivec3 c) {
    if (c.x < 0 || c.x >= 32 || c.y < 0 || c.y >= 16 || c.z < 0 || c.z >= 32) return 0.0;
    return float(buf.v[c.x + (c.z << 5) + (c.y << 10)]) * 0.01;
}
float p_cloud_read(PU32Buf buf, vec3 wp, vec4 co) {
    // Trilinear interpolation eliminates coarse 2 m grid-block seams inside clouds.
    vec3 g = (wp - co.xyz) / max(co.w, 0.25) - 0.5;
    ivec3 b = ivec3(floor(g));
    vec3 f = g - vec3(b);
    float c000 = p_cloud_cell(buf, b + ivec3(0, 0, 0));
    float c100 = p_cloud_cell(buf, b + ivec3(1, 0, 0));
    float c010 = p_cloud_cell(buf, b + ivec3(0, 1, 0));
    float c110 = p_cloud_cell(buf, b + ivec3(1, 1, 0));
    float c001 = p_cloud_cell(buf, b + ivec3(0, 0, 1));
    float c101 = p_cloud_cell(buf, b + ivec3(1, 0, 1));
    float c011 = p_cloud_cell(buf, b + ivec3(0, 1, 1));
    float c111 = p_cloud_cell(buf, b + ivec3(1, 1, 1));
    float x00 = mix(c000, c100, f.x);
    float x10 = mix(c010, c110, f.x);
    float x01 = mix(c001, c101, f.x);
    float x11 = mix(c011, c111, f.x);
    return mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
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
    uint slot_id = job.emitter & 0x3ffu;
    uint role = (job.emitter >> 16u) & 0x7u;
    PoolRow row = pc.rows.v[slot_id];
    if (row.state.x == 0u) return;

    uint cur = pc.cnt.v.dead_top;
    while (cur > 0u) {{
        uint prev = atomicCompSwap(pc.cnt.v.dead_top, cur, cur - 1u);
        if (prev == cur) break;
        cur = prev;
    }}
    uint slot = 0u;
    uint rng = p_hash(job.seed ^ (tid * 747796405u) ^ (slot_id * 2891336453u) ^ (role * 2246822519u));
    if (cur > 0u) {{
        slot = pc.dead.v[cur - 1u];
        if (slot >= pc.cap) return;
    }} else {{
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

    uint mode = uint(row.render_cfg.z);
    uint shape = row.state.z;
    vec3 bd = row.dir_bounce.xyz;
    vec3 off = vec3(0.0);
    vec3 dir = bd;
    float spd = mix(row.life_speed.z, row.life_speed.w, p_rand(rng));
    float lf = max(mix(row.life_speed.x, row.life_speed.y, p_rand(rng)), 0.02);
    float sz = mix(row.size_rot.x, row.size_rot.y, p_rand(rng));
    float rot = mix(row.size_rot.z, row.size_rot.w, p_rand(rng));
    float spin = mix(row.spin_fric.x, row.spin_fric.y, p_rand(rng));
    vec3 pos = row.origin_tscale.xyz;
    vec3 vel = bd * spd;
    float age = 0.0;

    if (mode == 7u) {{
        // Explosion 7-layer cinematic expansion, scale-invariant from 1 m to 30 m.
        float sc = clamp(row.size_rot.y / 1.65, 0.15, 35.0);
        float qk = sqrt(sc);
        float ang = p_rand(rng) * 6.2831853;
        vec3 hdir = vec3(cos(ang), 0.0, sin(ang));
        if (role == 0u) {{
            // Flash (1-3 frames, huge bright core).
            pos += vec3(0.0, 0.35 * sc, 0.0);
            vel = vec3(0.0, 0.4 * qk, 0.0);
            sz = (2.8 + p_rand(rng) * 1.4) * sc;
            lf = 0.055 + p_rand(rng) * 0.035;
        }} else if (role == 1u) {{
            // Dense unified rolling fireball dome -> cooling soot mushroom cap.
            vec3 d = p_rand_dir(rng);
            d.y = abs(d.y) * 0.86 + 0.10;
            d = normalize(d);
            off = d * (0.14 + p_rand(rng) * 0.34) * sc;
            pos += off + vec3(0.0, 0.08 * sc, 0.0);
            vel = d * (1.25 + p_rand(rng) * 2.45) * qk + vec3(0.0, 1.55 * qk, 0.0);
            sz = (1.35 + p_rand(rng) * 1.15) * sc;
            lf = 1.2 + p_rand(rng) * 0.95;
            spin = (p_rand(rng) - 0.5) * 0.55;
        }} else if (role == 2u) {{
            // Ground shock ring of dust rolling radially outward as one continuous skirt.
            pos += hdir * (0.22 + p_rand(rng) * 0.38) * sc + vec3(0.0, (0.16 + p_rand(rng) * 0.24) * sc, 0.0);
            vel = hdir * (3.0 + p_rand(rng) * 2.6) * qk + vec3(0.0, (0.25 + p_rand(rng) * 0.40) * qk, 0.0);
            sz = (1.22 + p_rand(rng) * 0.78) * sc;
            lf = 1.45 + p_rand(rng) * 0.85;
            spin = (p_rand(rng) - 0.5) * 0.45;
        }} else if (role == 3u) {{
            // Fast incandescent sparks radiating outward with gravity & bounce.
            vec3 d = p_rand_dir(rng);
            d.y = abs(d.y) * 0.88 + 0.15;
            d = normalize(d);
            pos += d * 0.25 * sc;
            vel = d * (8.5 + p_rand(rng) * 12.5) * qk;
            sz = (0.075 + p_rand(rng) * 0.075) * clamp(qk, 0.5, 4.0);
            lf = 0.42 + p_rand(rng) * 0.70;
        }} else if (role == 4u) {{
            // Dark angular thrown debris chunks (bounded scale so 30 m blasts never spawn giant ovals).
            vec3 d = p_rand_dir(rng);
            d.y = abs(d.y) * 0.92 + 0.28;
            d = normalize(d);
            pos += d * 0.3 * sc;
            vel = d * (6.8 + p_rand(rng) * 8.2) * qk;
            sz = (0.07 + p_rand(rng) * 0.08) * clamp(qk, 0.65, 3.2);
            lf = 1.15 + p_rand(rng) * 0.95;
            spin = (p_rand(rng) - 0.5) * 9.0;
        }} else if (role == 5u) {{
            // Rising buoyant smoke column drifting with sky.wind.
            vec3 d = p_rand_dir(rng);
            d.y = abs(d.y) * 0.9 + 0.35;
            pos += vec3(d.x * 0.5, (0.3 + p_rand(rng) * 0.9), d.z * 0.5) * sc;
            vel = vec3(d.x * 1.1, 2.2 + p_rand(rng) * 3.0, d.z * 1.1) * qk;
            sz = (1.35 + p_rand(rng) * 1.15) * sc;
            lf = 2.4 + p_rand(rng) * 1.65;
            spin = (p_rand(rng) - 0.5) * 0.35;
        }} else {{
            // Slow glowing embers rising and swirling in the wind.
            vec3 d = p_rand_dir(rng);
            d.y = abs(d.y) * 0.8 + 0.3;
            pos += d * (0.4 + p_rand(rng) * 1.0) * sc;
            vel = vec3(d.x * 1.6, 1.8 + p_rand(rng) * 3.4, d.z * 1.6) * qk;
            sz = (0.055 + p_rand(rng) * 0.055) * max(qk, 0.45);
            lf = 1.9 + p_rand(rng) * 1.8;
        }}
    }} else {{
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
        pos += off;
        vel = dir * spd;
    }}
    uint meta = (slot_id & 0x3ffu)
        | ((row.state.y & 0x3fu) << 10u)
        | ((role & 0x7u) << 16u)
        | ((p_hash(rng) & 0x1fffu) << 19u);
    PoolParticle out_p;
    out_p.pos_age = vec4(pos, age);
    out_p.vel_life = vec4(vel, lf);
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
    PU32Buf cloud_dens;
    PU32Buf cloud_glow;
    PBodyBuf bodies;
    float dt;
    uint cap;
    float time;
    uint scene_lights;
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
            uint role = (meta >> 16u) & 0x7u;
            uint ps = meta >> 19u;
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
                    uint mode = uint(row.render_cfg.z);
                    vec3 pos = gp.pos_age.xyz;
                    vec3 vel = gp.vel_life.xyz;
                    vec3 grav = row.gravity_drag.xyz;
                    float drag_k = row.gravity_drag.w;
                    vec3 wind = row.wind_turb.xyz;
                    float turb_k = row.wind_turb.w;
                    float t_norm = age / life;

                    if (mode == 7u) {{
                        // Per-role physics for cohesive multi-phase explosion.
                        if (role == 0u) {{ grav = vec3(0.0); drag_k = 1.0; turb_k = 0.0; }}
                        else if (role == 1u) {{ grav = vec3(0.0, 2.2, 0.0); drag_k = 2.4; wind *= 0.25; }}
                        else if (role == 2u) {{ grav = vec3(0.0, -0.25, 0.0); drag_k = 2.2; wind *= 0.35; }}
                        else if (role == 3u) {{ grav = vec3(0.0, -11.5, 0.0); drag_k = 0.45; turb_k = 0.4; }}
                        else if (role == 4u) {{ grav = vec3(0.0, -12.5, 0.0); drag_k = 0.25; turb_k = 0.0; }}
                        else if (role == 5u) {{ grav = vec3(0.0, 1.55, 0.0); drag_k = 0.95; wind *= 0.72; }}
                        else if (role == 6u) {{ grav = vec3(0.0, 0.45, 0.0); drag_k = 1.4; wind *= 0.45; }}
                        else {{ grav = vec3(0.0, 0.75, 0.0); drag_k = 0.85; turb_k = 2.2; wind *= 0.85; }}
                    }}

                    vel += (grav + wind * 0.72) * pc.dt;
                    if (turb_k > 0.001) {{
                        vec3 np = pos * max(row.origin_tscale.w, 0.05) + vec3(0.0, pc.time * 0.55, 0.0);
                        vec3 turb = vec3(
                            p_noise(np + vec3(13.1, 0.0, 0.0)),
                            p_noise(np + vec3(0.0, 29.7, 0.0)),
                            p_noise(np + vec3(0.0, 0.0, 47.3))
                        );
                        vel += turb * (turb_k * pc.dt);
                    }}

                    // Wake impulse from moving bodies / walkers passing through smoke, dust, leaves, or embers.
                    uint n_bodies = floatBitsToUint(pc.cam.v.near_cfg.y);
                    bool feels_wake = (mode == 2u || mode == 3u || mode == 7u || mode == 9u || mode == 10u);
                    if (feels_wake && n_bodies > 0u) {{
                        for (uint bi = 0u; bi < min(n_bodies, 32u); bi++) {{
                            FxBody b = pc.bodies.v[bi];
                            vec3 d = pos - b.pos_radius.xyz;
                            float dy = abs(d.y);
                            if (dy > b.vel_halfh.w + 1.8) continue;
                            float dist2 = dot(d.xz, d.xz);
                            float rad = b.pos_radius.w + 1.5;
                            if (dist2 < rad * rad && dist2 > 1e-4) {{
                                float dist = sqrt(dist2);
                                float bspd = length(b.vel_halfh.xyz);
                                float w = (1.0 - dist / rad);
                                w = w * w * clamp(bspd * 0.35 + 0.15, 0.0, 2.2);
                                vec3 out_n = vec3(d.x / dist, 0.12, d.z / dist);
                                vec3 swirl = cross(vec3(0.0, 1.0, 0.0), out_n);
                                float sign_s = (dot(d.xz, vec2(-b.vel_halfh.z, b.vel_halfh.x)) >= 0.0) ? 1.0 : -1.0;
                                vel += (out_n * (2.6 * w) + b.vel_halfh.xyz * (0.85 * w) + swirl * (1.2 * w * sign_s)) * pc.dt;
                            }}
                        }}
                    }}

                    float drag = max(1.0 - drag_k * pc.dt, 0.0);
                    vel *= drag;
                    vec3 next_pos = pos + vel * pc.dt;

                    // Debris chunks probabilistically emit tiny smoke/ember trail puffs into the dead stack.
                    if (mode == 7u && role == 4u && t_norm < 0.72 && length(vel) > 2.2) {{
                        uint tr_rng = p_hash(i ^ uint(pc.time * 120.0) ^ ps);
                        if ((tr_rng & 3u) == 0u) {{
                            uint cur = pc.cnt.v.dead_top;
                            if (cur > 0u) {{
                                uint prev = atomicCompSwap(pc.cnt.v.dead_top, cur, cur - 1u);
                                if (prev == cur) {{
                                    uint ts = pc.dead.v[cur - 1u];
                                    if (ts < pc.cap) {{
                                        PoolParticle tp;
                                        tp.pos_age = vec4(pos, 0.0);
                                        tp.vel_life = vec4(vel * 0.08 + vec3(0.0, 0.35, 0.0), 0.65);
                                        uint tmeta = (ei & 0x3ffu) | (eg << 10u) | (6u << 16u) | ((tr_rng & 0x1fffu) << 19u);
                                        tp.misc = vec4(gp.misc.x * 4.2, p_rand(tr_rng) * 6.28, (p_rand(tr_rng) - 0.5) * 0.5, uintBitsToFloat(tmeta));
                                        pc.parts.v[ts] = tp;
                                    }}
                                }}
                            }}
                        }}
                    }}

                    // Depth-buffer collision: puffs flatten & roll outward on ground; rain makes subtle low mist.
                    uint depth_tex = floatBitsToUint(pc.cam.v.cam_up_tex.w);
                    if ((row.flip_cfg.w & 2u) != 0u && depth_tex != 0u && !(mode == 7u && role == 0u)) {{
                        vec4 clip = pc.cam.v.view_proj * vec4(next_pos, 1.0);
                        if (clip.w > 0.05) {{
                            vec2 uv = clip.xy / clip.w * 0.5 + 0.5;
                            if (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) {{
                                float sd = look_level(depth_tex, SHARP_CLAMP, uv, 0.0).r;
                                float pd = clip.z / clip.w;
                                if (sd > 0.0 && pd < sd) {{
                                    float sw = p_lin_depth(pc.cam.v.inv_view_proj, uv, sd);
                                    float max_t = (mode == 8u) ? 0.28 : pc.cam.v.cam_pos_thick.w;
                                    if (clip.w - sw < max_t) {{
                                        float sl = look_level(depth_tex, SHARP_CLAMP, uv - vec2(1.0 / pc.cam.v.light_dir_w.w, 0.0), 0.0).r;
                                        float sr = look_level(depth_tex, SHARP_CLAMP, uv + vec2(1.0 / pc.cam.v.light_dir_w.w, 0.0), 0.0).r;
                                        float su = look_level(depth_tex, SHARP_CLAMP, uv - vec2(0.0, 1.0 / pc.cam.v.light_col_h.w), 0.0).r;
                                        float sdn = look_level(depth_tex, SHARP_CLAMP, uv + vec2(0.0, 1.0 / pc.cam.v.light_col_h.w), 0.0).r;
                                        vec3 n = normalize(vec3((sl - sr) * 18.0, (sdn - su) * 18.0, 1.0));
                                        if (mode == 8u && life > 0.22) {{
                                            // Subtle ground splash mist puff (no mid-air blue bubbles).
                                            uint srng = p_hash(ps ^ i ^ uint(pc.time * 1000.0));
                                            float ang = p_rand(srng) * 6.2831853;
                                            vel = vec3(cos(ang) * 0.45, 0.35 + p_rand(srng) * 0.28, sin(ang) * 0.45);
                                            next_pos = pos + vec3(0.0, 0.02, 0.0);
                                            age = 0.0;
                                            life = 0.14 + p_rand(srng) * 0.07;
                                            gp.misc.x = max(gp.misc.x * 3.0, 0.09);
                                        }} else if (mode == 2u || mode == 3u || (mode == 7u && (role == 1u || role == 2u || role == 5u))) {{
                                            // Roll tangentially outward instead of bouncing vertically like a ball.
                                            vec3 horiz = vec3(vel.x, 0.0, vel.z);
                                            float hlen = length(horiz);
                                            vec3 out_h = hlen > 0.01 ? horiz / hlen : p_rand_dir(ps);
                                            out_h.y = 0.0;
                                            vel = out_h * max(hlen * 1.12, abs(vel.y) * 0.45) + vec3(0.0, max(vel.y * 0.04, 0.0), 0.0);
                                            next_pos = pos + vec3(0.0, 0.04, 0.0);
                                        }} else {{
                                            vel = reflect(vel, n) * row.dir_bounce.w;
                                            vel *= max(1.0 - row.spin_fric.z * 0.4, 0.0);
                                            next_pos = pos + n * 0.03;
                                        }}
                                    }}
                                }}
                            }}
                        }}
                    }}

                    // Splat volumetric puffs into shared 32x16x32 cloud density & glow grids for unified shadowing.
                    if (mode == 2u || mode == 3u || (mode == 7u && (role <= 2u || role == 5u || role == 6u))) {{
                        int ci = p_cloud_idx(next_pos, pc.cam.v.cloud_origin);
                        if (ci >= 0) {{
                            float dens_w = (mode == 7u && role == 0u) ? 0.0 : clamp(gp.misc.x * 0.55 * (1.0 - t_norm * 0.5), 0.05, 2.5);
                            if (dens_w > 0.01) atomicAdd(pc.cloud_dens.v[ci], uint(dens_w * 100.0));
                            float heat_w = 0.0;
                            if (mode == 7u && role == 0u) heat_w = 8.0 * (1.0 - t_norm);
                            else if (mode == 7u && role == 1u && t_norm < 0.65) heat_w = 3.6 * (1.0 - t_norm * 1.4);
                            if (heat_w > 0.01) atomicAdd(pc.cloud_glow.v[ci], uint(heat_w * 100.0));
                        }}
                    }} else if (mode == 1u) {{
                        int ci = p_cloud_idx(next_pos, pc.cam.v.cloud_origin);
                        if (ci >= 0) atomicAdd(pc.cloud_glow.v[ci], uint(clamp((1.0 - t_norm) * 90.0, 4.0, 90.0)));
                    }}

                    gp.pos_age = vec4(next_pos, age);
                    gp.vel_life = vec4(vel, life);
                    gp.misc.y += gp.misc.z * pc.dt;
                    pc.parts.v[i] = gp;
                    float dist = length(next_pos - pc.cam.v.cam_pos_thick.xyz);
                    slice = p_depth_slice(dist);
                    atomicAdd(wg_hist[slice], 1u);

                    // Flash drives an instant intense point light; fire/sparks/fireball emit fading lights.
                    bool force_light = (mode == 7u && role == 0u);
                    bool chance_light = row.light_cfg.x > 0.0 && !(mode == 7u && role != 1u)
                        && (p_hash(ps ^ ei) & 0xffu) < uint(row.light_cfg.x * 255.0);
                    if (force_light || chance_light) {{
                        uint li = pc.scene_lights + atomicAdd(pc.hist.v[32u], 1u);
                        if (li < 64u) {{
                            float fade = force_light
                                ? (1.0 - t_norm) * (1.0 - t_norm) * 4.5
                                : sin(clamp(t_norm, 0.0, 1.0) * 3.1415926);
                            vec3 lcol = force_light ? vec3(1.0, 0.90, 0.65) : row.tint.rgb;
                            pc.lights.v[li].pos_radius = vec4(next_pos, row.light_cfg.y * (force_light ? 1.8 : 1.0));
                            pc.lights.v[li].color_intensity = vec4(lcol, row.light_cfg.z * fade);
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
        pc.cnt.v.light_count = min(pc.cnt.v.light_count + pc.hist.v[32u], 64u);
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
