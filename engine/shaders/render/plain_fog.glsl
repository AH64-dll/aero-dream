// Air in front of what is seen, thinner with height. Matches fog.glsl, without shadows in it.
vec3 plain_fog(Lit l, vec3 c, float height, vec3 way, float far) {
    if (l.fog <= 0.0) return c;
    float sum = l.fog * far;
    if (l.fog_thins > 0.0) {
        float a = max(l.eye.y, 0.0) * l.fog_thins, b = max(height, 0.0) * l.fog_thins, off = b - a;
        // The mean thickness between two heights.
        sum *= abs(off) < 0.01 ? exp(-0.5 * (a + b)) : (exp(-a) - exp(-b)) / off;
    }
    float s = max(dot(way, l.sun), 0.0);
    s *= s;
    return mix(l.fog_own + l.fog_sun * (0.3 + 1.7 * s * s), c, exp(-sum));
}
