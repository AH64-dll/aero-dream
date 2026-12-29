//! GLSL 4.60 shaders for the single-pool multi-emitter GPU particle system:
//! timed 7-layer explosions, toroidal mushroom roll, continuous debris ribbons,
//! burning fire (blue base, detached tongues, above smoke, sparks), 64-hit material bursts,
//! shared 32x16x32 cloud shadow/glow grid, and moving-body wake physics.

/// Shared scalar-layout structs, RNG, cloud grid helpers, and slice helpers matching `gpu_pool_types.rs`.
pub(crate) const POOL_COMMON: &str = r#"
struct PoolParticle {
    vec4 pos_age;   // xyz = world pos, w = age (negative = start delay, hidden until >= 0)
    vec4 vel_life;  // xyz = vel, w = life (<=0 means dead)
    vec4 misc;      // x = base_size, y = rot, z = spin, w = bitcast(emitter10 | gen6<<10 | role3<<16 | flag1<<19 | seed12<<20)
};

struct FxBody {
    vec4 pos_radius; // xyz = world pos, w = radius
    vec4 vel_halfh;  // xyz = velocity, w = half height
};

struct HitJob {
    vec4 pos_strength; // xyz = pos, w = strength scale
    vec4 normal_kind;  // xyz = normal, w = bitcast(HitKind)
    uvec4 counts_seed; // x = primary, y = dust, z = seed, w = reserved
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
    uint emitter;   // low 10 = slot, bits 16..19 = role, bit 24 = hit batch flag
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
    uvec4 aux_cfg;          // [smoke_tex, scene_color_tex, spare_flag, hit_slot]
    uvec4 airs;             // [address of PAirs in two halves, count, 0]
    uvec4 meter;            // [address of PMeter in two halves or 0, stops of exposure, 0]
};
layout(buffer_reference, scalar) readonly buffer PMeter { float light; };


// The beginning of `Air` in render/air.glsl.
layout(buffer_reference, scalar) readonly buffer PAir {
    vec3 corner;
    float cell;
    ivec3 size;
    uint skipped[34];
    uint before[2];
    uint smoke;
};
layout(buffer_reference, scalar) readonly buffer PAirs { PAir at[]; };

layout(buffer_reference, scalar) buffer PPartBuf { PoolParticle v[]; };
layout(buffer_reference, scalar) readonly buffer PRowBuf { PoolRow v[]; };
layout(buffer_reference, scalar) readonly buffer PJobBuf { SpawnJob v[]; };
layout(buffer_reference, scalar) readonly buffer PHitBuf { HitJob v[]; };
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
    vec3 g = (wp - co.xyz) / max(co.w, 0.25) - 0.5;
    if (g.x < -1.0 || g.x > 32.0 || g.y < -1.0 || g.y > 16.0 || g.z < -1.0 || g.z > 32.0) return 0.0;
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
    float raw = mix(mix(x00, x10, f.y), mix(x01, x11, f.y), f.z);
    // Smooth fade over outer 2 cells prevents grid-boundary box edges at any explosion scale.
    float ex = smoothstep(0.0, 2.0, g.x) * smoothstep(31.0, 29.0, g.x);
    float ey = smoothstep(0.0, 1.5, g.y) * smoothstep(15.0, 13.0, g.y);
    float ez = smoothstep(0.0, 2.0, g.z) * smoothstep(31.0, 29.0, g.z);
    return raw * ex * ey * ez;
}
vec3 p_cone_dir(vec3 n, float spread, inout uint rng) {
    vec3 up = abs(n.y) < 0.9 ? vec3(0.0, 1.0, 0.0) : vec3(1.0, 0.0, 0.0);
    vec3 t = normalize(cross(n, up));
    vec3 b = cross(n, t);
    float th = p_rand(rng) * 6.2831853;
    float sp = sqrt(p_rand(rng)) * spread;
    return normalize(n * cos(sp) + (t * cos(th) + b * sin(th)) * sin(sp));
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
    PHitBuf hits;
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
    uint local_i = tid - job.offset;
    bool is_hit_job = (job.emitter & (1u << 24u)) != 0u;
    uint slot_id = job.emitter & 0x3ffu;
    uint role = (job.emitter >> 16u) & 0x7u;
    PoolRow row = pc.rows.v[slot_id];
    if (!is_hit_job && row.state.x == 0u) return;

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
                float rem = max(1.0 - max(gp.pos_age.w, 0.0) / gp.vel_life.w, 0.0);
                score = gp.misc.x * rem / (dot(dd, dd) + 0.5);
            }}
            if (score < best_score) {{ best_score = score; slot = cand; }}
        }}
        atomicAdd(pc.cnt.v.evicted, 1u);
    }}

    vec3 pos = vec3(0.0);
    vec3 vel = vec3(0.0);
    float lf = 0.5;
    float sz = 0.1;
    float rot = p_rand(rng) * 6.2831853;
    float spin = 0.0;
    float age = 0.0;
    uint flag1 = 0u;
    uint gen6 = row.state.y & 0x3fu;

    if (is_hit_job) {{
        // Material-aware hit burst (up to 64 hits/tick in one dispatch, <= 6 particles each).
        uint hit_i = (job.emitter >> 10u) & 0x3fffu;
        HitJob hj = pc.hits.v[hit_i];
        uint kind = floatBitsToUint(hj.normal_kind.w) & 0x7u;
        bool is_dust = (local_i >= hj.counts_seed.x);
        role = kind;
        flag1 = is_dust ? 1u : 0u;
        vec3 n = normalize(hj.normal_kind.xyz + vec3(0.0, 1e-4, 0.0));
        float st = clamp(hj.pos_strength.w, 0.35, 2.2);
        pos = hj.pos_strength.xyz + n * (is_dust ? 0.08 : 0.04);
        slot_id = pc.cam.v.aux_cfg.w & 0x3ffu;
        gen6 = pc.rows.v[slot_id].state.y & 0x3fu;
        if (is_dust || kind == 6u) {{
            vec3 d = p_cone_dir(n, 1.25, rng);
            vel = d * (0.65 + p_rand(rng) * 1.45) * st + vec3(0.0, 0.25, 0.0);
            sz = (kind == 6u ? 0.24 : 0.28) * (0.75 + p_rand(rng) * 0.55) * sqrt(st);
            lf = 0.42 + p_rand(rng) * 0.38;
            spin = (p_rand(rng) - 0.5) * 0.6;
        }} else if (kind == 0u) {{
            // Metal sparks.
            vel = p_cone_dir(n, 0.95, rng) * (4.5 + p_rand(rng) * 7.5) * st;
            sz = (0.045 + p_rand(rng) * 0.045) * clamp(sqrt(st), 0.7, 1.5);
            lf = 0.22 + p_rand(rng) * 0.32;
        }} else if (kind == 1u || kind == 2u) {{
            // Stone / brick angular chips.
            vel = p_cone_dir(n, 0.85, rng) * (2.2 + p_rand(rng) * 4.4) * st;
            sz = (0.055 + p_rand(rng) * 0.055) * clamp(sqrt(st), 0.7, 1.6);
            lf = 0.48 + p_rand(rng) * 0.55;
            spin = (p_rand(rng) - 0.5) * 14.0;
        }} else if (kind == 3u) {{
            // Wood splinters.
            vel = p_cone_dir(n, 0.9, rng) * (2.4 + p_rand(rng) * 4.6) * st;
            sz = (0.075 + p_rand(rng) * 0.065) * clamp(sqrt(st), 0.7, 1.6);
            lf = 0.52 + p_rand(rng) * 0.55;
            spin = (p_rand(rng) - 0.5) * 12.0;
        }} else if (kind == 4u) {{
            // Glass glitter.
            vel = p_cone_dir(n, 1.05, rng) * (2.8 + p_rand(rng) * 5.2) * st;
            sz = (0.042 + p_rand(rng) * 0.040) * clamp(sqrt(st), 0.7, 1.4);
            lf = 0.45 + p_rand(rng) * 0.50;
            spin = (p_rand(rng) - 0.5) * 18.0;
        }} else {{
            // Water droplets.
            vel = p_cone_dir(n, 0.72, rng) * (2.6 + p_rand(rng) * 4.8) * st;
            sz = (0.055 + p_rand(rng) * 0.050) * clamp(sqrt(st), 0.7, 1.5);
            lf = 0.42 + p_rand(rng) * 0.45;
        }}
    }} else {{
        uint mode = uint(row.render_cfg.z);
        uint shape = row.state.z;
        vec3 bd = row.dir_bounce.xyz;
        vec3 off = vec3(0.0);
        vec3 dir = bd;
        float spd = mix(row.life_speed.z, row.life_speed.w, p_rand(rng));
        lf = max(mix(row.life_speed.x, row.life_speed.y, p_rand(rng)), 0.02);
        sz = mix(row.size_rot.x, row.size_rot.y, p_rand(rng));
        rot = mix(row.size_rot.z, row.size_rot.w, p_rand(rng));
        spin = mix(row.spin_fric.x, row.spin_fric.y, p_rand(rng));
        pos = row.origin_tscale.xyz;
        vel = bd * spd;

        if (mode == 7u) {{
            // Explosion 7-layer expansion with exact real-time ordering (scale-invariant 1 m..30 m).
            float sc = clamp(row.size_rot.y / 1.65, 0.15, 35.0);
            float qk = sqrt(sc);
            float ang = p_rand(rng) * 6.2831853;
            vec3 hdir = vec3(cos(ang), 0.0, sin(ang));
            float phase = float(p_hash(slot_id * 19349663u) & 0xffu) * 0.02454;
            if (role == 0u) {{
                // Uneven flash core (1-2 frames, drives real bloom lens glow!).
                pos += vec3(0.0, 0.42 * sc, 0.0);
                vel = vec3(0.0, 0.35 * qk, 0.0);
                sz = (1.6 + p_rand(rng) * 1.1) * sc;
                lf = 0.042 + p_rand(rng) * 0.020;
            }} else if (role == 1u) {{
                // Fireball dome: full brightness at 0.03 s, expands fast to 0.25 s, curls into mushroom.
                vec3 d = p_rand_dir(rng);
                d.y = abs(d.y) * 0.88 + 0.12;
                d = normalize(d);
                off = d * (0.08 + p_rand(rng) * 0.28) * sc;
                pos += off + vec3(0.0, 0.22 * sc, 0.0);
                vel = d * (2.6 + p_rand(rng) * 3.8) * qk + vec3(0.0, 2.3 * qk, 0.0);
                sz = (1.15 + p_rand(rng) * 0.95) * sc;
                lf = 1.6 + p_rand(rng) * 1.3;
                spin = (p_rand(rng) - 0.5) * 0.65;
            }} else if (role == 2u) {{
                // Dust ring: delayed until 0.08..0.14 s AFTER the fire!
                // Lobed azimuthal waves create thick plumes separated by real gaps/holes.
                float l1 = 0.5 + 0.5 * sin(ang * 5.0 + phase);
                float l2 = 0.5 + 0.5 * cos(ang * 9.0 - phase * 1.7);
                float lobe = l1 * 0.72 + l2 * 0.28;
                // Concentrate puffs into lobes while leaving visible gaps.
                if (lobe < 0.34 && (p_rand(rng) < 0.75)) {{
                    ang += 0.42 * (p_rand(rng) > 0.5 ? 1.0 : -1.0);
                    hdir = vec3(cos(ang), 0.0, sin(ang));
                    lobe = 0.72;
                }}
                float tall = (0.18 + pow(lobe, 1.4) * 0.88 + p_rand(rng) * 0.38);
                pos += hdir * (0.35 + p_rand(rng) * 0.45) * sc + vec3(0.0, tall * 0.42 * sc, 0.0);
                vel = hdir * (3.6 + lobe * 4.2 + p_rand(rng) * 1.8) * qk
                    + vec3(0.0, (0.55 + lobe * 1.25 + p_rand(rng) * 0.55) * qk, 0.0);
                sz = (0.95 + lobe * 0.95 + p_rand(rng) * 0.55) * sc;
                lf = 1.7 + p_rand(rng) * 1.6;
                age = -(0.08 + p_rand(rng) * 0.06);
                spin = (p_rand(rng) - 0.5) * 0.55;
            }} else if (role == 3u) {{
                // Incandescent sparks radiating outward.
                vec3 d = p_rand_dir(rng);
                d.y = abs(d.y) * 0.88 + 0.16;
                d = normalize(d);
                pos += d * 0.22 * sc;
                // A few fly very far.
                float fast = p_rand(rng);
                vel = d * (12.0 + fast * fast * 34.0) * qk;
                sz = (0.055 + p_rand(rng) * 0.06) * clamp(qk, 0.55, 3.6);
                lf = 0.5 + p_rand(rng) * 1.0;
            }} else if (role == 4u) {{
                // Angular dark thrown debris chunks that draw continuous tapered smoke ribbons.
                vec3 d = p_rand_dir(rng);
                d.y = abs(d.y) * 0.92 + 0.32;
                d = normalize(d);
                pos += d * 0.32 * sc;
                vel = d * (7.2 + p_rand(rng) * 8.5) * qk;
                sz = (0.07 + p_rand(rng) * 0.075) * clamp(qk, 0.65, 2.8);
                lf = 1.25 + p_rand(rng) * 1.1;
                spin = (p_rand(rng) - 0.5) * 10.0;
            }} else if (role == 5u) {{
                // Buoyant mushroom column: gentle rise + long 5..8 s life so full plume stays framed at 4 s.
                float rr = (0.14 + p_rand(rng) * 0.48) * sc;
                pos += vec3(cos(ang) * rr, (0.15 + p_rand(rng) * 0.55) * sc, sin(ang) * rr);
                vel = vec3(cos(ang) * (0.28 + p_rand(rng) * 0.58), 0.75 + p_rand(rng) * 1.15, sin(ang) * (0.28 + p_rand(rng) * 0.58)) * qk;
                sz = (1.35 + p_rand(rng) * 1.15) * sc;
                lf = 5.4 + p_rand(rng) * 3.0;
                age = -(0.18 + p_rand(rng) * 0.22);
                spin = (p_rand(rng) - 0.5) * 0.42;
            }} else {{
                // Swirling hot embers.
                vec3 d = p_rand_dir(rng);
                d.y = abs(d.y) * 0.8 + 0.3;
                pos += d * (0.35 + p_rand(rng) * 0.95) * sc;
                vel = vec3(d.x * 1.6, 2.0 + p_rand(rng) * 3.6, d.z * 1.6) * qk;
                sz = (0.05 + p_rand(rng) * 0.05) * max(qk, 0.45);
                lf = 2.1 + p_rand(rng) * 2.0;
            }}
        }} else if (mode == 1u) {{
            // Burning fire: thin flames, blue-hot foot core, smoke starting ABOVE, dancing sparks.
            float fsc = clamp(row.size_rot.y / 0.78, 0.25, 12.0);
            float th = p_rand(rng) * 6.2831853;
            float r_rad = (shape == 1u) ? row.shape_a.y : (shape == 2u ? max(row.shape_a.x, row.shape_a.z) : 0.26 * fsc);
            float rr = sqrt(p_rand(rng)) * r_rad;
            vec3 base_off = vec3(cos(th) * rr, 0.0, sin(th) * rr);
            if (shape == 2u) {{
                vec3 h = row.shape_a.xyz;
                base_off = vec3((p_rand(rng) * 2.0 - 1.0) * h.x, (p_rand(rng) * 2.0 - 1.0) * h.y * 0.2, (p_rand(rng) * 2.0 - 1.0) * h.z);
            }}
            pos += base_off;
            if (role == 1u) {{
                // Blue-hot hydrocarbon foot core.
                pos.y += 0.04 * fsc;
                vel = vec3((p_rand(rng) - 0.5) * 0.35, 0.7 + p_rand(rng) * 0.8, (p_rand(rng) - 0.5) * 0.35) * sqrt(fsc);
                sz = (0.28 + p_rand(rng) * 0.20) * fsc;
                lf = 0.24 + p_rand(rng) * 0.16;
            }} else if (role == 2u) {{
                // Smoke starts ABOVE the flame tongues.
                pos.y += (1.15 + p_rand(rng) * 0.45) * fsc;
                vel = vec3((p_rand(rng) - 0.5) * 0.65, 1.3 + p_rand(rng) * 1.1, (p_rand(rng) - 0.5) * 0.65) * sqrt(fsc);
                sz = (0.85 + p_rand(rng) * 0.65) * fsc;
                lf = 2.1 + p_rand(rng) * 1.6;
                spin = (p_rand(rng) - 0.5) * 0.35;
            }} else if (role == 3u) {{
                // Dancing sparks/embers spiraling above the fire.
                pos.y += 0.25 * fsc;
                vel = vec3((p_rand(rng) - 0.5) * 1.6, 2.4 + p_rand(rng) * 2.8, (p_rand(rng) - 0.5) * 1.6) * sqrt(fsc);
                sz = (0.013 + p_rand(rng) * 0.013) * clamp(sqrt(fsc), 0.6, 2.0);
                lf = 0.85 + p_rand(rng) * 0.95;
            }} else {{
                // Thin licking flames.
                float lean = (p_rand(rng) - 0.5) * 0.55;
                vel = vec3(lean * 0.9, (1.6 + p_rand(rng) * 2.1), (p_rand(rng) - 0.5) * 0.55) * sqrt(fsc);
                sz = (0.36 + p_rand(rng) * 0.34) * fsc;
                lf = 0.38 + p_rand(rng) * 0.46;
                rot = lean * 0.45;
                spin = (p_rand(rng) - 0.5) * 0.55;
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
    }}

    uint meta = (slot_id & 0x3ffu)
        | (gen6 << 10u)
        | ((role & 0x7u) << 16u)
        | ((flag1 & 0x1u) << 19u)
        | ((p_hash(rng) & 0xfffu) << 20u);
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
            uint flag1 = (meta >> 19u) & 0x1u;
            uint ps = meta >> 20u;
            PoolRow row = pc.rows.v[ei];
            if (row.state.y != eg || row.state.x == 0u) {{
                gp.vel_life.w = 0.0;
                pc.parts.v[i] = gp;
                uint di = atomicAdd(pc.cnt.v.dead_top, 1u);
                if (di < pc.cap) pc.dead.v[di] = i;
            }} else {{
                float age = gp.pos_age.w + pc.dt;
                if (age < 0.0) {{
                    // Delayed phase (dust ring / smoke column): wait silently until ignition moment.
                    gp.pos_age.w = age;
                    pc.parts.v[i] = gp;
                }} else if (age >= life) {{
                    gp.vel_life.w = 0.0;
                    pc.parts.v[i] = gp;
                    uint di = atomicAdd(pc.cnt.v.dead_top, 1u);
                    if (di < pc.cap) pc.dead.v[di] = i;
                }} else {{
                    uint mode = uint(row.render_cfg.z);
                    bool is_spare = (pc.cam.v.aux_cfg.z != 0u);
                    vec3 pos = gp.pos_age.xyz;
                    vec3 vel = gp.vel_life.xyz;
                    vec3 grav = row.gravity_drag.xyz;
                    float drag_k = row.gravity_drag.w;
                    vec3 wind = row.wind_turb.xyz;
                    float turb_k = row.wind_turb.w;
                    float t_norm = age / life;
                    vec3 orig = row.origin_tscale.xyz;

                    if (mode == 7u) {{
                        float sc = clamp(row.size_rot.y / 1.65, 0.15, 35.0);
                        vec3 rel = pos - orig;
                        float r_xz = length(rel.xz);
                        vec3 out_xz = (r_xz > 0.05) ? vec3(rel.x / r_xz, 0.0, rel.z / r_xz) : vec3(0.0);
                        if (role == 0u) {{
                            grav = vec3(0.0); drag_k = 1.0; turb_k = 0.0;
                        }} else if (role == 1u) {{
                            // Fireball: fast outward surge then gentle buoyancy + toroidal mushroom curl.
                            grav = vec3(0.0, age < 0.25 ? 2.8 : 1.05, 0.0);
                            drag_k = age < 0.25 ? 2.2 : 3.4;
                            wind *= 0.22;
                            float cap_h = rel.y / max(sc, 0.25);
                            if (cap_h > 0.8 && r_xz > 0.65 * sc) {{
                                vel += (out_xz * 0.55 - vec3(0.0, 1.1, 0.0)) * pc.dt * sqrt(sc);
                            }} else if (cap_h < 0.6) {{
                                vel += (-out_xz * 0.35 + vec3(0.0, 0.8, 0.0)) * pc.dt * sqrt(sc);
                            }}
                        }} else if (role == 2u) {{
                            // Ground dust ring: surges radially outward, decelerates, curls up at rim.
                            grav = vec3(0.0, -0.35, 0.0);
                            drag_k = 2.05;
                            wind *= 0.35;
                            vel += vec3(0.0, clamp(length(vel.xz) * 0.16, 0.0, 1.8), 0.0) * pc.dt;
                        }} else if (role == 3u) {{
                            grav = vec3(0.0, -11.5, 0.0); drag_k = 0.45; turb_k = 0.4;
                        }} else if (role == 4u) {{
                            grav = vec3(0.0, -12.5, 0.0); drag_k = 0.24; turb_k = 0.0;
                        }} else if (role == 5u) {{
                            // Rising mushroom column with authentic toroidal stem+cap roll (framed at 4 s!).
                            float h_sc = rel.y / max(sc, 0.25);
                            float cap_turn = smoothstep(1.2, 2.8, h_sc);
                            float rim_down = smoothstep(0.9, 2.4, r_xz / max(sc, 0.25)) * cap_turn;
                            vec3 curl = mix(
                                -out_xz * 0.55 + vec3(0.0, 0.95, 0.0),
                                out_xz * (1.25 - rim_down * 1.05) + vec3(0.0, 0.15 - rim_down * 1.25, 0.0),
                                cap_turn
                            );
                            grav = vec3(0.0, 0.34 * (1.0 - cap_turn * 0.75), 0.0);
                            vel += curl * (pc.dt * sqrt(sc) * 0.85);
                            drag_k = 1.38;
                            wind *= mix(0.20, 0.55, cap_turn);
                        }} else if (role == 6u) {{
                            // Debris ribbon trail: slows quickly and lingers softly as it tears apart.
                            grav = vec3(0.0, 0.25, 0.0); drag_k = 3.2; wind *= 0.55; turb_k = 0.65;
                        }} else {{
                            grav = vec3(0.0, 0.85, 0.0); drag_k = 0.85; turb_k = 2.4; wind *= 0.85;
                        }}
                    }} else if (mode == 1u) {{
                        if (role == 1u) {{ grav = vec3(0.0, 2.0, 0.0); drag_k = 1.4; turb_k = 0.8; wind *= 0.15; }}
                        else if (role == 2u) {{ grav = vec3(0.0, 1.0, 0.0); drag_k = 0.65; turb_k = 0.9; wind *= 0.72; }}
                        else if (role == 3u) {{ grav = vec3(0.0, 1.8, 0.0); drag_k = 0.8; turb_k = 3.2; wind *= 0.65; }}
                        else {{
                            // Flames lean inward slightly then detach/flicker upward.
                            vec2 to_c = (orig.xz - pos.xz);
                            vel.xz += to_c * (1.8 * pc.dt * (1.0 - t_norm));
                            grav = vec3(0.0, 3.8, 0.0); drag_k = 0.9; turb_k = 2.2; wind *= 0.35;
                        }}
                    }} else if (mode == 13u) {{
                        if (flag1 == 1u || role == 6u) {{
                            grav = vec3(0.0, 0.15, 0.0); drag_k = 2.6; turb_k = 0.35;
                        }} else {{
                            grav = vec3(0.0, -10.8, 0.0); drag_k = 0.28; turb_k = 0.0;
                        }}
                    }}

                    vel += (grav + wind * 0.72) * pc.dt;
                    if (row.shape_b.w != 0.0) {{
                        vec3 way = row.origin_tscale.xyz - pos;
                        vel += way / max(length(way), 0.3) * (row.shape_b.w * pc.dt);
                    }}
                    if (turb_k > 0.001) {{
                        vec3 np = pos * max(row.origin_tscale.w, 0.05) + vec3(0.0, pc.time * 0.55, 0.0);
                        vec3 turb = vec3(
                            p_noise(np + vec3(13.1, 0.0, 0.0)),
                            p_noise(np + vec3(0.0, 29.7, 0.0)),
                            p_noise(np + vec3(0.0, 0.0, 47.3))
                        );
                        vel += turb * (turb_k * pc.dt);
                    }}

                    uint n_bodies = floatBitsToUint(pc.cam.v.near_cfg.y);
                    bool feels_wake = (mode == 2u || mode == 3u || mode == 7u || mode == 9u || mode == 10u);
                    if (feels_wake && n_bodies > 0u) {{
                        for (uint bi = 0u; bi < min(n_bodies, 32u); bi++) {{
                            FxBody b = pc.bodies.v[bi];
                            vec3 d = pos - b.pos_radius.xyz;
                            if (abs(d.y) > b.vel_halfh.w + 1.8) continue;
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

                    // Continuous tapered smoke ribbon spawned behind every flying debris chunk!
                    if (!is_spare && mode == 7u && role == 4u && t_norm < 0.78 && length(vel) > 1.8) {{
                        uint cur = pc.cnt.v.dead_top;
                        if (cur > 0u) {{
                            uint prev = atomicCompSwap(pc.cnt.v.dead_top, cur, cur - 1u);
                            if (prev == cur) {{
                                uint ts = pc.dead.v[cur - 1u];
                                if (ts < pc.cap) {{
                                    uint tr_rng = p_hash(i ^ uint(pc.time * 120.0) ^ ps);
                                    PoolParticle tp;
                                    vec3 step_v = vel * pc.dt;
                                    // Place centered along the segment just traveled so ribbons never gap!
                                    tp.pos_age = vec4(pos + step_v * 0.5, 0.0);
                                    // Carry debris direction inside vel so the vertex shader stretches a ribbon.
                                    tp.vel_life = vec4(vel * 0.55 + vec3(0.0, 0.12, 0.0), 0.36 + p_rand(tr_rng) * 0.24);
                                    uint tmeta = (ei & 0x3ffu) | (eg << 10u) | (6u << 16u) | ((tr_rng & 0xfffu) << 20u);
                                    tp.misc = vec4(gp.misc.x * 2.1, p_rand(tr_rng) * 6.28, (p_rand(tr_rng) - 0.5) * 0.4, uintBitsToFloat(tmeta));
                                    pc.parts.v[ts] = tp;
                                }}
                            }}
                        }}
                    }}

                    // Depth-buffer collision.
                    uint depth_tex = floatBitsToUint(pc.cam.v.cam_up_tex.w);
                    if (((row.flip_cfg.w & 2u) != 0u || mode == 13u) && depth_tex != 0u && !(mode == 7u && role == 0u)) {{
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
                                            uint srng = p_hash(ps ^ i ^ uint(pc.time * 1000.0));
                                            float ang = p_rand(srng) * 6.2831853;
                                            vel = vec3(cos(ang) * 0.45, 0.35 + p_rand(srng) * 0.28, sin(ang) * 0.45);
                                            next_pos = pos + vec3(0.0, 0.02, 0.0);
                                            age = 0.0;
                                            life = 0.14 + p_rand(srng) * 0.07;
                                            gp.misc.x = max(gp.misc.x * 3.0, 0.09);
                                        }} else if (mode == 2u || mode == 3u || (mode == 7u && (role == 1u || role == 2u || role == 5u))) {{
                                            vec3 horiz = vec3(vel.x, 0.0, vel.z);
                                            float hlen = length(horiz);
                                            vec3 out_h = hlen > 0.01 ? horiz / hlen : p_rand_dir(ps);
                                            out_h.y = 0.0;
                                            vel = out_h * max(hlen * 1.10, abs(vel.y) * 0.42) + vec3(0.0, max(vel.y * 0.06, 0.08), 0.0);
                                            next_pos = pos + vec3(0.0, 0.04, 0.0);
                                        }} else {{
                                            vel = reflect(vel, n) * (mode == 13u ? 0.42 : row.dir_bounce.w);
                                            vel *= max(1.0 - row.spin_fric.z * 0.4, 0.0);
                                            next_pos = pos + n * 0.03;
                                        }}
                                    }}
                                }}
                            }}
                        }}
                    }}

                    // Splat volumetric puffs into shared 32x16x32 cloud density & glow grids.
                    if (mode == 2u || mode == 3u || (mode == 7u && (role <= 2u || role == 5u))) {{
                        int ci = p_cloud_idx(next_pos, pc.cam.v.cloud_origin);
                        if (ci >= 0) {{
                            float dens_w = (mode == 7u && role == 0u) ? 0.0 : clamp(gp.misc.x * 0.65 * (1.0 - t_norm * 0.45), 0.05, 3.2);
                            if (dens_w > 0.01) atomicAdd(pc.cloud_dens.v[ci], uint(dens_w * 100.0));
                            float heat_w = 0.0;
                            if (mode == 7u && role == 0u) heat_w = 9.0 * (1.0 - t_norm);
                            else if (mode == 7u && role == 1u && age < 0.72) heat_w = 3.2 * pow(max(1.0 - age / 0.72, 0.0), 1.6);
                            if (heat_w > 0.01) atomicAdd(pc.cloud_glow.v[ci], uint(heat_w * 100.0));
                        }}
                    }} else if (mode == 1u && role == 0u) {{
                        int ci = p_cloud_idx(next_pos, pc.cam.v.cloud_origin);
                        if (ci >= 0) atomicAdd(pc.cloud_glow.v[ci], uint(clamp((1.0 - t_norm) * 75.0, 4.0, 75.0)));
                    }}

                    gp.pos_age = vec4(next_pos, age);
                    gp.vel_life = vec4(vel, life);
                    gp.misc.y += gp.misc.z * pc.dt;
                    pc.parts.v[i] = gp;
                    float dist = length(next_pos - pc.cam.v.cam_pos_thick.xyz);
                    slice = p_depth_slice(dist);
                    atomicAdd(wg_hist[slice], 1u);

                    // Dynamic lights: explosion follows fireball brightness (peak 0..0.05s, cracks to 0.85s).
                    // Fire flickers with the exact same continuous turbulence noise field!
                    bool exp_light = (mode == 7u && role == 1u && (ps & 15u) == 0u && age < 0.90);
                    bool flash_light = (mode == 7u && role == 0u);
                    bool chance_light = row.light_cfg.x > 0.0 && mode != 7u && !(mode == 1u && role != 0u)
                        && (p_hash(ps ^ ei) & 0xffu) < uint(row.light_cfg.x * 255.0);
                    if (flash_light || exp_light || chance_light) {{
                        uint li = pc.scene_lights + atomicAdd(pc.hist.v[32u], 1u);
                        if (li < 64u) {{
                            float fade = 1.0;
                            vec3 lcol = row.tint.rgb;
                            float rad = row.light_cfg.y;
                            if (flash_light) {{
                                fade = pow(max(1.0 - t_norm, 0.0), 2.5) * 6.5;
                                lcol = vec3(1.0, 0.92, 0.72);
                                rad *= 2.2;
                            }} else if (exp_light) {{
                                float flick = 0.82 + 0.18 * p_noise(vec3(pc.time * 14.0, float(ei), float(ps)));
                                fade = pow(max(1.0 - age / 0.90, 0.0), 2.1) * 2.4 * flick;
                                lcol = mix(vec3(1.0, 0.36, 0.06), vec3(1.0, 0.76, 0.32), max(1.0 - age / 0.35, 0.0));
                                rad *= 1.45;
                            }} else if (mode == 1u) {{
                                float flick = 0.62
                                    + 0.24 * p_noise(vec3(pc.time * 5.2, float(ei) * 1.7, 0.0))
                                    + 0.14 * p_noise(vec3(pc.time * 13.0, 2.3, float(ei)));
                                fade = sin(clamp(t_norm, 0.0, 1.0) * 3.1415926) * clamp(flick, 0.28, 1.15);
                                lcol = vec3(1.0, 0.56, 0.14);
                            }} else {{
                                fade = sin(clamp(t_norm, 0.0, 1.0) * 3.1415926);
                            }}
                            pc.lights.v[li].pos_radius = vec4(next_pos, rad);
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
