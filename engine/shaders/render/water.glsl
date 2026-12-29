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
    float net;
    float glints;
    float mirror;
    float edge;     // where the ground is higher than the surface next to it by more, water falls and nothing is between them. 0: nowhere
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
    if (w.edge > 0.0) {
        vec4 up = textureGather(sampler2D(textures[w.height_tex], samplers[SMOOTH_CLAMP]), uv, 0), deep = textureGather(sampler2D(textures[w.height_tex], samplers[SMOOTH_CLAMP]), uv, 1);
        // Dry cells say nothing.
        bvec4 dry = lessThanEqual(deep, vec4(WATER_FILM));
        vec4 high = mix(up - deep, vec4(-1e6), dry), low = mix(up, vec4(1e6), dry);
        if (max(max(high.x, high.y), max(high.z, high.w)) - min(min(low.x, low.y), min(low.z, low.w)) > w.edge) uv = (floor(uv * vec2(w.size)) + 0.5) / vec2(w.size);
    }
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

// Smooth 2D value noise for lacy foam breakup.
// In whole numbers: rounding may differ between the two sides of a square, and then a seam runs over the water.
float water_hash(ivec2 p) {
    uvec2 q = uvec2(p);
    uint h = q.x * 0x27d4eb2du ^ q.y * 0x165667b1u;
    h = (h ^ (h >> 15)) * 0x85ebca6bu;
    h = (h ^ (h >> 13)) * 0xc2b2ae35u;
    return float((h ^ (h >> 16)) & 0xffffu) / 65535.0;
}

float water_noise(vec2 p) {
    vec2 low = floor(p), f = p - low;
    ivec2 i = ivec2(low);
    f = f * f * (3.0 - 2.0 * f);
    float a = water_hash(i), b = water_hash(i + ivec2(1, 0));
    float c = water_hash(i + ivec2(0, 1)), d = water_hash(i + ivec2(1, 1));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

// Small waves that the grid is too coarse for. Each one drags the next along, which keeps them from looking regular.
// Those smaller than a pixel aren't drawn: `lost` is the square of the slopes that they would have had.
vec2 water_ripples_once(Water w, vec2 p, float px_size, out float lost) {
    vec2 wind = length(w.wind) > 0.1 ? normalize(w.wind) : vec2(0.8, 0.6), slope = vec2(0);
    float k = 1.7, angle = 0.4, high = 0.075;
    lost = 0.0;
    // No crest is straight for long.
    vec2 q = p * 0.19 - wind * (w.time * 0.10);
    p += (vec2(water_noise(q), water_noise(q + 31.7)) - 0.5) * 2.2;
    for (int i = 0; i < 12; i++) {
        vec2 own = vec2(cos(angle), sin(angle));
        // Most go with the wind, and few against it.
        float along = dot(own, wind), steep = high * (along > 0.0 ? 1.0 : 0.45);
        float seen = 1.0 - smoothstep(0.25, 0.9, px_size * k * 0.3);
        lost += steep * steep * 0.3 * (1.0 - seen * seen);
        if (seen > 0.0) {
            float x = dot(own, p) * k - w.time * sqrt(9.81 * k) + float(i) * 1.9;
            // Waves run in groups, half as fast as each of them. The small ones ride on these anyway.
            float group = i < 6 ? smoothstep(0.15, 0.85, water_noise(p * (k * 0.16) - own * (w.time * 0.08 * sqrt(9.81 * k)) + float(i) * 13.7)) * 1.5 + 0.2 : 1.0;
            float d = exp(sin(x) - 1.0) * cos(x) * steep * group;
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

vec2 water_hash2(vec2 p) {
    vec3 q = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}

// How far it is to the nearest three of many points that drift around in their cells.
vec3 water_nearest(vec2 p, float t) {
    vec2 cell = floor(p), f = p - cell;
    vec3 best = vec3(9.0);
    for (int i = 0; i < 9; i++) {
        vec2 o = vec2(i % 3, i / 3) - 1.0, h = water_hash2(cell + o);
        vec2 d = o + 0.5 + 0.4 * sin(t * (0.6 + 0.5 * h.yx) + 6.2831853 * h) - f;
        float far = dot(d, d);
        if (far < best.x) best = vec3(far, best.xy); else if (far < best.y) best.yz = vec2(far, best.y); else best.z = min(best.z, far);
    }
    return sqrt(best);
}

// White water as a lace of bubbles: near 1 on its threads, and 0 in the holes, which are of many sizes.
float water_lace(vec2 p, float t) {
    p += 0.35 * vec2(water_noise(p * 1.3 + 7.0), water_noise(p * 1.3 + 23.0));
    vec3 wide = water_nearest(p * 2.9, t * 0.7), fine = water_nearest(p * 7.9 + 11.0, t);
    float thread = max(1.0 - (wide.y - wide.x) * 2.6, 0.75 * (1.0 - (fine.y - fine.x) * 2.2));
    return clamp(thread, 0.0, 1.0) * 0.66 + water_noise(p * 3.1) * 0.2 + water_noise(p * 13.0) * 0.14;
}

float water_foam_pattern(vec2 xz, vec2 drift, float t) {
    float period = 3.5, p0 = fract(t / period), p1 = fract(p0 + 0.5);
    float n = water_lace(xz - drift * (p0 * period), t);
    if (dot(drift, drift) < 1e-4) return n;
    return mix(n, water_lace(xz - drift * (p1 * period), t), abs(2.0 * p0 - 1.0));
}

// Sunlight that waves gather on the ground: a net of thin curved lines, bright knots where they meet, and dark meshes.
// 1 is as bright as without water, on average.
float water_caustic_net(vec2 p, float t, float soft) {
    p += 0.22 * vec2(sin(p.y * 1.9 + t * 0.7) + sin(p.y * 4.3 - t * 0.9) * 0.35, sin(p.x * 2.1 - t * 0.6) + sin(p.x * 3.9 + t * 0.8) * 0.35);
    vec3 d = water_nearest(p, t);
    // No line is as bright all along: the waves that make it are gone a moment later.
    float some = 0.5 + 0.5 * sin(p.x * 1.7 + t * 0.55 + 1.6 * sin(p.y * 1.3 - t * 0.4)) * sin(p.y * 1.9 - t * 0.7 + 1.4 * sin(p.x * 1.1 + t * 0.3));
    some *= some * (3.0 - 2.0 * some);
    float line = d.y - d.x, knot = d.z - d.x, wide = 0.035 + 0.05 * some + 0.12 * soft;
    return 0.68 + (0.17 / (line / wide + 0.22) + 0.10 / (knot / wide + 0.3)) * mix(0.18 + 1.35 * some, 0.55, soft);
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
    // Deeper down the meshes are wider and softer.
    float soft = clamp(sub_depth / 5.0, 0.0, 1.0), size = mix(2.5, 1.1, soft);
    float net = water_caustic_net((c_xz - drift * (p0 * period)) * size, t, soft);
    if (dot(drift, drift) > 1e-4) net = mix(net, water_caustic_net((c_xz - drift * (p1 * period)) * size, t, soft), blend);
    return max((net - 1.0) * (1.0 + max(wave_lens, 0.0)) + wave_lens * 0.55, -0.75) * w.net;
}

// Small mirrors on the waves that face the sun for a moment. As large in the picture near by as far away.
float water_glints(Water w, vec2 xz, vec3 n, vec3 v, vec3 sun, float px_size) {
    float toward = max(dot(reflect(-v, n), sun), 0.0), near = max(dot(reflect(-v, vec3(0, 1, 0)), sun), 0.0);
    float many = 0.015 + 0.5 * pow(near, 6.0) + 0.6 * pow(toward, 24.0);
    float size = exp2(ceil(log2(max(px_size * 9.0, 0.03)))), sum = 0.0;
    for (int i = 0; i < 2; i++) {
        vec2 p = xz / (size * (i == 0 ? 1.0 : 1.9)) + float(i) * 7.7, cell = floor(p), h = water_hash2(cell);
        vec2 off = p - cell - (0.3 + 0.4 * h);
        float flash = pow(max(sin(w.time * (2.0 + 4.0 * h.x) + 40.0 * h.y), 0.0), 6.0);
        float lives = step(water_hash(ivec2(cell) + 3), many);
        sum += lives * flash * smoothstep(0.16, 0.04, length(off));
    }
    return sum;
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
    // Wind doesn't touch it everywhere at once: gusts leave dark, rough patches and calm ones between them.
    strength *= mix(0.55, 1.2, smoothstep(0.25, 0.75, water_noise(xz * 0.045 - w.wind.xy * (w.time * 0.03))));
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
