#version 460
// Light that air scatters towards us, for every direction, in one small image.
#include "render/frame.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint to; uvec2 size; } push;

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

// Counted in whole numbers: a sine's last digits, and so the clouds, differ from one graphics chip to another.
float lot(ivec2 at) {
    uint h = uint(at.x) * 0x8da6b343u ^ uint(at.y) * 0xd8163841u;
    h = (h ^ (h >> 15)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12)) * 0x297a2d39u;
    return float((h ^ (h >> 15)) >> 8) / 16777216.0;
}
float noise2(vec2 p) {
    vec2 i = floor(p), t = fract(p);
    t = t * t * (3.0 - 2.0 * t);
    ivec2 c = ivec2(i);
    vec4 n = vec4(lot(c), lot(c + ivec2(1, 0)), lot(c + ivec2(0, 1)), lot(c + 1));
    return mix(mix(n.x, n.y, t.x), mix(n.z, n.w, t.x), t.y);
}
float cloud(vec2 p) {
    float sum = 0.0, part = 0.5;
    for (int i = 0; i < 6; i++) {
        sum += part * noise2(p);
        p = p * 2.07 + vec2(17.3, 9.1);
        part *= 0.5;
    }
    return sum;
}

void main() {
    Frame f = push.frame;
    uvec2 p = gl_GlobalInvocationID.xy;
    if (any(greaterThanEqual(p, push.size))) return;
    vec3 way = sky_direction((vec2(p) + 0.5) / vec2(push.size));
    vec3 from = vec3(0, GROUND + 200.0, 0);
    vec3 look = way;
    // Below the horizon it is the ground's light, which fills shadows from below.
    bool below = way.y < 0.0;
    if (below) look = normalize(vec3(way.x, 0.002, way.z));
    float far = leaves(from, look, TOP);
    float angle = dot(look, f.sun);
    float rayleigh = 3.0 / (16.0 * PI) * (1.0 + angle * angle);
    const float g = 0.8;
    float mie = 3.0 / (8.0 * PI) * (1.0 - g * g) * (1.0 + angle * angle) / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * angle, 1.5));
    vec3 sum = vec3(0), sky = vec3(0);
    float last = 0.0;
    const int STEPS = 24;
    for (int i = 0; i < STEPS; i++) {
        float next = far * pow(float(i + 1) / float(STEPS), 2.0);
        float mid = (last + next) * 0.5, wide = next - last;
        last = next;
        vec3 at = from + look * mid;
        vec3 dense = thickness(length(at) - GROUND);
        vec3 through = lost(sum + dense * wide * 0.5);
        sum += dense * wide;
        vec3 sun = to_sun(at, f.sun);
        // Light that was scattered more than once comes from everywhere.
        vec3 again = (RAYLEIGH * dense.x + MIE * dense.y) * 0.035 * smoothstep(-0.15, 0.25, f.sun.y);
        sky += through * wide * (sun * (RAYLEIGH * dense.x * rayleigh + MIE * dense.y * mie) + again);
    }
    vec3 color = sky * f.sun_color;
    // Night isn't black.
    color += vec3(0.0006, 0.0009, 0.0018) * 40.0;
    if (!below && f.clouds > 0.0) {
        vec2 at = look.xz / (look.y + 0.12) * 1.6 + f.time * 0.004;
        float cover = 1.0 - f.clouds;
        float thick = smoothstep(cover * 0.75 + 0.02, cover * 0.75 + 0.34, cloud(at));
        float lit = smoothstep(cover * 0.75, cover * 0.75 + 0.6, cloud(at + f.sun.xz * 0.12));
        vec3 sun = to_sun(from + vec3(0, 2000, 0), f.sun) * f.sun_color;
        vec3 body = sun * (0.075 * (1.0 - 0.6 * lit) + 0.12 * pow(max(angle, 0.0), 12.0) * (1.0 - thick)) + color * 0.6;
        color = mix(color, body, thick * smoothstep(0.0, 0.12, look.y) * 0.92);
    }
    if (below) {
        vec3 ground = vec3(0.16, 0.15, 0.13);
        vec3 sun = to_sun(from, f.sun) * f.sun_color * max(f.sun.y, 0.0);
        vec3 lit = ground / PI * sun + color * ground;
        color = mix(color, lit, smoothstep(0.0, 0.12, -way.y));
    }
    imageStore(images[push.to], ivec2(p), vec4(min(color * 1.6, vec3(6e4)), 1));
}
