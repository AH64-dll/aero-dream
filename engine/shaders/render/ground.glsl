// Ground shading: smooth distance-invariant per-pixel biome weights merged with vertex paint/road/river
// edits, multi-scale noise blending (zero torn-paper borders), layered rock strata, and cool-shaded snow.
struct Ground { vec3 color; float rough; vec3 normal; float open; };

float ground_hash(vec2 p) {
    uvec2 q = uvec2(ivec2(p));
    uint h = q.x * 0x27d4eb2du ^ q.y * 0x165667b1u;
    h = (h ^ (h >> 15)) * 0x85ebca6bu;
    return float((h ^ (h >> 13)) & 0xffffu) / 65535.0;
}

// Smooth value noise from 0 to 1, and its XY/XZ gradient.
vec3 ground_noise(vec2 p) {
    vec2 i = floor(p), f = p - i;
    vec2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0), du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    float a = ground_hash(i), b = ground_hash(i + vec2(1, 0)), c = ground_hash(i + vec2(0, 1)), d = ground_hash(i + vec2(1, 1));
    float k = a - b - c + d;
    return vec3(a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y, du * (vec2(b - a, c - a) + k * u.yx));
}

// Smooth multi-scale FBM for organic, non-repeating biome edges and strata warp.
float ground_fbm(vec2 xz) {
    return ground_noise(xz * 0.011).x * 0.50
         + ground_noise(xz * 0.043 + 17.3).x * 0.30
         + ground_noise(xz * 0.175 + 5.7).x * 0.20;
}

// Large patches of slightly different colour, so that no pattern is seen from afar.
float ground_patches(vec3 p) {
    return ground_noise(p.xz * 0.013).x * 0.5 + ground_noise(p.xz * 0.061 + 17.0).x * 0.3 + ground_noise(p.xz * 0.31 + 5.0).x * 0.2;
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
        float rock = smoothstep(0.14, 0.34, slope + n * 0.09);
        float floor_sand = smoothstep(0.32, 0.08, h_rel + n * 0.08) * (1.0 - rock * 0.85);
        w[2] = rock;
        w[3] = floor_sand;
        w[1] = max(1.0 - rock - floor_sand, 0.05);
    } else if (kind == 2) {
        // Islands: sandy seabed/beach past waterline, mossy green inland, dark basalt cliffs on steep faces.
        float sand = smoothstep(5.5, 1.2, p.y + n * 2.8);
        float rock = smoothstep(0.18, 0.38, slope + n * 0.08) * (1.0 - sand * 0.65);
        float dirt = smoothstep(0.10, 0.28, slope + n * 0.06) * (1.0 - rock) * (1.0 - sand) * 0.65;
        w[3] = sand;
        w[2] = rock;
        w[1] = dirt;
        w[0] = max(1.0 - sand - rock - dirt, 0.02);
    } else if (kind == 1) {
        // Mountains (Alps): valley grass -> dirt/scree apron -> layered granite cliffs -> smooth snow line.
        float rock = smoothstep(0.14, 0.30, slope + n * 0.07);
        // Shaded faces hold snow much lower; sunlit SE faces melt higher.
        float snow_line = 0.50 + sun_face * 0.11 + n * 0.16;
        float snow = smoothstep(snow_line - 0.11, snow_line + 0.10, h_rel)
                   * smoothstep(0.28, 0.10, slope + n * 0.04);
        float scree = smoothstep(0.08, 0.22, slope + n * 0.06) * (1.0 - rock) * (1.0 - snow * 0.85);
        float high_barren = smoothstep(0.32, 0.54, h_rel + n * 0.10);
        float grass = max(1.0 - high_barren, 0.0) * (1.0 - rock) * (1.0 - snow) * (1.0 - scree * 0.6);
        float dirt = max(1.0 - grass - rock - snow, 0.0);
        w[0] = grass;
        w[1] = dirt + scree * 0.55;
        w[2] = rock;
        w[4] = snow;
    } else {
        // Hills / Flat: lush meadows, gentle dirt on slopes, rocky outcrops on steep banks.
        float rock = smoothstep(0.22, 0.42, slope + n * 0.08);
        float dirt = smoothstep(0.08, 0.26, slope + n * 0.08) * (1.0 - rock) * 0.72;
        w[2] = rock;
        w[1] = dirt;
        w[0] = max(1.0 - rock - dirt, 0.02);
    }

    // Blend explicit vertex mud/road/river edits smoothly on top (suppressing mud/river inside deep snow).
    float snow_guard = 1.0 - smoothstep(0.15, 0.55, w[4]);
    float mud_w = b.y * snow_guard * 0.85;
    float road_w = b.z;
    float river_w = b.w * snow_guard;
    float edit_sum = clamp(mud_w + road_w + river_w, 0.0, 1.0);
    for (int i = 0; i < 5; i++) w[i] *= (1.0 - edit_sum);
    w[5] = mud_w;
    w[6] = road_w;
    w[7] = river_w;
    // Normalize softly.
    float total = 0.0;
    for (int i = 0; i < 8; i++) total += w[i];
    float inv = 1.0 / max(total, 1e-5);
    for (int i = 0; i < 8; i++) w[i] *= inv;
}

// Picks top 3 smoothly without sharp `sin(phase)` tearing; gentle height modulation keeps natural transitions.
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
    // Gentle linear-sum modulation (zero abrupt cutoff!) produces smooth painterly borders at every distance.
    float sum = max(part.x + part.y + part.z, 1e-5);
    part /= sum;
    float mod_a = (fbm - 0.5) * 0.14;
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
        Material m = f.materials.at[first + which[i]];
        vec3 color = m.color.rgb;
        if (m.image != 0u) {
            float cur = tex_current_mip(f, m.image);
            color *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), p.xz * m.repeat, max(7.0 - cur, 0.0)).rgb;
        }
        g.color += part[i] * color;
        g.rough += part[i] * m.roughness;
    }
    // Layered strata darkening on rock slopes and cool-blue subtle shading tint on snow.
    float rock_w = w[2];
    if (rock_w > 0.01) {
        float warp = ground_noise(p.xz * 0.021).x * 4.5 + fbm * 2.5;
        float strata = 0.78 + 0.22 * sin(p.y * 0.62 + warp) * (0.65 + 0.35 * sin(p.y * 1.9 + warp * 1.7));
        g.color *= mix(1.0, strata, rock_w * 0.85);
    }
    if (w[4] > 0.01) {
        // Fresh alpine snow reads crisp and cool-blue in indirect/shaded faces.
        g.color = mix(g.color, g.color * vec3(0.92, 0.98, 1.08), w[4] * 0.75);
        g.rough = mix(g.rough, 0.52, w[4]);
    }
    // Subtle distant forest-floor canopy deepening blends receding forests into grassy hillsides.
    float grove = smoothstep(0.38, 0.72, ground_noise(p.xz * 0.018 + 3.7).x);
    float dist_fade = smoothstep(320.0, 1150.0, distance(p, f.eye));
    g.color *= mix(1.0, 0.74, w[0] * grove * dist_fade);
    g.color *= 0.80 + 0.40 * ground_patches(p);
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
    mat2 turned = mat2(0.2, 0.13, -0.13, 0.2);
    // Transpose of normalized `turned` rotates sampled tangent-space bumps back into surface space.
    mat2 unturn = mat2(0.8384436, -0.5449883, 0.5449883, 0.8384436);
    vec3 c = m.color.rgb;
    if (m.image != 0u) {
        uint rel0, rel1;
        vec3 c0 = sample_streamed(f, m.image, at, dx, dy, rel0).rgb;
        vec3 c1 = sample_streamed(f, m.image, turned * at, turned * dx, turned * dy, rel1).rgb;
        c *= 0.6 * c0 + 0.4 * c1;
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
        ground_side(f, m, at, dx, dy, weight, report_fb, fb_want, fb_seen, fb_pick, g.color, orm, lean);
        bump += axis == 0u ? vec3(0, lean.y, lean.x) : axis == 1u ? vec3(lean.x, 0, lean.y) : vec3(lean, 0);
    }
    if (!has_bumps) {
        float grain = mix(0.5, small.x * 0.45 + large.x * 0.55, middle);
        bump = -vec3(small.y * 0.14 + large.y * 0.22, 0, small.z * 0.14 + large.z * 0.22);
        g.color *= 0.85 + 0.30 * grain;
        orm.r = 0.82 + 0.18 * grain;
    }
    // Layered geological rock strata bands on cliffs (always active, even with painted PBR textures).
    if (w[2] > 0.01) {
        float warp = ground_noise(p.xz * 0.021).x * 4.5 + fbm * 2.5;
        float strata = 0.76 + 0.24 * sin(p.y * 0.62 + warp) * (0.65 + 0.35 * sin(p.y * 1.9 + warp * 1.7));
        g.color *= mix(1.0, strata, w[2] * 0.85);
        bump.y += cos(p.y * 0.62 + warp) * w[2] * 0.18;
    }
    // Smooth bright snow with cool-blue shaded undertone (low bumpiness so crests look wind-swept).
    if (w[4] > 0.01) {
        g.color = mix(g.color, g.color * vec3(0.92, 0.98, 1.08), w[4] * 0.75);
        orm.g = mix(orm.g, 0.50, w[4] * 0.8);
        bump *= (1.0 - w[4] * 0.72);
    }
    // Subtle distant forest-floor darkening matches fading forest impostors seamlessly.
    float grove = smoothstep(0.38, 0.72, ground_noise(p.xz * 0.018 + 3.7).x);
    float dist_fade = smoothstep(320.0, 1150.0, distance(p, f.eye));
    g.color *= mix(1.0, 0.74, w[0] * grove * dist_fade);
    g.color *= 0.80 + 0.40 * ground_patches(p);
    g.rough = orm.g;
    g.open = orm.r;
    bump -= normal * dot(bump, normal);
    g.normal = normalize(normal + bump);
    return g;
}
