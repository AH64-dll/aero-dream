// Where clouds are, for those who draw them and for their shadows. Matches skies.rs.
const float CLOUDS_LOW = 1400.0;                        // metres
const float CLOUDS_THICK = 0.035;                       // light lost per metre in the middle of one

struct Clouds {
    vec2 drift;     // metres that the wind has moved them
    float cover;    // of the sky: 0 to 1
    uint noise;     // a volume that repeats
    float towers;   // 1 for single tall ones
};
float cloud_top(Clouds c) { return 3400.0 + 2600.0 * c.towers; }

vec4 cloud_noise(Clouds c, vec3 p) { return textureLod(sampler3D(texture_volumes[c.noise], samplers[SMOOTH_REPEAT]), p, 0.0); }

// Light lost per metre. `at` counts from the sea, with the height in y.
float cloud_at(Clouds c, vec3 at, bool is_fine) {
    float h = (at.y - CLOUDS_LOW) / (cloud_top(c) - CLOUDS_LOW);
    if (h <= 0.0 || h >= 1.0) return 0.0;
    at.xz += c.drift;
    // Some places have many, others none, and where there are many they grow taller.
    float wide = cloud_noise(c, vec3(at.x / 41000.0, 0.31, at.z / 41000.0)).a;
    float leans = 1.1;
    if (c.towers > 0.0) {
        // Each stands alone: where one grows is decided every few kilometres.
        float near = cloud_noise(c, vec3(at.x / 14300.0, 0.77, at.z / 14300.0)).a;
        wide = mix(wide, near * 0.8 + wide * 0.2, c.towers);
        leans = mix(1.1, 2.6, c.towers);
    }
    float local = clamp(c.cover * 1.2 - 0.1 + (wide - 0.5) * leans * min(1.0, 4.0 * c.cover * (1.0 - c.cover) + 0.1), 0.0, 1.0);
    if (local <= 0.0) return 0.0;
    float tall = mix(0.3, 1.0, smoothstep(0.1, 0.8, local * (0.6 + 0.8 * wide)));
    float round_off = smoothstep(0.0, 0.1, h) * (1.0 - smoothstep(tall * 0.35, tall, h));
    vec4 body = cloud_noise(c, vec3(at.x, at.y * (1.0 - 0.45 * c.towers), at.z) / 6100.0);
    float d = body.r * mix(round_off, 1.0, 0.15) + body.g * 0.12 - (1.0 - local) - (1.0 - round_off) * 0.4;
    if (d <= 0.0) return 0.0;
    // Where they cover everything, nothing tears them open.
    float whole = smoothstep(0.65, 0.95, c.cover);
    d = min(d * (1.15 + 0.7 * whole), 1.0);
    if (is_fine) {
        // The wind tears at them, or they would be heaps of balls.
        vec3 torn = at + (body.gar - 0.5) * vec3(900.0, 500.0, 900.0);
        float lumps = cloud_noise(c, torn / 1500.0 + 0.13).b * 0.6 + cloud_noise(c, torn / 410.0).b * 0.4;
        // Wisps below, cauliflower above.
        float bite = mix(1.0 - lumps, lumps, clamp(h * 5.0, 0.0, 1.0)) * mix(0.62, 0.35, whole);
        d = clamp((d - bite) / (1.0 - bite), 0.0, 1.0);
    }
    // Their skin is thin.
    if (is_fine) d *= mix(0.25, 1.0, smoothstep(0.0, 0.3, d));
    return min(d * 2.0, 1.0) * smoothstep(0.0, 0.1, round_off) * CLOUDS_THICK;
}
