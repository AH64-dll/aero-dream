#version 460
#extension GL_EXT_mesh_shader : require
#include "render/frame.glsl"

// Grass, blade by blade. `plants.rs` lists the squares of ground that are in view and how many groups of blades each needs.
// Near blades are bent and have a middle, far ones are single triangles, fewer and wider, so that the ground stays covered.
layout(local_size_x = 32) in;
layout(triangles, max_vertices = 192, max_primitives = 96) out;

struct GrassPatch {
    vec2 corner;
    float span;
    float min_y;
    float max_y;
    float density;
    uint seed;
    uint pad;
    float heights[81];
    uint path_mask[21];
};

struct GrassEnv {
    vec4 wind;
    vec4 walkers[16];
    vec4 blasts[8];
    uvec4 counts;
};

layout(buffer_reference, scalar) readonly buffer PatchList { GrassPatch at[]; };
layout(buffer_reference, scalar) readonly buffer EnvBuf { GrassEnv d; };
// Which patch (8 bits), which of its 8 by 8 squares (3 and 3), whether it stands for four of them (1), which group.
layout(buffer_reference, scalar) readonly buffer Squares { uint at[]; };
layout(push_constant, scalar) uniform Push {
    Frame frame;
    PatchList patches;
    EnvBuf env;
    Squares squares;
    float time;
    float time_before;
    // How many blades stand on a square metre at the eye.
    float most;
    // Metres count as so many more on small screens.
    float farther;
} push;

layout(location = 0) out vec3 out_color[];
layout(location = 1) out vec3 out_normal[];
layout(location = 2) out vec2 out_motion[];
layout(location = 3) out vec3 out_backlit[];

float ghash(uint x) {
    x = (x ^ (x >> 16)) * 0x85ebca6bu;
    x = (x ^ (x >> 13)) * 0xc2b2ae35u;
    return float((x ^ (x >> 16)) & 0xffffu) / 65535.0;
}

float soft_noise(vec2 p) {
    vec2 i = floor(p), f = p - i;
    f = f * f * (3.0 - 2.0 * f);
    uvec2 u = uvec2(ivec2(i) + 32768);
    vec4 h = vec4(ghash(u.x * 7919u ^ u.y * 104729u), ghash((u.x + 1u) * 7919u ^ u.y * 104729u),
                  ghash(u.x * 7919u ^ (u.y + 1u) * 104729u), ghash((u.x + 1u) * 7919u ^ (u.y + 1u) * 104729u));
    return mix(mix(h.x, h.y, f.x), mix(h.z, h.w, f.x), f.y);
}

float path_at(GrassPatch p, int k) { return float((p.path_mask[k >> 2] >> ((k & 3) * 8)) & 255u) / 255.0; }

// Height of the ground, the least that it may be, and how much of it is no meadow.
vec3 ground_at(GrassPatch p, vec2 uv) {
    vec2 g = clamp(uv, 0.0, 1.0) * 8.0;
    ivec2 i = min(ivec2(g), ivec2(7));
    vec2 f = g - vec2(i);
    int k = i.y * 9 + i.x;
    float a = p.heights[k], b = p.heights[k + 1], c = p.heights[k + 9], d = p.heights[k + 10];
    // Two triangles, cut one way or the other: only the renderer knows. The higher one counts, and roots reach the lower one.
    float one = f.x + f.y < 1.0 ? a + f.x * (b - a) + f.y * (c - a) : d + (1.0 - f.x) * (c - d) + (1.0 - f.y) * (b - d);
    float other = f.x > f.y ? a + f.x * (b - a) + f.y * (d - b) : a + f.y * (c - a) + f.x * (d - c);
    return vec3(max(one, other), min(one, other), mix(mix(path_at(p, k), path_at(p, k + 1), f.x), mix(path_at(p, k + 9), path_at(p, k + 10), f.x), f.y));
}

// The same as `grass_share` in plants.rs: how much of the most blades stands there.
float share_at(float far) { return 1.0 / (1.0 + pow(far / 7.0, 1.7)); }

// Traveling multi-scale wind gusts synced with trees and impostors via `sky.wind`.
vec3 sway_offset(vec2 world_xz, float h, float t, vec3 wind, GrassEnv env, float phase) {
    float spd = min(length(wind.xz), 22.0);
    vec2 wdir = spd > 0.05 ? wind.xz / spd : vec2(1.0, 0.2);
    vec2 cross_dir = vec2(-wdir.y, wdir.x);
    float down = dot(world_xz, wdir);
    float across = dot(world_xz, cross_dir);
    float wave_spd = 4.5 + spd * 1.15;
    float squall = 0.50 + 0.50 * sin((down - t * wave_spd) * 0.075 + across * 0.032);
    float eddy = sin((down - t * wave_spd * 1.45) * 0.24 + across * 0.19);
    float flutter = sin(t * (2.6 + spd * 0.18) + phase * 6.283 + dot(world_xz, vec2(0.7, -0.5)));
    float gust = 0.35 + squall * 0.90 + eddy * 0.28 + flutter * 0.22;
    vec2 bend = wdir * (spd * 0.052 * h * gust) + cross_dir * (spd * 0.014 * h * eddy);
    uint nw = min(env.counts.x, 16u);
    for (uint w = 0u; w < nw; w++) {
        vec4 wk = env.walkers[w];
        vec2 dv = world_xz - wk.xz;
        float d = length(dv);
        float r = max(wk.w, 0.6);
        if (d < r) {
            float push_k = (1.0 - d / r) * h * 0.95;
            vec2 dir = d > 1e-3 ? dv / d : vec2(1.0, 0.0);
            bend += dir * push_k;
        }
    }
    uint nb = min(env.counts.y, 8u);
    for (uint b = 0u; b < nb; b++) {
        vec4 bl = env.blasts[b];
        vec2 dv = world_xz - bl.xz;
        float d = length(dv);
        float r = max(bl.w, 1.0);
        if (d < r) {
            float flat_k = (1.0 - d / r) * h * 1.45;
            vec2 dir = d > 1e-3 ? dv / d : vec2(1.0, 0.0);
            bend += dir * flat_k;
        }
    }
    float len = length(bend);
    float drop = -min(len * len / max(h * 1.35, 0.05), h * 0.85);
    return vec3(bend.x, drop, bend.y);
}

const float END = 84.0;

void main() {
    Frame f = push.frame;
    uint square = push.squares.at[gl_WorkGroupID.x];
    GrassPatch p = push.patches.at[square & 255u];
    uvec2 cell = uvec2(square >> 8, square >> 11) & 7u;
    bool is_far = (square >> 14 & 1u) != 0u;
    uint group = square >> 15;
    uint each = is_far ? 2u : 1u;
    SetMeshOutputsEXT(is_far ? 192u : 160u, is_far ? 64u : 96u);
    float side = p.span / 8.0;
    GrassEnv env = push.env.d;

    for (uint e = 0u; e < each; e++) {
        uint lane = gl_LocalInvocationIndex * each + e;
        uint number = group * (32u * each) + lane;
        // Four squares in one share the numbers, so that a blade stays where it is when they part.
        uvec2 at_cell = cell;
        if (is_far) {
            at_cell += uvec2(number & 1u, number >> 1 & 1u);
            number >>= 2;
        }
        uint own = p.seed ^ (at_cell.y * 8u + at_cell.x) * 0x9e3779b9u;
        uint s = own ^ number * 0x165667b1u;
        // Numbers in a row spread evenly over the square.
        vec2 in_cell = fract(vec2(ghash(own ^ 0x31u), ghash(own ^ 0x77u)) + float(number) * vec2(0.7548777, 0.5698403));
        vec2 uv = (vec2(at_cell) + in_cell) / 8.0;
        vec2 wxz = p.corner + uv * p.span;
        // Blades stand in tufts that lean the same way.
        vec2 tuft_cell = floor(wxz / 0.42);
        uvec2 tc = uvec2(ivec2(tuft_cell) + 65536);
        uint ts = tc.x * 73856093u ^ tc.y * 19349663u;
        vec2 tuft = (tuft_cell + 0.2 + 0.6 * vec2(ghash(ts), ghash(ts ^ 0x55u))) * 0.42;
        wxz = mix(wxz, tuft, 0.42 * ghash(ts ^ 0x99u));
        uv = (wxz - p.corner) / p.span;
        vec3 ground = ground_at(p, uv);
        vec3 root = vec3(wxz.x, ground.x - 0.02, wxz.y);
        float far = length(root - f.eye) * push.farther;
        float share = share_at(far);
        float wanted = push.most * p.density * side * side * share;
        // The last of them grow and shrink while the eye moves.
        float grown = clamp((wanted - float(number)) / (0.2 * wanted + 1.0), 0.0, 1.0) * smoothstep(END, END - 22.0, far);
        grown *= 1.0 - smoothstep(0.66, 1.02, ground.z + 0.35 * (ghash(s ^ 0x2468u) - 0.5));

        uint v = lane * (is_far ? 3u : 5u), t = lane * (is_far ? 1u : 3u);
        if (grown < 0.05) {
            uint corners = is_far ? 3u : 5u;
            for (uint k = 0u; k < corners; k++) {
                gl_MeshVerticesEXT[v + k].gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
                out_color[v + k] = vec3(0.0); out_normal[v + k] = vec3(0.0, 1.0, 0.0); out_motion[v + k] = vec2(0.0); out_backlit[v + k] = vec3(0.0);
            }
            gl_PrimitiveTriangleIndicesEXT[t] = uvec3(v, v + 1u, v + 2u);
            if (!is_far) {
                gl_PrimitiveTriangleIndicesEXT[t + 1u] = uvec3(v, v + 1u, v + 2u);
                gl_PrimitiveTriangleIndicesEXT[t + 2u] = uvec3(v, v + 1u, v + 2u);
            }
            continue;
        }

        float r0 = ghash(s ^ 0x51a7u), r1 = ghash(s ^ 0x1234u), r2 = ghash(s ^ 0xabcdefu), r3 = ghash(s ^ 0x7777u);
        // Tall grass here, short grass there.
        float lush = soft_noise(wxz * 0.11) * 0.65 + soft_noise(wxz * 0.43 + 7.0) * 0.35;
        float h = mix(0.13, 0.62, smoothstep(0.15, 0.85, lush)) * mix(0.72, 1.25, ghash(ts ^ 0x13u)) * mix(0.60, 1.18, r0) * (0.4 + 0.6 * grown);
        // Fewer blades are wider ones.
        float w = 0.0092 * mix(0.75, 1.3, r1) * pow(share, -0.72) * (0.4 + 0.6 * grown);
        h = mix(h, h * 0.75, smoothstep(20.0, 60.0, far));

        float yaw = (ghash(ts ^ 0x21u) + (r2 - 0.5) * 0.85) * 6.2831853;
        vec2 to = vec2(cos(yaw), sin(yaw));
        float lean = mix(0.15, 0.72, r3 * 0.6 + 0.4 * ghash(ts ^ 0x42u));
        // It shows its flat side to the eye rather than its edge, or it would be thinner than a pixel.
        vec2 view = normalize(f.eye.xz - wxz + 1e-4);
        vec2 across = vec2(-to.y, to.x);
        across = normalize(mix(across, vec2(-view.y, view.x) * (dot(across, vec2(-view.y, view.x)) < 0.0 ? -1.0 : 1.0), 0.45));

        vec3 wind_now = sway_offset(wxz, h, push.time, env.wind.xyz, env, r1);
        vec3 wind_old = sway_offset(wxz, h, push.time_before, env.wind.xyz, env, r1);
        vec3 bow = vec3(to.x * lean, 1.0 - 0.38 * lean * lean, to.y * lean) * h;
        vec3 tip = root + bow + wind_now, tip_old = root + bow + wind_old;

        // Dry blades stand between the green ones, more of them where it is short.
        float dry = smoothstep(0.80 + 0.12 * lush, 1.0, ghash(s ^ 0x4411u));
        vec3 c_tip = mix(vec3(0.074, 0.124, 0.022), vec3(0.100, 0.140, 0.030), soft_noise(wxz * 0.21 + 31.0));
        c_tip = mix(c_tip, vec3(0.185, 0.150, 0.062), dry) * mix(0.62, 1.30, ghash(s ^ 0x888u)) * mix(0.80, 1.15, ghash(ts ^ 0x71u));
        vec3 c_root = c_tip * mix(vec3(0.48, 0.46, 0.45), vec3(0.20, 0.23, 0.18), grown * smoothstep(40.0, 6.0, far));

        // Round a blade light goes from one side to the other; from afar only the meadow counts.
        vec3 face = normalize(cross(vec3(across.x, 0.0, across.y), bow));
        if (dot(face, f.eye - root) < 0.0) face = -face;
        float level = mix(0.55, 0.88, smoothstep(4.0, 40.0, far));
        vec3 n = normalize(mix(face, vec3(0.0, 1.0, 0.0), level));
        vec3 bend = vec3(across.x, 0.0, across.y) * (0.45 * (1.0 - level));

        float back = pow(max(dot(normalize(f.eye - tip), -f.sun), 0.0), 3.0) * max(f.sun.y, 0.0);
        vec3 backlit = c_tip * f.sun_color * (0.58 * back * cloud_shade(f, root));

        vec4 clip_root = f.steady * vec4(root, 1.0), old_root = f.steady_before * vec4(root, 1.0);
        vec4 clip_tip = f.steady * vec4(tip, 1.0), old_tip = f.steady_before * vec4(tip_old, 1.0);
        vec2 move_root = (clip_root.xy / max(clip_root.w, 1e-4) - old_root.xy / max(old_root.w, 1e-4)) * 0.5;
        vec2 move_tip = (clip_tip.xy / max(clip_tip.w, 1e-4) - old_tip.xy / max(old_tip.w, 1e-4)) * 0.5;

        vec3 foot = vec3(root.x, ground.y - 0.02, root.z);
        vec3 half_side = vec3(across.x, 0.0, across.y) * (w * 0.5);
        gl_MeshVerticesEXT[v].gl_Position = f.matrix * vec4(foot - half_side, 1.0);
        gl_MeshVerticesEXT[v + 1u].gl_Position = f.matrix * vec4(foot + half_side, 1.0);
        gl_MeshVerticesEXT[v + 2u].gl_Position = f.matrix * vec4(tip, 1.0);
        out_color[v] = c_root; out_color[v + 1u] = c_root; out_color[v + 2u] = c_tip;
        out_normal[v] = normalize(n - bend); out_normal[v + 1u] = normalize(n + bend); out_normal[v + 2u] = n;
        out_motion[v] = move_root; out_motion[v + 1u] = move_root; out_motion[v + 2u] = move_tip;
        out_backlit[v] = vec3(0.0); out_backlit[v + 1u] = vec3(0.0); out_backlit[v + 2u] = backlit;
        if (is_far) {
            gl_PrimitiveTriangleIndicesEXT[t] = uvec3(v, v + 1u, v + 2u);
            continue;
        }

        // A few carry a flower: a stalk and a small head that looks at the eye.
        float meadow = soft_noise(wxz * 0.16 + 90.0);
        float roll = ghash(s ^ 0xf10eu);
        if (roll > mix(1.0, 0.965, smoothstep(0.55, 0.85, meadow)) && far < 26.0) {
            float kind = ghash(ts ^ 0x5eu);
            vec3 petal = kind < 0.4 ? vec3(0.62, 0.60, 0.52) : kind < 0.75 ? vec3(0.66, 0.44, 0.045) : vec3(0.26, 0.16, 0.46);
            float size = 0.013 * (1.0 + far * 0.10);
            vec3 right = vec3(-view.y, 0.0, view.x) * size;
            vec3 head = tip + vec3(0.0, size * 0.4, 0.0);
            gl_MeshVerticesEXT[v + 3u].gl_Position = f.matrix * vec4(head - right + vec3(0.0, size, 0.0), 1.0);
            gl_MeshVerticesEXT[v + 4u].gl_Position = f.matrix * vec4(head + right + vec3(0.0, size, 0.0), 1.0);
            out_color[v + 2u] = petal * 0.7;
            for (uint k = 3u; k < 5u; k++) {
                out_color[v + k] = petal; out_normal[v + k] = normalize(vec3(view.x, 1.6, view.y)); out_motion[v + k] = move_tip; out_backlit[v + k] = vec3(0.0);
            }
            gl_PrimitiveTriangleIndicesEXT[t] = uvec3(v, v + 1u, v + 2u);
            gl_PrimitiveTriangleIndicesEXT[t + 1u] = uvec3(v + 2u, v + 4u, v + 3u);
            gl_PrimitiveTriangleIndicesEXT[t + 2u] = uvec3(v, v, v);
            continue;
        }

        // Its middle: a bent blade rises first and bows after that.
        vec3 middle = root + vec3(bow.x * 0.38, bow.y * 0.66, bow.z * 0.38) + wind_now * 0.40;
        gl_MeshVerticesEXT[v + 3u].gl_Position = f.matrix * vec4(middle - half_side * 0.82, 1.0);
        gl_MeshVerticesEXT[v + 4u].gl_Position = f.matrix * vec4(middle + half_side * 0.82, 1.0);
        vec3 c_middle = mix(c_root, c_tip, 0.62);
        out_color[v + 3u] = c_middle; out_color[v + 4u] = c_middle;
        out_normal[v + 3u] = normalize(n - bend); out_normal[v + 4u] = normalize(n + bend);
        vec2 move_middle = mix(move_root, move_tip, 0.4);
        out_motion[v + 3u] = move_middle; out_motion[v + 4u] = move_middle;
        out_backlit[v + 3u] = backlit * 0.5; out_backlit[v + 4u] = backlit * 0.5;
        gl_PrimitiveTriangleIndicesEXT[t] = uvec3(v, v + 1u, v + 3u);
        gl_PrimitiveTriangleIndicesEXT[t + 1u] = uvec3(v + 1u, v + 4u, v + 3u);
        gl_PrimitiveTriangleIndicesEXT[t + 2u] = uvec3(v + 3u, v + 4u, v + 2u);
    }
}
