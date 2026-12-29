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
    uint ripples_tex;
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

// Matches `WIDE` and `SIDE` in crates/aero-render/src/water.rs: metres that the square of small waves covers, and its pixels.
const float RIPPLES_WIDE = 24.0, RIPPLES_SIDE = 512.0;

// That square at `p`, whose pixels are smoothed over near by. In a straight line from one to the next they would show in mirrors.
vec3 water_ripple_square(Water w, vec2 p, float px_size) {
    vec2 uv = p / RIPPLES_WIDE;
    float level = log2(px_size * RIPPLES_SIDE / RIPPLES_WIDE) + 0.5;
    vec3 far = level > -1.0 ? look_level(w.ripples_tex, SMOOTH_REPEAT, uv, max(level, 0.0)).rgb : vec3(0);
    if (level >= 0.0) return far;
    vec2 at = uv * RIPPLES_SIDE - 0.5, low = floor(at), f = at - low, g = 1.0 - f;
    vec2 a = g * g * g / 6.0, b = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0, d = f * f * f / 6.0, c = 1.0 - a - b - d;
    vec2 first = (low - 0.5 + b / (a + b)) / RIPPLES_SIDE, next = (low + 1.5 + d / (c + d)) / RIPPLES_SIDE, ab = a + b, cd = c + d;
    vec3 near = look_level(w.ripples_tex, SMOOTH_REPEAT, first, 0.0).rgb * (ab.x * ab.y)
        + look_level(w.ripples_tex, SMOOTH_REPEAT, vec2(next.x, first.y), 0.0).rgb * (cd.x * ab.y)
        + look_level(w.ripples_tex, SMOOTH_REPEAT, vec2(first.x, next.y), 0.0).rgb * (ab.x * cd.y)
        + look_level(w.ripples_tex, SMOOTH_REPEAT, next, 0.0).rgb * (cd.x * cd.y);
    // What smoothing takes away isn't rough: the eye sees each of these waves.
    near.z = dot(near.xy, near.xy);
    return mix(near, far, clamp(level + 1.0, 0.0, 1.0));
}

// Slope of the small waves that the grid is too coarse for. Two squares of another size, turned to each other, never repeat together.
// Waves smaller than a pixel aren't drawn: `lost` is the square of the slopes that they would have had.
vec2 water_ripples_once(Water w, vec2 p, float px_size, out float lost) {
    // No crest is straight for long.
    p += (vec2(water_noise(p * 0.13), water_noise(p * 0.13 + 31.7)) - 0.5) * 1.2;
    const float size = 1.618, c = 0.866, s = 0.5;
    vec3 one = water_ripple_square(w, p, px_size);
    vec3 two = water_ripple_square(w, vec2(c * p.x + s * p.y, c * p.y - s * p.x) * size + 7.3, px_size * size);
    lost = 0.5 * (max(one.z - dot(one.xy, one.xy), 0.0) + max(two.z - dot(two.xy, two.xy), 0.0));
    return 0.7071 * (one.xy + vec2(c * two.x - s * two.y, c * two.y + s * two.x));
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

// How rough the small waves are at a place where the water is `depth` metres deep.
float water_rough(Water w, vec2 xz, vec2 local, float depth, float rise) {
    float strength = clamp(0.3 + 0.3 * length(local + w.flow.xz) + 0.12 * length(w.wind) + 0.6 * w.wave_amp + 0.4 * abs(rise), 0.3, 1.8);
    // Wind doesn't touch it everywhere at once: gusts leave dark, rough patches and calm ones between them.
    strength *= mix(0.55, 1.2, smoothstep(0.25, 0.75, water_noise(xz * 0.045 - w.wind * (w.time * 0.03))));
    // Shallow water has only small ones.
    return strength * (smoothstep(0.0, 0.25, depth) * 0.8 + 0.2);
}

// Metres to the side that the sun's light goes for each metre down under water, against its way.
vec2 water_slant(vec3 sun) {
    vec2 bent = sun.xz / 1.33;
    return bent / sqrt(1.0 - dot(bent, bent));
}

// The net of postcards: round meshes with thin bright lines between them, brighter knots where those meet, and no two alike. It
// is 0 on average. Farther down it is softer.
float water_net(vec2 at, float time, float deep, float px_size) {
    const float many = 2.7;
    vec2 p = at * many;
    // Meshes are drawn out here and squeezed there, and lines are bright only for a part of their way.
    p += 1.3 * (vec2(water_noise(p * 0.55 + vec2(time * 0.75, 0)), water_noise(p * 0.55 + vec2(31.7, -time * 0.66))) - 0.5);
    vec3 d = water_nearest(p, time * 4.2);
    float some = water_noise(p * 0.55 + vec2(time * 0.7, 11.0 - time * 0.5)), wide = 0.03 + 0.035 * some + 0.014 * min(deep, 4.0) + px_size * many * 0.7;
    float line = (d.y - d.x) / wide, knot = (d.z - d.x) / (wide * 2.4);
    return (2.6 / (1.0 + line * line) + 0.8 / (1.0 + 0.30 * line) + 1.6 / (1.0 + knot * knot)) * (0.08 + 1.75 * some * some * (1.6 - 0.6 * some)) * min(0.075 / wide, 1.0) - 0.48;
}

// How much light the true waves gather, see below.
float water_caustics_true(Water w, vec2 from, vec2 local, vec2 slope, vec2 curve, float across, float pull, float e, float soft, float fine, float rough, float swell) {
    vec2 s[4], p = from;
    float lost;
    for (int i = 0; i < 4; i++) {
        vec2 at = p + (i == 2 ? vec2(e, 0) : i == 3 ? vec2(0, e) : vec2(0)), g;
        water_swell(w, at, g);
        s[i] = water_ripples(w, at, local, fine, lost) * rough + g * swell;
        if (i == 0) p = from - pull * (s[0] + slope);
    }
    vec2 x = (s[2] - s[1]) / e + vec2(curve.x, across), y = (s[3] - s[1]) / e + vec2(across, curve.y);
    float shared = abs((1.0 + pull * x.x) * (1.0 + pull * y.y) - pull * pull * x.y * y.x);
    return clamp((1.0 + soft) / (shared + soft) - 1.0, -0.75, 5.0) * min(w.net, 1.0);
}

// How much more sunlight than under a flat surface waves gather on the ground, or less below 0. Light that came in at `from` would
// get there if the surface were flat, `deep` metres below it. A slope sends light aside by a quarter of itself for each metre.
// So this looks for the place whose light really gets here, and for how much of the surface shares the same ground there: crests
// are lenses, and draw the net of bright lines. Rings and wakes do that as the wind's waves do.
float water_caustics(Water w, vec2 from, vec2 drift, float deep, float px_size) {
    vec2 uv = water_uv(w, from), one = 1.0 / vec2(w.size);
    float h[9];
    for (int i = 0; i < 9; i++) h[i] = look_level(w.height_tex, SMOOTH_CLAMP, uv + one * (vec2(i % 3, i / 3) - 1.0), 0.0).r;
    vec4 here = look_level(w.height_tex, SMOOTH_CLAMP, uv, 0.0);
    float cell = max(w.cell, 1e-3), across = (h[8] - h[6] - h[2] + h[0]) / (4.0 * cell * cell);
    vec2 slope = vec2(h[5] - h[3], h[7] - h[1]) / (2.0 * cell);
    vec2 curve = vec2(h[5] + h[3] - 2.0 * h[4], h[7] + h[1] - 2.0 * h[4]) / (cell * cell);
    vec2 local = drift - w.flow.xz;
    float rough = water_rough(w, from, local, here.g, here.a), swell = smoothstep(0.0, 0.18, here.g);
    // Farther down the light of many places mixes. The small waves here are flatter than real ones, whose crests are sharp, so they
    // draw as much light together as if it were twice as deep.
    float pull = 0.5 * deep / (1.0 + 0.12 * deep), e = 0.02 + 0.01 * min(deep, 5.0), soft = 0.1 + 0.04 * deep;
    float fine = max(px_size, 0.004 * deep);
    // A net that shall be stronger than in nature is drawn as one, which also takes less time than to find out where light goes.
    float more = max(w.net - 1.0, 0.0);
    if (more > 0.0) {
        vec2 lean, side = (slope + curve * 0.03) * min(deep, 2.0);
        water_swell(w, from, lean);
        float drawn = water_net(from + side + lean * (1.6 * deep), w.time, deep, px_size), rings = clamp(-0.5 * pull * (curve.x + curve.y), -0.4, 1.5);
        drawn = (drawn * (1.0 + rings) + rings * 0.5) * min(0.35 + 0.35 * more, 2.5);
        if (more >= 1.0) return max(drawn, -0.7);
        w.net = 1.0;
        return mix(water_caustics_true(w, from, local, slope, curve, across, pull, e, soft, fine, rough, swell), max(drawn, -0.7), more);
    }
    return water_caustics_true(w, from, local, slope, curve, across, pull, e, soft, fine, rough, swell);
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
    float strength = water_rough(w, xz, local, depth, rise);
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
