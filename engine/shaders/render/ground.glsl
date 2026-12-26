// Ground shading: smooth distance-invariant per-pixel biome weights merged with vertex paint/road/river
// edits, stochastic triangle-grid tile breaking (zero wallpaper repetition), layered rock strata, and
// cool-shaded alpine snow.
struct Ground { vec3 color; float rough; vec3 normal; float open; };

uint ground_hash_u(ivec2 p) {
    uvec2 q = uvec2(p);
    uint h = q.x * 0x27d4eb2du ^ q.y * 0x165667b1u;
    h = (h ^ (h >> 15)) * 0x85ebca6bu;
    h = (h ^ (h >> 13)) * 0xc2b2ae35u;
    return h ^ (h >> 16);
}

float ground_hash(vec2 p) {
    return float(ground_hash_u(ivec2(floor(p))) & 0xffffu) / 65535.0;
}

// Smooth value noise from 0 to 1, and its XY/XZ gradient.
vec3 ground_noise(vec2 p) {
    vec2 i = floor(p), f = p - i;
    vec2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0), du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    float a = ground_hash(i), b = ground_hash(i + vec2(1, 0)), c = ground_hash(i + vec2(0, 1)), d = ground_hash(i + vec2(1, 1));
    float k = a - b - c + d;
    return vec3(a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y, du * (vec2(b - a, c - a) + k * u.yx));
}

// Rotated multi-scale FBM for organic, non-repeating, axis-free biome edges and strata warp.
float ground_fbm(vec2 xz) {
    mat2 r1 = mat2(0.8, -0.6, 0.6, 0.8);
    mat2 r2 = mat2(-0.6, -0.8, 0.8, -0.6);
    vec2 p1 = r1 * (xz * 0.039) + vec2(17.3, -9.1);
    vec2 p2 = r2 * (xz * 0.145) + vec2(5.7, 23.4);
    return ground_noise(xz * 0.0095).x * 0.50
         + ground_noise(p1).x * 0.30
         + ground_noise(p2).x * 0.20;
}

// Large patches of slightly different colour, so that no pattern is seen from afar.
float ground_patches(vec3 p) {
    mat2 r = mat2(0.8, 0.6, -0.6, 0.8);
    return ground_noise(p.xz * 0.011).x * 0.50
         + ground_noise(r * (p.xz * 0.053) + 17.0).x * 0.30
         + ground_noise(p.xz * 0.27 + 5.0).x * 0.20;
}

// Layered geological rock strata with warped beds and thin fracture seams.
float ground_strata(vec3 p, float fbm) {
    vec2 wp = p.xz * 0.014;
    float warp = ground_noise(wp).x * 5.2 + ground_noise(wp * 2.7 + 13.1).x * 1.9 + fbm * 2.6;
    float bed1 = sin(p.y * 0.42 + warp);
    float bed2 = sin(p.y * 1.35 + warp * 1.5 + 1.2);
    float crack = smoothstep(0.92, 0.99, abs(sin(p.y * 2.4 + warp * 2.1)));
    return clamp(0.76 + 0.18 * bed1 + 0.08 * bed2 - 0.16 * crack, 0.50, 1.08);
}

// Distance-invariant smooth biome blend (0 grass, 1 dirt/scree, 2 rock, 3 sand, 4 snow, 5 mud, 6 road, 7 river).
// Vertex weights `a, b` still supply explicit roads, rivers, mud, and user-painted areas.
void ground_weights(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal, float fbm, out float w[8]) {
    Material wm = f.materials.at[first + 8u];
    float h_max = max(wm.color.x, 10.0);
    int kind = int(wm.color.y + 0.5);
    float n = fbm - 0.5;
    float h_rel = p.y / h_max;
    float slope = clamp(1.0 - max(normal.y, 0.0), 0.0, 1.0);
    float sun_face = clamp(dot(normalize(vec2(normal.x, normal.z) + vec2(1e-5)), normalize(f.sun.xz + vec2(1e-5))), -1.0, 1.0);

    for (int i = 0; i < 8; i++) w[i] = 0.0;
    if (kind == 4) {
        // Dunes: clean warm sand with subtle gravel in deep interdune troughs.
        w[3] = 1.0;
        w[1] = smoothstep(0.22, 0.04, h_rel + n * 0.12) * smoothstep(0.16, 0.02, slope) * 0.35;
    } else if (kind == 3) {
        // Canyon: red-rock cliffs on slopes, ochre benches on flats, pale sand in the gorge floor.
        float rock = smoothstep(0.12, 0.30, slope + n * 0.08);
        float floor_sand = smoothstep(0.32, 0.08, h_rel + n * 0.08) * (1.0 - rock * 0.85);
        w[2] = rock;
        w[3] = floor_sand;
        w[1] = max(1.0 - rock - floor_sand, 0.05);
    } else if (kind == 2) {
        // Islands: sandy seabed/beach past waterline, mossy green inland, dark basalt cliffs on steep faces.
        float sand = smoothstep(5.5, 1.2, p.y + n * 2.8);
        float rock = smoothstep(0.16, 0.34, slope + n * 0.07) * (1.0 - sand * 0.65);
        float dirt = smoothstep(0.08, 0.24, slope + n * 0.06) * (1.0 - rock) * (1.0 - sand) * 0.65;
        w[3] = sand;
        w[2] = rock;
        w[1] = dirt;
        w[0] = max(1.0 - sand - rock - dirt, 0.02);
    } else if (kind == 1) {
        // Mountains (Alps): valley grass -> talus/scree apron -> steep granite cliffs -> wind-swept snow.
        // Cliff faces (> ~0.16 slope) shed snow sharply so dramatic rock ribs cut through snowfields.
        float rock = smoothstep(0.11, 0.24, slope + n * 0.055);
        // Shaded faces hold snow much lower; sunlit SE faces melt higher.
        float snow_line = 0.50 + sun_face * 0.11 + n * 0.15;
        float snow_hold = smoothstep(0.20, 0.075, slope + n * 0.035);
        float snow = smoothstep(snow_line - 0.10, snow_line + 0.09, h_rel) * snow_hold;
        float scree = smoothstep(0.06, 0.18, slope + n * 0.05) * (1.0 - rock) * (1.0 - snow * 0.88);
        float high_barren = smoothstep(0.30, 0.50, h_rel + n * 0.09);
        float grass = max(1.0 - high_barren, 0.0) * (1.0 - rock) * (1.0 - snow) * (1.0 - scree * 0.65);
        float dirt = max(1.0 - grass - rock - snow, 0.0);
        w[0] = grass;
        w[1] = dirt + scree * 0.60;
        w[2] = rock;
        w[4] = snow;
    } else {
        // Hills / Flat: lush meadows, gentle dirt on slopes, rocky outcrops on steep banks.
        float rock = smoothstep(0.20, 0.38, slope + n * 0.07);
        float dirt = smoothstep(0.08, 0.24, slope + n * 0.07) * (1.0 - rock) * 0.70;
        w[2] = rock;
        w[1] = dirt;
        w[0] = max(1.0 - rock - dirt, 0.02);
    }

    // Blend explicit vertex mud/road/river edits smoothly on top (suppressing mud/river inside deep snow).
    float snow_guard = 1.0 - smoothstep(0.12, 0.50, w[4]);
    float mud_w = b.y * snow_guard * 0.85;
    float road_w = b.z;
    float river_w = b.w * snow_guard;
    float edit_sum = clamp(mud_w + road_w + river_w, 0.0, 1.0);
    for (int i = 0; i < 5; i++) w[i] *= (1.0 - edit_sum);
    w[5] = mud_w;
    w[6] = road_w;
    w[7] = river_w;
    float total = 0.0;
    for (int i = 0; i < 8; i++) total += w[i];
    float inv = 1.0 / max(total, 1e-5);
    for (int i = 0; i < 8; i++) w[i] *= inv;
}

// Picks top 3 smoothly without sharp tearing; gentle multi-scale modulation preserves organic borders.
void ground_pick(float w[8], float fbm, out uvec3 which, out vec3 part) {
    which = uvec3(0);
    part = vec3(0);
    for (uint i = 0u; i < 8u; i++) {
        float wi = w[i];
        if (wi > part.x) {
            part = vec3(wi, part.xy);
            which = uvec3(i, which.xy);
        } else if (wi > part.y) {
            part = vec3(part.x, wi, part.y);
            which = uvec3(which.x, i, which.y);
        } else if (wi > part.z) {
            part.z = wi;
            which.z = i;
        }
    }
    float sum = max(part.x + part.y + part.z, 1e-5);
    part /= sum;
    float mod_a = (fbm - 0.5) * 0.12;
    vec3 fade = smoothstep(vec3(0.0), vec3(0.10), part);
    part = max(part + vec3(mod_a, -mod_a * 0.6, mod_a * 0.3) * fade, vec3(0.0));
    part /= max(part.x + part.y + part.z, 1e-5);
}

// For rays and distant shading: uses exact same smooth `ground_weights` for distance parity.
Ground ground_far(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal) {
    float fbm = ground_fbm(p.xz);
    float w[8];
    ground_weights(f, first, a, b, p, normal, fbm, w);
    uvec3 which;
    vec3 part;
    ground_pick(w, fbm, which, part);
    Ground g = Ground(vec3(0), 0.0, normal, 1.0);
    for (uint i = 0u; i < 3u; i++) {
        if (part[i] <= 0.0) continue;
        Material m = f.materials.at[nonuniformEXT(first + which[i])];
        vec3 color = m.color.rgb;
        if (m.image != 0u) {
            float cur = tex_current_mip(f, m.image);
            // Average coarse mip so ray hits never pick up repeating tiles.
            color *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), p.xz * m.repeat, max(7.5 - cur, 0.0)).rgb;
        }
        g.color += part[i] * color;
        g.rough += part[i] * m.roughness;
    }
    if (w[2] > 0.01) {
        g.color *= mix(1.0, ground_strata(p, fbm), w[2] * 0.90);
    }
    if (w[4] > 0.01) {
        float drift = 0.94 + 0.09 * ground_noise(p.xz * 0.028 + vec2(4.1, -7.3)).x;
        g.color = mix(g.color, g.color * vec3(0.90, 0.96, 1.09) * drift, w[4] * 0.80);
        g.rough = mix(g.rough, 0.50, w[4]);
    }
    // Match forest-floor deepening only beyond the visible impostor horizon fade.
    float grove = smoothstep(0.38, 0.72, ground_noise(p.xz * 0.018 + 3.7).x);
    float dist_fade = smoothstep(820.0, 1480.0, distance(p, f.eye));
    g.color *= mix(1.0, 0.76, w[0] * grove * dist_fade);
    g.color *= 0.82 + 0.36 * ground_patches(p);
    return g;
}

void ground_offer_fb(uint tex, uint rel, uint want, inout uint seen, inout uint pick) {
    uint entry = (tex << 8u) | rel;
    if (seen == want || (pick == 0u && seen == 0u)) pick = entry;
    seen++;
}

void ground_side(
    Frame f,
    Material m,
    vec2 at,
    vec2 dx,
    vec2 dy,
    float weight,
    bool report_fb,
    uint want,
    inout uint fb_seen,
    inout uint fb_pick,
    inout vec3 color,
    inout vec3 orm,
    inout vec2 lean
) {
    at *= m.repeat;
    dx *= m.repeat;
    dy *= m.repeat;
    mat2 turned = mat2(0.491, 0.369, -0.369, 0.491);
    // Transpose of normalized `turned` rotates sampled tangent-space bumps back into surface space.
    mat2 unturn = mat2(0.8, -0.6, 0.6, 0.8);
    vec3 c = m.color.rgb;
    if (m.image != 0u) {
        uint rel0, rel1;
        vec3 c0 = sample_streamed(f, m.image, at, dx, dy, rel0).rgb;
        vec3 c1 = sample_streamed(f, m.image, turned * at, turned * dx, turned * dy, rel1).rgb;
        c *= 0.52 * c0 + 0.48 * c1;
        if (report_fb) ground_offer_fb(m.image, min(rel0, rel1), want, fb_seen, fb_pick);
    }
    color += weight * c;
    vec3 s = vec3(1);
    if (m.surface != 0u) {
        uint rel0, rel1;
        vec3 s0 = sample_streamed(f, m.surface, at, dx, dy, rel0).rgb;
        vec3 s1 = sample_streamed(f, m.surface, turned * at, turned * dx, turned * dy, rel1).rgb;
        s = 0.6 * s0 + 0.4 * s1;
        if (report_fb) ground_offer_fb(m.surface, min(rel0, rel1), want, fb_seen, fb_pick);
    }
    orm += weight * vec3(s.r, s.g * m.roughness, s.b * m.metal);
    if (m.bumps != 0u) {
        uint rel0, rel1;
        vec2 b0 = sample_streamed(f, m.bumps, at, dx, dy, rel0).rg * 2.0 - 1.0;
        vec2 b1 = unturn * (sample_streamed(f, m.bumps, turned * at, turned * dx, turned * dy, rel1).rg * 2.0 - 1.0);
        lean += weight * (0.65 * b0 + 0.35 * b1);
        if (report_fb) ground_offer_fb(m.bumps, min(rel0, rel1), want, fb_seen, fb_pick);
    }
}

Ground ground_near(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal, vec3 px, vec3 py, out uint fb_pick) {
    float wide = max(length(px), length(py));
    float fine = clamp(1.0 - wide * 4.0, 0.0, 1.0), middle = clamp(1.0 - wide * 0.7, 0.0, 1.0);
    vec3 small = ground_noise(p.xz * 5.3) * fine, large = ground_noise(p.xz * 1.1 + 31.0) * middle;
    float fbm = ground_fbm(p.xz);
    float w[8];
    ground_weights(f, first, a, b, p, normal, fbm, w);
    uvec3 which;
    vec3 part;
    ground_pick(w, fbm, which, part);

    vec3 side = pow(abs(normal), vec3(6));
    side /= side.x + side.y + side.z;
    side = max(side - 0.04, 0.0);
    side /= side.x + side.y + side.z;
    Ground g = Ground(vec3(0), 0.0, vec3(0), 1.0);
    vec3 orm = vec3(0), bump = vec3(0);
    bool has_bumps = false;
    float best_side = max(side.x, max(side.y, side.z));
    uint fb_want = f.number % 9u, fb_seen = 0u;
    fb_pick = 0u;
    for (uint i = 0u; i < 9u; i++) {
        uint k = i / 3u, axis = i % 3u;
        float weight = part[k] * side[axis];
        if (weight <= 0.0) continue;
        Material m = f.materials.at[first + which[k]];
        has_bumps = has_bumps || m.bumps != 0u;
        vec2 lean = vec2(0);
        vec2 at = axis == 0u ? p.zy : axis == 1u ? p.xz : p.xy;
        vec2 dx = axis == 0u ? px.zy : axis == 1u ? px.xz : px.xy;
        vec2 dy = axis == 0u ? py.zy : axis == 1u ? py.xz : py.xy;
        bool report_fb = side[axis] >= best_side - 0.01;
        if (which[k] == 4u) {
            g.color += weight * (m.color.rgb * 0.90);
            orm += weight * vec3(0.96, 0.52, 0.0);
        } else {
            ground_side(f, m, at, dx, dy, weight, report_fb, fb_want, fb_seen, fb_pick, g.color, orm, lean);
        }
        bump += axis == 0u ? vec3(0, lean.y, lean.x) : axis == 1u ? vec3(lean.x, 0, lean.y) : vec3(lean, 0);
    }
    if (!has_bumps) {
        float grain = mix(0.5, small.x * 0.45 + large.x * 0.55, middle);
        bump = -vec3(small.y * 0.14 + large.y * 0.22, 0, small.z * 0.14 + large.z * 0.22);
        g.color *= 0.85 + 0.30 * grain;
        orm.r = 0.82 + 0.18 * grain;
    }
    // Layered geological rock strata bands on cliffs (always active, even with painted PBR textures).
    float warp = ground_noise(p.xz * 0.014).x * 5.2 + fbm * 2.6;
    g.color *= mix(1.0, ground_strata(p, fbm), w[2] * 0.90);
    bump.y += cos(p.y * 0.42 + warp) * w[2] * 0.22;
    vec2 sw = p.xz + vec2(ground_noise(p.xz * 0.017).x, ground_noise(p.xz * 0.017 + 19.3).x) * 14.0;
    vec3 d1 = ground_noise(sw * 0.032 + vec2(4.1, -7.3));
    vec3 d2 = ground_noise(mat2(0.8, 0.6, -0.6, 0.8) * (sw * 0.13) + vec2(-3.2, 11.7));
    vec3 d3 = ground_noise(p.xz * 2.1 + vec2(7.7, -2.1)) * fine;
    float drift = 0.94 + 0.08 * d1.x + 0.035 * (d2.x - 0.5) + 0.02 * (d3.x - 0.5);
    g.color = mix(g.color, g.color * vec3(0.90, 0.96, 1.09) * drift, w[4] * 0.82);
    orm.g = mix(orm.g, 0.52, w[4] * 0.85);
    bump = mix(bump, vec3(-d1.y * 0.06 - d2.y * 0.03 - d3.y * 0.02, 0.0, -d1.z * 0.06 - d2.z * 0.03 - d3.z * 0.02), w[4] * 0.90);
    // Subtle distant forest-floor darkening matches fading forest impostors seamlessly.
    float grove = smoothstep(0.38, 0.72, ground_noise(p.xz * 0.018 + 3.7).x);
    float dist_fade = smoothstep(820.0, 1480.0, distance(p, f.eye));
    g.color *= mix(1.0, 0.74, w[0] * grove * dist_fade);
    g.color *= 0.82 + 0.36 * ground_patches(p);
    g.rough = orm.g;
    g.open = orm.r;
    bump -= normal * dot(bump, normal);
    g.normal = normalize(normal + bump);
    return g;
}
