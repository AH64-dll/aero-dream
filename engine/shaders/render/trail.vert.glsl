#version 460
#include "render/trail.glsl"
layout(location = 0) out vec3 out_at;       // across, age, and how much a band thinner than a pixel covers

// Through all knots, without corners.
vec3 smooth_way(vec3 a, vec3 b, vec3 c, vec3 d, float t) {
    return 0.5 * ((((3.0 * (b - c) + d - a) * t + 2.0 * a - 5.0 * b + 4.0 * c - d) * t + c - a) * t + 2.0 * b);
}

void main() {
    Frame f = push.frame;
    uint i = uint(gl_VertexIndex), last = push.count - 1u;
    uint row = i / 6u + (i % 6u == 2u || i % 6u == 4u || i % 6u == 5u ? 1u : 0u);
    float side = i % 6u == 1u || i % 6u == 2u || i % 6u == 4u ? 1.0 : 0.0;
    uint k = min(row / STEPS, last - 1u);
    float t = float(row - k * STEPS) / float(STEPS);
    Knot a = push.knots.at[max(k, 1u) - 1u], b = push.knots.at[k], c = push.knots.at[k + 1u], d = push.knots.at[min(k + 2u, last)];
    vec3 p = smooth_way(a.at, b.at, c.at, d.at, t);
    float age = mix(b.age, c.age, t), cover = 1.0;
    float part = mix(1.0, push.tail, clamp(age, 0.0, 1.0));
    vec3 across = smooth_way(a.across, b.across, c.across, d.across, t);
    if (b.width > 0.0) {
        vec3 way = smooth_way(a.at, b.at, c.at, d.at, min(t + 0.05, 1.0)) - smooth_way(a.at, b.at, c.at, d.at, max(t - 0.05, 0.0));
        vec3 to_eye = f.eye - p;
        if (f.flat_height > 0.0) {
            vec4 ahead = f.inverse_matrix * vec4(0, 0, 1, 1), behind = f.inverse_matrix * vec4(0, 0, 0.5, 1);
            to_eye = ahead.xyz / ahead.w - behind.xyz / behind.w;
        }
        vec3 turned = cross(way, to_eye);
        float pixel = (f.flat_height > 0.0 ? f.flat_height : length(to_eye) * 1.2) / f.output_size.y;
        float width = b.width * part, wide = max(width, pixel * 2.0);
        cover = width / wide;
        across = turned / max(length(turned), 1e-6) * wide;
        p -= across * 0.5;
    } else {
        // A blade's tip draws the longest line, so that end is the one that stays.
        p += across * (1.0 - part);
        across *= part;
    }
    out_at = vec3(side, age, cover);
    gl_Position = f.steady * vec4(p + across * side, 1);
}
