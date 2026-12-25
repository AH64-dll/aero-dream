// Noise that is the same in each run.
float bits(ivec3 c, uint n) {
    uint h = uint(c.x) * 73856093u ^ uint(c.y) * 19349663u ^ uint(c.z) * 83492791u ^ n * 2654435761u;
    h ^= h >> 15; h *= 0x2c1b3c6du; h ^= h >> 12;
    return float(h & 0xffffu) / 65535.0;
}
// Smooth noise, so that sources aren't round.
float lumps(vec3 p, uint n) {
    ivec3 i = ivec3(floor(p));
    vec3 t = fract(p);
    t = t * t * (3.0 - 2.0 * t);
    float sum = 0.0;
    for (int j = 0; j < 8; j++) {
        ivec3 e = ivec3(j & 1, (j >> 1) & 1, j >> 2);
        vec3 w = mix(1.0 - t, t, vec3(e));
        sum += bits(i + e, n) * w.x * w.y * w.z;
    }
    return sum;
}
