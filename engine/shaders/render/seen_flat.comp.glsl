#version 460
// Like seen.comp, for pictures and words: tries 16 points on each.
#include "render/frame.glsl"
layout(local_size_x = 64) in;
struct Sight { uint pixels; uint x; uint y; uint pad; };
struct Patch { vec3 corner; uint how; vec3 across; uint number; vec3 down; uint pad; };
layout(buffer_reference, scalar) buffer Sights { Sight at[]; };
layout(buffer_reference, scalar) readonly buffer Patches { Patch at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Sights sights; Patches patches; uint count; } push;

vec3 screen(Patch p, vec2 at) {
    vec3 v = p.corner + p.across * at.x + p.down * at.y;
    if ((p.how & 1u) != 0u) return vec3(v.xy, 2);
    vec4 c = push.frame.steady * vec4(v, 1);
    return c.w <= 1e-4 ? vec3(-1) : vec3(c.xy / c.w * 0.5 + 0.5, c.z / c.w);
}
void main() {
    uint i = gl_GlobalInvocationID.x;
    if (i >= push.count) return;
    Frame f = push.frame;
    Patch p = push.patches.at[i];
    uint hits = 0u;
    vec2 sum = vec2(0);
    for (uint k = 0u; k < 16u; k++) {
        vec3 s = screen(p, (vec2(k & 3u, k >> 2) + 0.5) / 4.0);
        if (s.x <= 0.0 || s.y <= 0.0 || s.x >= 1.0 || s.y >= 1.0) continue;
        float solid = texelFetch(textures[f.depth], ivec2(s.xy * f.size), 0).r;
        if (s.z < (f.flat_height > 0.0 ? solid - 1e-5 : solid * 0.995)) continue;
        hits++;
        sum += s.xy;
    }
    if (hits == 0u) return;
    vec2 a = screen(p, vec2(0)).xy, b = screen(p, vec2(1, 0)).xy, c = screen(p, vec2(0, 1)).xy;
    vec2 u = (b - a) * f.size, v = (c - a) * f.size;
    // In units of 4 pixels, as seen.comp counts.
    float area = min(abs(u.x * v.y - u.y * v.x) / 4.0, f.size.x * f.size.y / 4.0) * float(hits) / 16.0;
    uint pixels = max(uint(area), 1u);
    vec2 middle = sum / float(hits) * f.size / 16.0 * float(pixels);
    Sight s;
    s.pixels = pixels; s.x = uint(middle.x); s.y = uint(middle.y); s.pad = 0u;
    push.sights.at[p.number] = s;
}
