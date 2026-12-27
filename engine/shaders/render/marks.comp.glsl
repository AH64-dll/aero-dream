#version 460
// Puts soot, cracks, paint, puddles and pictures on the surfaces that were just worked out. Matches marks.rs.
#include "render/frame.glsl"
#include "render/air_noise.glsl"
#include "render/grain.glsl"
layout(local_size_x = 8, local_size_y = 8) in;

struct Mark {
    vec4 rows[3];   // from the world into the mark, where it reaches from -1 to 1
    vec3 color;
    float strength;
    uint kind;
    uint image;
    uint entity;    // the only one that it is on, or 0xffffffff for all that never move
    uint seed;
    float glow;     // below 0: dust that fell
    float deep;     // how far it reaches into things, where its half size is 1
    float half_size;
    float image_size;
};
layout(buffer_reference, scalar) readonly buffer Marks { Mark at[]; };
layout(push_constant, scalar) uniform Push { Frame frame; Cells cells; Marks marks; uint color; uint normal; uint glow; } push;

const uint SOOT = 0, CRACK = 1, SPLAT = 2, PUDDLE = 3, HOLE = 4, SCRATCH = 5, DIRT = 6, IMAGE = 7;
const uint STILL = 1;

float rough_noise(vec2 p, uint seed) {
    return lumps(vec3(p, 0.5), seed) * 0.6 + lumps(vec3(p * 2.3, 1.5), seed) * 0.28 + lumps(vec3(p * 5.1, 2.5), seed) * 0.12;
}

// How far a point is from the border between the two nearest of some scattered points, and how far from the nearest.
vec2 border(vec2 p, uint seed) {
    ivec2 cell = ivec2(floor(p));
    float first = 9.0, second = 9.0;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            ivec2 c = cell + ivec2(x, y);
            vec2 point = vec2(c) + 0.15 + 0.7 * vec2(bits(ivec3(c, 3), seed), bits(ivec3(c, 7), seed));
            float far = distance(p, point);
            if (far < first) { second = first; first = far; } else second = min(second, far);
        }
    }
    return vec2(second - first, first);
}

// How much of the mark is at a point, and how high it stands there.
vec2 mark_at(uint kind, uint seed, vec2 p) {
    float r = length(p);
    if (kind == CRACK) {
        vec2 bent = p + (vec2(lumps(vec3(p * 5.0, 0), seed), lumps(vec3(p * 5.0, 9), seed)) - 0.5) * 0.22;
        // Cells get larger outwards, as in glass that was hit.
        float grows = 1.0 / (0.35 + r);
        float reach = 1.0 - smoothstep(0.45, 0.95, r + (lumps(vec3(p * 3.0, 4), seed) - 0.5) * 0.7);
        float line = 1.0 - smoothstep(0.0, 0.05 + 0.10 * reach, border(bent * 3.2 * grows, seed).x);
        float a = line * reach;
        return vec2(a, -a);
    }
    if (kind == SPLAT) {
        float turn = atan(p.y, p.x);
        float spikes = lumps(vec3(cos(turn) * 3.1, sin(turn) * 3.1, 0), seed) * 0.55 + lumps(vec3(cos(turn) * 8.0, sin(turn) * 8.0, 3), seed) * 0.25;
        float body = 1.0 - smoothstep(-0.02, 0.02, r - 0.12 - spikes * 0.7);
        // Drops of all sizes around it, longer the further they flew.
        float drop = 0.0;
        for (int i = 0; i < 14; i++) {
            float way = float(i) * 2.39996 + bits(ivec3(i, 4, 4), seed) * 1.5;
            float off = 0.42 + 0.5 * bits(ivec3(i, 5, 5), seed), wide = 0.012 + 0.045 * pow(bits(ivec3(i, 6, 6), seed), 2.0);
            vec2 to = p - vec2(cos(way), sin(way)) * off, along = vec2(to.x * cos(way) + to.y * sin(way), to.y * cos(way) - to.x * sin(way));
            drop = max(drop, 1.0 - smoothstep(wide * 0.8, wide, length(along * vec2(0.8 - 0.5 * off, 1))));
        }
        float a = max(body, drop);
        return vec2(a, a * 0.5);
    }
    if (kind == PUDDLE) {
        float a = smoothstep(0.0, 0.07, 0.95 - r - rough_noise(p * 2.0, seed) * 0.95 + 0.12);
        return vec2(a, 0);
    }
    if (kind == HOLE) {
        float torn = r + (rough_noise(p * 4.0, seed) - 0.5) * 0.3;
        float deep = 1.0 - smoothstep(0.12, 0.34, torn);
        return vec2(1.0 - smoothstep(0.35, 0.6, torn), -deep * 2.0);
    }
    if (kind == SCRATCH) {
        float a = 0.0;
        for (int i = 0; i < 4; i++) {
            float y = (bits(ivec3(i, 1, 2), seed) - 0.5) * 1.3, lean = (bits(ivec3(i, 5, 2), seed) - 0.5) * 0.35;
            float from = -0.95 + 0.7 * bits(ivec3(i, 8, 1), seed), to = 0.95 - 0.7 * bits(ivec3(i, 9, 1), seed);
            float width = 0.035 * smoothstep(from, from + 0.2, p.x) * (1.0 - smoothstep(to - 0.4, to, p.x));
            a = max(a, 1.0 - smoothstep(width * 0.5, width + 1e-4, abs(p.y - y - lean * p.x)));
        }
        return vec2(a, -a);
    }
    float a = (1.0 - smoothstep(0.35, 1.0, r)) * smoothstep(0.25, 0.7, rough_noise(p * 3.0, seed) + 0.2 * (1.0 - r));
    return vec2(a, 0);
}

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    float depth = texelFetch(textures[f.depth], pixel, 0).r;
    uint owner = texelFetch(texture_ids[f.visible], pixel, 0).x;
    if (depth <= 0.0 || owner == 0u) return;
    vec4 clip = f.inverse_matrix * vec4((vec2(pixel) + 0.5) / f.size * 2.0 - 1.0, depth, 1);
    vec3 at = clip.xyz / clip.w;
    uvec2 near = uvec2(0);
    for (uint i = 0u; i < 4u; i++) {
        ivec3 c = ivec3(floor(at / push.cells.sizes[i])) - push.cells.corners[i];
        if (any(lessThan(c, ivec3(0))) || any(greaterThanEqual(c, ivec3(16)))) continue;
        uint start = push.cells.starts.at[i * 4096u + uint(c.x + (c.y + c.z * 16) * 16)];
        near = uvec2(start >> 6, start & 63u);
        break;
    }
    if (near.y == 0u) return;
    Instance instance = f.instances.at[owner - 1u];
    // What moves past isn't marked, and neither are pieces that fly away.
    vec4 now_at = f.steady * vec4(at, 1), before_at = f.steady_before * vec4(at, 1);
    vec2 moved = texelFetch(textures[f.motion], pixel, 0).xy - (now_at.xy / now_at.w - before_at.xy / before_at.w) * 0.5;
    float move_px = dot(abs(moved), f.size);
    bool is_still = (instance.flags & STILL) != 0u && move_px < 0.25;
    bool is_resting = move_px < 0.15;

    vec4 kept = texelFetch(textures[f.color], pixel, 0);
    vec3 color = kept.rgb * kept.rgb;
    float metal = kept.a;
    vec4 bent = texelFetch(textures[f.normal], pixel, 0);
    vec3 normal = bent.xyz;
    float rough = bent.w;
    vec4 shine = texelFetch(textures[f.glow], pixel, 0);
    float wide = f.flat_height > 0.0 ? f.flat_height / f.size.y : 2.0 * distance(at, f.eye) * abs(f.inverse_matrix[1][1]) / f.size.y;
    bool has_changed = false;
    // Dust is put on at the end, and soot on soot changes nothing.
    vec4 dust = vec4(0);
    float bare = 1.0;
    for (uint i = 0u; i < near.y; i++) {
        Mark m = push.marks.at[push.cells.list.at[near.x + i]];
        bool allows_rest_dust = (m.glow < 0.0 && is_resting && bent.y > 0.28);
        bool allows_rest_soot = (m.kind == SOOT && is_resting);
        if (m.kind == SOOT ? bare < 0.04 && m.glow <= 0.0 : m.glow < 0.0 && dust.a > 0.7) continue;
        if (m.entity == 0xffffffffu ? (!is_still && !allows_rest_dust && !allows_rest_soot) : m.entity != instance.entity) continue;
        vec3 p = place(m.rows, at);
        if (any(greaterThan(abs(p), vec3(1)))) continue;
        vec3 n = turn(m.rows, bent.xyz) * m.half_size;
        float a = m.strength, height = 0.0;
        if (m.kind == SOOT) {
            // Soot flies out radially, wraps around standing wall corners/edges, and licks upward on vertical faces.
            vec3 ps = p;
            if (abs(bent.y) < 0.5 && ps.y > -0.1) ps.y *= 0.68;
            float r = length(ps);
            // Allow wraparound scorch on thin walls & standing masonry edges facing slightly away from the blast.
            float side_wrap = (abs(bent.y) < 0.5) ? 0.52 : 0.20;
            float faces = (r < 0.02 ? 1.0 : dot(n, -ps) / r) + max(0.28 - r, 0.0) * 2.0;
            if (faces <= -side_wrap || r > 1.4) continue;
            // Streaks that all come from the middle, on whatever they lie. Finer grain is put on where it can be seen.
            vec3 from_there = ps / max(r, 0.02);
            float ray = lumps(vec3(from_there * 3.4 + r * 0.7), m.seed + 7u), thin = lumps(vec3(from_there * 15.0 + r * 1.3), m.seed + 5u);
            float grime = lumps(ps * 13.0, m.seed);
            float torn = r + (lumps(ps * 3.4, m.seed) - 0.5) * 0.30 + (grime - 0.5) * 0.12 - (ray - 0.5) * 0.30
                - (thin - 0.5) * 0.24 * smoothstep(0.1, 0.4, r);
            // What faces the blast gets most of it.
            torn -= 0.24 * clamp(faces, 0.0, 1.0) * smoothstep(0.1, 0.3, r);
            if (wide < 0.03 * m.half_size) torn += (lumps(ps * 43.0, m.seed + 9u) - 0.5) * 0.12;
            a *= pow(1.0 - smoothstep(0.14, 0.92, torn), 1.3) * smoothstep(-side_wrap, 0.25, faces);
            if (a <= 0.0) continue;
            // Deep charcoal-black crater core fading into brown-grey scorch & blast grit on standing walls.
            vec3 soot_tint = mix(vec3(0.010, 0.009, 0.0085), vec3(0.055, 0.041, 0.032), smoothstep(0.22, 0.88, torn));
            float stain = 0.96;
            color = mix(color, (color * 0.07 * m.color + soot_tint) * (0.45 + 0.7 * grime + 0.4 * thin), a * stain);
            bare *= 1.0 - a * stain;
            rough = mix(rough, 0.97, a);
            metal *= 1.0 - 0.92 * a;
            if (m.glow > 0.0 && torn < 0.55) {
                // Keep glowing embers tight to the blast crater so floors never look covered in lava.
                vec3 q = vec3(p.x * 0.6 + p.y * 0.64 + p.z * 0.48, p.y * 0.6 - p.x * 0.8, p.z * 0.8 - p.x * 0.3 - p.y * 0.52);
                float grain = lumps(q * 18.0, m.seed + 3u) * 0.48 + lumps(q.yzx * 41.0, m.seed) * 0.32 + lumps(q.zxy * 89.0, m.seed + 1u) * 0.20;
                float core = 1.0 - smoothstep(0.12, 0.55, torn);
                float ember = smoothstep(0.68, 0.84, grain + core * 0.22) * core;
                shine.rgb += vec3(1.0, 0.24, 0.03) * (m.glow * 0.55 * ember * a);
            }
            has_changed = true;
            continue;
        }
        // Projected along the axis that the surface faces most, so that nobody has to turn it.
        vec3 side = abs(n);
        vec2 uv;
        vec3 right, down;
        float into;
        if (side.y >= side.x && side.y >= side.z) {
            into = p.y; right = vec3(1, 0, 0); down = vec3(0, 0, n.y < 0.0 ? -1.0 : 1.0);
        } else if (side.z >= side.x) {
            into = p.z; right = vec3(n.z < 0.0 ? -1.0 : 1.0, 0, 0); down = vec3(0, -1, 0);
        } else {
            into = p.x; right = vec3(0, 0, n.x < 0.0 ? 1.0 : -1.0); down = vec3(0, -1, 0);
        }
        uv = vec2(dot(p, right), dot(p, down));
        a *= 1.0 - smoothstep(m.deep * 0.8, m.deep, abs(into));
        float round_off = 1.0 - smoothstep(0.85, 1.0, length(uv));
        if (a <= 0.0 || (m.kind != IMAGE && round_off <= 0.0)) continue;
        vec3 paint = m.color;
        if (m.glow < 0.0) {
            has_changed = true;
            dust += vec4(paint, 1) * (a * (1.0 - smoothstep(0.25, 0.95, length(uv))));
            continue;
        }
        if (m.kind == IMAGE) {
            float level = log2(max(wide * m.image_size / (2.0 * m.half_size), 1.0));
            vec4 image = look_level(m.image, SMOOTH_CLAMP, uv * 0.5 + 0.5, level);
            a *= image.a;
            paint *= image.rgb;
        } else {
            vec2 here = mark_at(m.kind, m.seed, uv);
            if (here.x <= 0.0) continue;
            a *= round_off;
            float part = wide / m.half_size;
            // Its height leans the light, as long as there are pixels enough to see that.
            if (m.kind != DIRT && m.kind != PUDDLE && part < 0.03) {
                float gap = max(part, 0.004);
                vec2 lean = vec2(mark_at(m.kind, m.seed, uv + vec2(gap, 0)).y, mark_at(m.kind, m.seed, uv + vec2(0, gap)).y) - here.y;
                lean = clamp(lean * (0.03 / gap), vec2(-1.2), vec2(1.2)) * (1.0 - smoothstep(0.015, 0.03, part)) * m.strength;
                vec3 to_right = right.x * m.rows[0].xyz + right.y * m.rows[1].xyz + right.z * m.rows[2].xyz;
                vec3 to_down = down.x * m.rows[0].xyz + down.y * m.rows[1].xyz + down.z * m.rows[2].xyz;
                normal = normalize(normal - (to_right * lean.x + to_down * lean.y) * m.half_size);
            }
            a *= here.x;
        }
        if (a <= 0.0) continue;
        has_changed = true;
        if (m.kind == CRACK || m.kind == SCRATCH) {
            color *= 1.0 - (m.kind == CRACK ? 0.85 : 0.35) * a;
            shine.a *= 1.0 - 0.5 * a;
        } else if (m.kind == HOLE) {
            float middle = 1.0 - smoothstep(0.1, 0.32, length(uv));
            color = mix(color, mix(color * 1.25 + 0.03, vec3(0.004), middle), a);
            metal *= 1.0 - a;
            shine.a *= 1.0 - 0.8 * middle * a;
        } else if (m.kind == PUDDLE) {
            // Water lies only on what is level. Around it things are wet and darker.
            a *= smoothstep(0.8, 0.95, bent.y);
            color *= mix(vec3(1), m.color * 0.3, a);
            rough = mix(rough, 0.05, a);
            normal = normalize(mix(normal, vec3(0, 1, 0), a));
        } else {
            color = mix(color, paint, a);
            if (m.kind == SPLAT) { rough = mix(rough, 0.28, a); metal *= 1.0 - a; }
            if (m.kind == DIRT) { rough = mix(rough, 0.95, a); metal *= 1.0 - a; }
        }
        shine.rgb += paint * (max(m.glow, 0.0) * a);
    }
    // Dust that fell lies on what is level, and doesn't wash walls pale: drifts and thin places, grains at the edges, and never so
    // much that the floor is gone. Other dirt stays wherever a game puts it.
    float level = smoothstep(0.25, 0.72, bent.y);
    if (dust.a > 0.0 && level > 0.0) {
        float drift = grain_noise(at.xz * 1.7 + 3.3).x + 0.5 * grain_noise(at.xz * 6.0).x, grains = grain_seen(60.0, wide);
        if (grains > 0.0) grains *= 0.6 * grain_noise(at.xz * 60.0).x + 0.8 * grain_noise(at.xz * 170.0).x * grain_seen(170.0, wide);
        float a = smoothstep(0.1, 0.8, min(dust.a, 0.7) * 1.35 + (0.4 * drift + 0.3 * grains) * smoothstep(0.0, 0.2, dust.a)) * 0.78 * level;
        color = mix(color, dust.rgb / dust.a * (0.85 + 0.5 * grains + 0.25 * drift), a);
        rough = mix(rough, 0.95, a);
        metal *= 1.0 - a;
    }
    if (!has_changed) return;
    imageStore(images[push.color], pixel, vec4(sqrt(color), metal));
    imageStore(images[push.normal], pixel, vec4(normal, rough));
    imageStore(images[push.glow], pixel, shine);
}
