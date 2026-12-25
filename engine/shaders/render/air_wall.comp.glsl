#version 460
// Which cells of the air are inside something, and how fast that moves.
#include "render/frame.glsl"
#include "render/air.glsl"
layout(local_size_x = 8, local_size_y = 8, local_size_z = 8) in;
layout(push_constant, scalar) uniform Push { Air air; uint still; } push;

vec3 rotate(vec4 q, vec3 v) { return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v); }

float triangle(vec3 p, vec3 a, vec3 b, vec3 c) {
    vec3 ba = b - a, pa = p - a, cb = c - b, pb = p - b, ac = a - c, pc = p - c, n = cross(ba, ac);
    bool aside = sign(dot(cross(ba, n), pa)) + sign(dot(cross(cb, n), pb)) + sign(dot(cross(ac, n), pc)) < 2.0;
    vec3 x = ba * clamp(dot(ba, pa) / dot(ba, ba), 0.0, 1.0) - pa;
    vec3 y = cb * clamp(dot(cb, pb) / dot(cb, cb), 0.0, 1.0) - pb;
    vec3 z = ac * clamp(dot(ac, pc) / dot(ac, ac), 0.0, 1.0) - pc;
    return sqrt(aside ? min(min(dot(x, x), dot(y, y)), dot(z, z)) : dot(n, pa) * dot(n, pa) / max(dot(n, n), 1e-12));
}

float away(Solid s, vec3 at, float cell) {
    // Triangles have no inside, but no smoke gets through.
    if (s.kind == 4u) return triangle(at, s.at, s.half_size, s.velocity) - cell * 0.6;
    vec3 p = rotate(vec4(-s.turn.xyz, s.turn.w), at - s.at);
    if (s.kind == 1u) return length(p) - s.half_size.x;
    if (s.kind == 2u) {
        p.y -= clamp(p.y, -(s.half_size.y - s.half_size.x), s.half_size.y - s.half_size.x);
        return length(p) - s.half_size.x;
    }
    if (s.kind == 3u) {
        vec2 d = vec2(length(p.xz) - s.half_size.x, abs(p.y) - s.half_size.y);
        return min(max(d.x, d.y), 0.0) + length(max(d, vec2(0)));
    }
    vec3 d = abs(p) - s.half_size;
    return min(max(d.x, max(d.y, d.z)), 0.0) + length(max(d, vec3(0)));
}

void main() {
    Air a = push.air;
    ivec3 cell = ivec3(gl_GlobalInvocationID);
    if (any(greaterThanEqual(cell, a.size))) return;
    vec3 at = a.corner + (vec3(cell) + 0.5) * a.cell;
    uint block = air_block(a, cell);
    float full = 0.0;
    vec3 speed = vec3(0);
    if (push.still != 0u) {
        for (uint i = a.still_starts.at[block]; i < a.still_starts.at[block + 1u] && full < 1.0; i++) {
            full = max(full, clamp(0.75 - away(a.still.at[a.still_list.at[i]], at, a.cell) / a.cell, 0.0, 1.0));
        }
        imageStore(image_volumes[a.to_still], cell, vec4(0, 0, 0, full));
        return;
    }
    full = texelFetch(texture_volumes[a.still_wall], cell, 0).a;
    for (uint i = a.starts.at[block]; i < a.starts.at[block + 1u]; i++) {
        Solid s = a.solids.at[a.list.at[i]];
        // Things that are smaller than a cell still drag some of its air along.
        float small = clamp(min(s.half_size.x, min(s.half_size.y, s.half_size.z)) / (a.cell * 0.5), 0.05, 1.0);
        float part = clamp(0.75 - away(s, at, a.cell) / a.cell, 0.0, 1.0) * small;
        if (part > full) {
            full = part;
            speed = s.velocity + cross(s.spin, at - s.at);
        }
    }
    imageStore(image_volumes[a.to_wall], cell, vec4(speed, full));
}
