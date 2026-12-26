// The air around a round ground, and what it takes from light.
// Brighter than real air beside sunlit things, as pictures show it and eyes remember it.
const float SKY_SHINE = 2.3;
const float GROUND = 6360e3, TOP = 6460e3;
const vec3 RAYLEIGH = vec3(5.802e-6, 13.558e-6, 33.1e-6);
const float MIE = 3.996e-6, MIE_LOST = 4.44e-6;
const vec3 OZONE = vec3(0.65e-6, 1.881e-6, 0.085e-6);

float leaves(vec3 from, vec3 way, float radius) {
    float b = dot(from, way), c = dot(from, from) - radius * radius;
    float d = b * b - c;
    return d < 0.0 ? -1.0 : -b + sqrt(d);
}
bool meets_ground(vec3 from, vec3 way) {
    float b = dot(from, way), d = b * b - dot(from, from) + GROUND * GROUND;
    return b < 0.0 && d > 0.0;
}
vec3 thickness(float height) {
    float ozone = max(0.0, 1.0 - abs(height - 25e3) / 15e3);
    return vec3(exp(-height / 8e3), exp(-height / 1.2e3), ozone);
}
vec3 lost(vec3 sum) { return exp(-(RAYLEIGH * sum.x + vec3(MIE_LOST) * sum.y + OZONE * sum.z)); }

vec3 to_sun(vec3 from, vec3 sun) {
    if (meets_ground(from, sun)) return vec3(0);
    float far = leaves(from, sun, TOP) / 8.0;
    vec3 sum = vec3(0);
    for (int i = 0; i < 8; i++) sum += thickness(length(from + sun * far * (float(i) + 0.5)) - GROUND) * far;
    return lost(sum);
}
