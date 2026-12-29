// Stars, the Milky Way and the moon, for eyes and still water. Needs frame.glsl.

uint night_stir(uvec3 v) {
    uint h = v.x * 73856093u ^ v.y * 19349663u ^ v.z * 83492791u;
    h = (h ^ h >> 15) * 2246822519u;
    h = (h ^ h >> 13) * 3266489917u;
    return h ^ h >> 16;
}
float night_lump(vec2 p, uint seed) {
    ivec2 c = ivec2(floor(p));
    vec2 t = p - vec2(c);
    t = t * t * (3.0 - 2.0 * t);
    float all[4];
    for (int i = 0; i < 4; i++) all[i] = float(night_stir(uvec3(c + ivec2(i & 1, i >> 1) + 4096, seed)) & 0xffffu) / 65535.0;
    return mix(mix(all[0], all[1], t.x), mix(all[2], all[3], t.x), t.y);
}
float night_lumps(vec2 p, uint seed) {
    float sum = 0.0;
    for (uint i = 0u; i < 5u; i++) sum += night_lump(p * exp2(float(i)), seed + i) * exp2(-float(i) - 1.0);
    return sum / 0.96875;
}

// One star at most in each cell of a cube's side. A star is a point, so it is as large as a pixel, whatever a pixel is.
vec3 night_stars(vec3 way, float cells, float share, float pixel, float now, uint seed) {
    vec3 far = abs(way);
    uint side = far.x > far.y && far.x > far.z ? 0u : far.y > far.z ? 1u : 2u;
    float along = way[side];
    vec2 flat_ = (side == 0u ? way.yz : side == 1u ? way.zx : way.xy) / abs(along);
    vec2 where = (flat_ + 1.0) * 0.5 * cells;
    uvec2 cell = uvec2(where);
    uint h = night_stir(uvec3(cell, seed + side * 2u + (along < 0.0 ? 1u : 0u)));
    // Cells near the edges of a side look smaller, so fewer of them have one.
    float straight = abs(along);
    if (float(h & 1023u) / 1024.0 > share * straight * straight * straight) return vec3(0);
    vec2 middle = 0.2 + 0.6 * vec2(h >> 10 & 255u, h >> 18 & 255u) / 255.0;
    // Radians from its middle. The cube's sides are drawn out towards their edges.
    float off = length(where - floor(where) - middle) * 2.0 / cells * abs(along);
    float own = float(night_stir(uvec3(h, 1u, 2u)) & 0xffffu) / 65535.0, wide = pixel * 0.75;
    float bright = 0.012 + 0.05 * own * own * own + 0.7 * pow(own, 30.0);
    bright *= 1.0 + 0.25 * sin(now * (3.0 + 4.0 * own) + own * 900.0);
    vec3 color = mix(vec3(1.0, 0.80, 0.62), vec3(0.72, 0.84, 1.0), smoothstep(0.1, 0.7, fract(own * 57.0)));
    return color * (bright * exp(-off * off / (wide * wide)));
}

// `open` is how much gets through the clouds, and `pixel` how many radians a pixel is wide.
vec3 night_look(Frame f, vec3 way, float open, float pixel) {
    if (f.night <= 0.0 || way.y <= -0.01) return vec3(0);
    // Only half as large as this in truth, but nobody remembers it so small.
    const float MOON = 0.0155;
    vec3 a = normalize(cross(vec3(0, 1, 0), f.sun)), b = cross(f.sun, a);
    vec2 on = vec2(dot(way, a), dot(way, b)) / MOON;
    float from = dot(way, f.sun) > 0.0 ? length(on) : 1e3, edge = pixel / MOON;
    float disc = 1.0 - smoothstep(1.0 - edge, 1.0 + edge, from);
    vec3 result = vec3(0);
    if (disc < 1.0) {
        result += night_stars(way, 60.0, 0.36, pixel, f.leaf_time, 11u) + 0.3 * night_stars(way, 150.0, 0.22, pixel, f.leaf_time, 23u);
        // The Milky Way: a band with dark lanes of dust along its middle.
        const vec3 POLE = vec3(0.5345, 0.4454, 0.7183);
        float across = dot(way, POLE);
        if (abs(across) < 0.6) {
            vec3 u = normalize(cross(POLE, vec3(0, 1, 0))), w = cross(POLE, u);
            // Around the band without a seam: its circle as a line would have one.
            vec2 where = vec2(dot(way, u), dot(way, w)) * 3.0 + across * vec2(4.0, -3.0);
            float cloud = night_lumps(where, 31u), dust = night_lumps(where * 1.7 + 9.0, 47u);
            float band = exp(-across * across * 26.0) * (0.35 + 1.3 * smoothstep(0.35, 0.75, cloud));
            band *= 1.0 - 0.75 * exp(-across * across * 220.0) * smoothstep(0.42, 0.62, dust);
            result += mix(vec3(0.55, 0.68, 1.0), vec3(1.0, 0.86, 0.72), exp(-across * across * 90.0) * 0.7) * band * 0.011;
        }
        // The lower, the more air takes of them.
        result *= smoothstep(-0.01, 0.35, way.y) * f.night * f.night;
    }
    if (disc > 0.0) {
        // Dark plains, and rays of bright dust around a few holes.
        float seas = smoothstep(0.40, 0.62, night_lumps(on * 1.3 + 3.0, 71u)), fine = night_lumps(on * 6.0 + 8.0, 83u);
        float ray = exp(-dot(on - vec2(0.15, -0.62), on - vec2(0.15, -0.62)) * 14.0);
        float bright = mix(1.0, 0.50, seas) * (0.82 + 0.36 * fine) + 0.35 * ray;
        result = mix(result, vec3(1.0, 0.955, 0.87) * bright * 0.13 * f.night, disc);
    }
    return result * open;
}
