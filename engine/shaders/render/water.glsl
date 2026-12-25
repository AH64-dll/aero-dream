// Water regions: heightfield, waves, ripples and caustics. Matches crates/aero-render/src/water.rs. Needs frame.glsl.

struct Water {
    vec2 corner;
    ivec2 size;
    float cell;
    float base_y;
    float low_y;
    float surf_min;
    float surf_max;
    float clear;
    float wave_amp;
    float wave_freq;
    vec3 color;
    float time;
    vec3 flow;
    uint height_tex;
    uint flow_tex;
    uint open;
    vec2 wind;
};
layout(buffer_reference, scalar) readonly buffer Waters { Water at[]; };

const float WATER_FILM = 0.004;

vec2 water_uv(Water w, vec2 xz) {
    return (xz - w.corner) / (vec2(w.size) * w.cell);
}

bool water_inside_xz(Water w, vec2 xz) {
    vec2 far = w.corner + vec2(w.size) * w.cell;
    return all(greaterThanEqual(xz, w.corner)) && all(lessThanEqual(xz, far));
}

// Same 4-wave swell as `SWELL` in `crates/aero-physics/src/water.rs`.
float water_swell(Water w, vec2 xz, out vec2 grad) {
    grad = vec2(0.0);
    if (w.wave_amp <= 0.0) return 0.0;
    const vec4 dirs[4] = vec4[4](
        vec4( 0.83,  0.56, 1.00, 0.45),
        vec4( 0.97, -0.25, 1.37, 0.26),
        vec4( 0.36,  0.93, 1.83, 0.18),
        vec4(-0.55,  0.84, 2.60, 0.11)
    );
    const float phases[4] = float[4](0.0, 1.7, 4.1, 2.9);
    float h = 0.0;
    for (int i = 0; i < 4; i++) {
        vec4 d = dirs[i];
        float fast = w.wave_freq * d.z;
        float k = fast * fast / 9.81;
        float turn = k * dot(d.xy, xz) - fast * w.time + phases[i];
        h += sin(turn) * d.w;
        grad += d.xy * (cos(turn) * d.w * k);
    }
    grad *= w.wave_amp;
    return h * w.wave_amp;
}

// Sampled (surface_height, depth, foam, rise) at a world XZ point.
vec4 water_sample(Water w, vec2 xz) {
    vec2 uv = water_uv(w, xz);
    vec4 s = look_level(w.height_tex, SMOOTH_CLAMP, uv, 0.0);
    vec2 g;
    float swell = water_swell(w, xz, g) * smoothstep(0.0, 0.18, s.y);
    return vec4(w.base_y + s.x + swell, s.y, s.z, s.w);
}

// Ray vs AABB intersection for a water box slab `[low_y, high_y]`.
bool water_box_hit(Water w, float low_y, float high_y, vec3 from, vec3 way, out float near, out float far) {
    vec3 bmin = vec3(w.corner.x, low_y, w.corner.y);
    vec3 bmax = vec3(w.corner.x + float(w.size.x) * w.cell, high_y, w.corner.y + float(w.size.y) * w.cell);
    vec3 inv = 1.0 / mix(way, vec3(1e-6), lessThan(abs(way), vec3(1e-6)));
    vec3 t0 = (bmin - from) * inv, t1 = (bmax - from) * inv;
    vec3 lo = min(t0, t1), hi = max(t0, t1);
    near = max(max(lo.x, lo.y), max(lo.z, 0.0));
    far = min(hi.x, min(hi.y, hi.z));
    return far > near;
}

// Small waves that the grid is too coarse for. Each one drags the next along, which keeps them from looking regular.
// Those smaller than a pixel aren't drawn: `lost` is the square of the slopes that they would have had.
vec2 water_ripples_once(Water w, vec2 p, float px_size, out float lost) {
    vec2 wind = length(w.wind) > 0.1 ? normalize(w.wind) : vec2(0.8, 0.6), slope = vec2(0);
    float k = 1.7, angle = 0.4, high = 0.075;
    lost = 0.0;
    for (int i = 0; i < 12; i++) {
        vec2 own = vec2(cos(angle), sin(angle));
        // Most go with the wind, and few against it.
        float along = dot(own, wind), steep = high * (along > 0.0 ? 1.0 : 0.45);
        float seen = 1.0 - smoothstep(0.25, 0.9, px_size * k * 0.3);
        lost += steep * steep * 0.3 * (1.0 - seen * seen);
        if (seen > 0.0) {
            float x = dot(own, p) * k - w.time * sqrt(9.81 * k) + float(i) * 1.9;
            float d = exp(sin(x) - 1.0) * cos(x) * steep;
            slope += own * (d * seen);
            p -= own * (d * 4.0 / k);
        }
        angle += 2.39996;
        k *= 1.27;
        high *= 0.95;
    }
    return slope * 1.6;
}

// They go with the water. Where its speed differs from place to place they would be stretched, so they start again
// every few seconds, in two layers that hide this.
vec2 water_ripples(Water w, vec2 xz, vec2 local, float px_size, out float lost) {
    const float period = 3.0;
    vec2 p = xz - w.flow.xz * w.time;
    float p0 = fract(w.time / period), p1 = fract(p0 + 0.5);
    vec2 a = water_ripples_once(w, p - local * (p0 * period), px_size, lost);
    if (dot(local, local) < 1e-5) return a;
    return mix(a, water_ripples_once(w, p - local * (p1 * period), px_size, lost), abs(2.0 * p0 - 1.0));
}

// Smooth 2D value noise for lacy foam breakup.
float water_hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float water_noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    float a = water_hash(i), b = water_hash(i + vec2(1, 0));
    float c = water_hash(i + vec2(0, 1)), d = water_hash(i + vec2(1, 1));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

float water_foam_pattern(vec2 xz, vec2 drift, float t) {
    float period = 3.5;
    float p0 = fract(t / period), p1 = fract(p0 + 0.5);
    float blend = abs(2.0 * p0 - 1.0);
    vec2 q0 = xz - drift * (p0 * period);
    vec2 q1 = xz - drift * (p1 * period);
    float n0 = water_noise(q0 * 3.8 + vec2(t * 0.12, -t * 0.09)) * 0.6 + water_noise(q0 * 11.5 - vec2(t * 0.21, t * 0.17)) * 0.4;
    float n1 = water_noise(q1 * 3.8 + vec2(t * 0.12, -t * 0.09)) * 0.6 + water_noise(q1 * 11.5 - vec2(t * 0.21, t * 0.17)) * 0.4;
    return mix(n0, n1, blend);
}

// Animated caustic web on submerged surfaces.
float water_caustic_net(vec2 p, float t) {
    float a = sin(p.x * 2.1 + p.y * 0.9 + t * 1.45) + sin(p.x * 0.75 - p.y * 2.35 - t * 1.15);
    float b = sin(p.x * 1.65 - p.y * 1.75 + t * 1.75 + 0.55 * a) + sin(-p.x * 2.4 - p.y * 0.65 + t * 1.3);
    float ridge = 1.0 - clamp(abs(a + b) * 0.26, 0.0, 1.0);
    return pow(ridge, 5.0);
}

float water_caustics(Water w, vec2 c_xz, vec2 drift, float sub_depth, float t) {
    vec2 uv = water_uv(w, c_xz);
    vec2 step_uv = 1.0 / vec2(w.size);
    float hc = look_level(w.height_tex, SMOOTH_CLAMP, uv, 0.0).r;
    float hl = look_level(w.height_tex, SMOOTH_CLAMP, uv - vec2(step_uv.x, 0.0), 0.0).r;
    float hr = look_level(w.height_tex, SMOOTH_CLAMP, uv + vec2(step_uv.x, 0.0), 0.0).r;
    float hd = look_level(w.height_tex, SMOOTH_CLAMP, uv - vec2(0.0, step_uv.y), 0.0).r;
    float hu = look_level(w.height_tex, SMOOTH_CLAMP, uv + vec2(0.0, step_uv.y), 0.0).r;
    // Convex crests in the simulated grid focus sunlight onto the pool floor.
    float lap = (hl + hr + hd + hu - 4.0 * hc) / max(w.cell * w.cell, 1e-4);
    float wave_lens = clamp(-lap * min(sub_depth, 3.0) * 0.35, -0.35, 1.8);
    float period = 4.0;
    float p0 = fract(t / period), p1 = fract(p0 + 0.5);
    float blend = abs(2.0 * p0 - 1.0);
    vec2 q0 = c_xz - drift * (p0 * period);
    vec2 q1 = c_xz - drift * (p1 * period);
    float c0 = water_caustic_net(q0 * 1.55, t) * 0.65 + water_caustic_net(q0 * 2.85 + vec2(1.7, -2.3), t * 1.25) * 0.45;
    float c1 = water_caustic_net(q1 * 1.55, t) * 0.65 + water_caustic_net(q1 * 2.85 + vec2(1.7, -2.3), t * 1.25) * 0.45;
    float net = mix(c0, c1, blend);
    return max(net * (1.1 + max(wave_lens, 0.0)) + max(wave_lens, 0.0) * 0.55, 0.0);
}

// Normal of the water surface at world `xz`, combining grid waves, swell and fine ripples.
vec3 water_normal(Water w, vec2 xz, vec2 local, float rise, float px_size, out float lost) {
    vec2 uv = water_uv(w, xz);
    vec2 duv = 1.0 / vec2(w.size);
    float hl = look_level(w.height_tex, SMOOTH_CLAMP, uv - vec2(duv.x, 0.0), 0.0).r;
    float hr = look_level(w.height_tex, SMOOTH_CLAMP, uv + vec2(duv.x, 0.0), 0.0).r;
    float hd = look_level(w.height_tex, SMOOTH_CLAMP, uv - vec2(0.0, duv.y), 0.0).r;
    float hu = look_level(w.height_tex, SMOOTH_CLAMP, uv + vec2(0.0, duv.y), 0.0).r;
    vec2 sim_grad = vec2(hr - hl, hu - hd) / max(2.0 * w.cell, 1e-4);
    float depth = look_level(w.height_tex, SMOOTH_CLAMP, uv, 0.0).g;
    vec2 swell_grad;
    water_swell(w, xz, swell_grad);
    swell_grad *= smoothstep(0.0, 0.18, depth);
    float wind_speed = length(w.wind);
    float strength = clamp(0.3 + 0.3 * length(local + w.flow.xz) + 0.12 * wind_speed + 0.6 * w.wave_amp + 0.4 * abs(rise), 0.3, 1.8);
    // Shallow water has only small ones.
    strength *= smoothstep(0.0, 0.25, depth) * 0.8 + 0.2;
    vec2 rip_grad = water_ripples(w, xz, local, px_size, lost) * strength;
    lost *= strength * strength;
    vec2 total = clamp(sim_grad + swell_grad + rip_grad, vec2(-2.2), vec2(2.2));
    return normalize(vec3(-total.x, 1.0, -total.y));
}

// Optical extinction (per metre) and deep scattering albedo from a water's colour and visibility.
vec3 water_absorb(Water w) {
    float peak = max(max(w.color.r, w.color.g), max(w.color.b, 1e-4));
    vec3 ratio = clamp(w.color / peak, vec3(0.05), vec3(1.0));
    return (2.1 - 1.35 * ratio) / max(w.clear, 0.05);
}
