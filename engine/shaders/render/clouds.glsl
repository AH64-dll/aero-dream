// Where clouds are, for those who draw them and for their shadows. Matches skies.rs.
const float CLOUDS_LOW = 1400.0, CLOUDS_HIGH = 3400.0;  // metres
const float CLOUDS_THICK = 0.035;                       // light lost per metre in the middle of one

struct Clouds {
    vec2 drift;     // metres that the wind has moved them
    float cover;    // of the sky: 0 to 1
    uint noise;     // a volume that repeats
};

vec4 cloud_noise(Clouds c, vec3 p) { return textureLod(sampler3D(texture_volumes[c.noise], samplers[SMOOTH_REPEAT]), p, 0.0); }

// Light lost per metre. `at` counts from the sea, with the height in y.
float cloud_at(Clouds c, vec3 at, bool is_fine) {
    float h = (at.y - CLOUDS_LOW) / (CLOUDS_HIGH - CLOUDS_LOW);
    if (h <= 0.0 || h >= 1.0) return 0.0;
    at.xz += c.drift;
    // Some places have many, others none, and where there are many they grow taller.
    float wide = cloud_noise(c, vec3(at.x / 41000.0, 0.31, at.z / 41000.0)).a;
    float local = clamp(c.cover * 1.2 - 0.1 + (wide - 0.5) * 1.1 * min(1.0, 4.0 * c.cover * (1.0 - c.cover) + 0.1), 0.0, 1.0);
    if (local <= 0.0) return 0.0;
    float tall = mix(0.3, 1.0, smoothstep(0.1, 0.8, local * (0.6 + 0.8 * wide)));
    float round_off = smoothstep(0.0, 0.1, h) * (1.0 - smoothstep(tall * 0.35, tall, h));
    vec4 body = cloud_noise(c, at / 6100.0);
    float d = body.r * mix(round_off, 1.0, 0.15) + body.g * 0.12 - (1.0 - local) - (1.0 - round_off) * 0.4;
    if (d <= 0.0) return 0.0;
    d = min(d * 1.7, 1.0);
    if (is_fine) {
        float lumps = cloud_noise(c, at / 1130.0 + 0.13).b * 0.65 + cloud_noise(c, at / 390.0).b * 0.35;
        // Wisps below, cauliflower above.
        float bite = mix(1.0 - lumps, lumps, clamp(h * 5.0, 0.0, 1.0)) * 0.6;
        d = clamp((d - bite) / (1.0 - bite), 0.0, 1.0);
    }
    return min(d * 2.0, 1.0) * smoothstep(0.0, 0.1, round_off) * CLOUDS_THICK;
}
