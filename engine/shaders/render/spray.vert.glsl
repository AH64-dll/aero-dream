#version 460
#include "render/spray.glsl"
layout(location = 0) out vec2 out_at;            // -1 to 1 over the drop
layout(location = 1) flat out vec4 out_what;     // thickness in the middle, how much of it is white, speed up, how torn it is
layout(location = 2) flat out vec4 out_grain;    // a place in the noise, and grains along and across

vec3 mixed(uint n) {
    uvec3 h = uvec3(n, n * 0x9e3779b9u + 7u, n * 0x85ebca6bu + 13u);
    h = (h ^ (h >> 15)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12)) * 0x297a2d39u;
    return vec3((h ^ (h >> 15)) & 0xffffu) / 65535.0;
}

void main() {
    Frame f = push.frame;
    uint index = uint(gl_InstanceIndex), part = index % PARTS;
    Flying d = push.drops.at[index / PARTS];
    // Its volume never changes in the air, so it is as good as a name.
    vec3 r = mixed(floatBitsToUint(d.volume) * 31u + part), r2 = mixed(floatBitsToUint(d.volume) * 57u + part + 100u);
    bool is_mist = part == PARTS - 1u;
    bool is_small = d.age >= 10.0;
    float age = (is_small ? d.age - 9.6 : d.age) + push.late, torn = smoothstep(0.05, 0.6, age), whitens = smoothstep(0.08, 1.0, age);
    float whole = pow(d.volume, 1.0 / 3.0);
    // Spreads as it falls, each part its own way.
    vec3 way = (r - 0.5) * 2.0, speed = d.speed + way * (0.25 + 0.05 * length(d.speed)) * torn;
    vec3 at = d.at + d.speed * push.late + way * (whole * 0.55 + (is_mist ? 0.3 : 0.32) * age * (0.4 + r2.x));
    float radius = whole * mix(0.5, 0.24 + 0.2 * r2.y, torn), volume = d.volume / float(PARTS - 1u);
    if (is_mist) {
        radius = 0.12 + whole * 0.7 + 0.5 * min(age, 1.4) * (0.5 + r2.x);
        volume = d.volume * 0.02 * torn;
    }
    vec4 clip = f.matrix * vec4(at, 1), next = f.matrix * vec4(at + speed * 0.01, 1);
    out_at = vec2(0);
    out_what = out_grain = vec4(0);
    if (clip.w < f.near * 1.5 || volume <= 0.0) { gl_Position = vec4(2, 2, 2, 1); return; }
    // Metres to the height of the picture.
    float sees = f.flat_height > 0.0 ? 2.0 / f.flat_height : length(vec3(f.steady[0][1], f.steady[1][1], f.steady[2][1])) / clip.w;
    float aspect = f.size.x / f.size.y;
    vec2 moves = next.xy / next.w - clip.xy / clip.w;
    moves.x *= aspect;
    float fast = length(moves) / 0.01 / sees;
    vec2 along = fast > 0.05 ? normalize(moves) : vec2(0, 1), across = vec2(-along.y, along.x);
    // As long as the eye sees it on its way.
    float pixel = 2.0 * COARSE / f.size.y / sees, wide = max(radius, pixel * 0.8), high = wide + (is_mist ? 0.0 : fast * mix(0.014, 0.034, torn));
    int i = gl_VertexIndex;
    vec2 corner = vec2(i == 1 || i == 2 || i == 4, i == 2 || i == 4 || i == 5) * 2.0 - 1.0;
    vec2 off = (across * corner.x * wide + along * corner.y * high) * sees;
    off.x /= aspect;
    gl_Position = vec4(clip.xy + off * clip.w, clip.z, clip.w);
    out_at = corner;
    out_what = vec4(volume * 2.0 / (PI * wide * high), is_mist ? 1.0 : mix(0.08, 0.9, whitens), d.speed.y, is_mist ? 0.0 : mix(0.35, 1.0, torn));
    // Grains of two centimetres, as long as none is smaller than a pixel.
    float grain = max(0.022, pixel * 2.5);
    out_grain = vec4(r2.yz * 91.0, wide / grain, high / (grain * (is_small ? 2.0 : 7.0)));
}
