// Ground shading: height-blended crisp borders driven by eroded heightfield weights (slope, height,
// flow, curvature, scree) + per-pixel normal/relief, non-periodic geological strata & fractures,
// near-eye parallax relief, forest-floor leaf litter/twigs, and sun-projected far tree shadows.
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

// Smooth quintic value noise from 0 to 1, and its XZ gradient.
vec3 ground_noise(vec2 p) {
    vec2 i = floor(p), f = p - i;
    vec2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0), du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    float a = ground_hash(i), b = ground_hash(i + vec2(1, 0));
    float c = ground_hash(i + vec2(0, 1)), d = ground_hash(i + vec2(1, 1));
    float k = a - b - c + d;
    return vec3(a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y, du * (vec2(b - a, c - a) + k * u.yx));
}

// Rotated multi-scale FBM for organic, non-repeating, axis-free biome edges and rock bedding.
float ground_fbm(vec2 xz) {
    mat2 r1 = mat2(0.8, -0.6, 0.6, 0.8);
    mat2 r2 = mat2(-0.6, -0.8, 0.8, -0.6);
    vec2 p1 = r1 * (xz * 0.043) + vec2(17.3, -9.1);
    vec2 p2 = r2 * (xz * 0.165) + vec2(5.7, 23.4);
    return ground_noise(xz * 0.011).x * 0.48
         + ground_noise(p1).x * 0.30
         + ground_noise(p2).x * 0.22;
}

// High-frequency ground variation so soil, scree, and grass never look flat or repetitive.
float ground_patches(vec3 p) {
    mat2 r = mat2(0.8, 0.6, -0.6, 0.8);
    return ground_noise(p.xz * 0.013).x * 0.45
         + ground_noise(r * (p.xz * 0.061) + 17.0).x * 0.32
         + ground_noise(p.xz * 0.31 + 5.0).x * 0.23;
}

// Non-periodic layered geological bedding & vertical joint cracks (zero uniform rib-cage stripes).
vec3 ground_strata_info(vec3 p, int kind, float fbm, out float bump_y, out float crack_m) {
    vec2 wp = p.xz * 0.0085;
    // Gentle regional geological dip keeps beds coherent across cliffs while tilting naturally.
    float dip = ground_noise(wp).x * 9.5 + ground_noise(wp * 2.9 + 13.1).x * 3.1 + fbm * 2.2;
    float y = p.y + dip;
    // Non-periodic bed lookup along warped height.
    vec3 b0 = ground_noise(vec2(y * 0.16, 1.3));
    vec3 b1 = ground_noise(vec2(y * 0.44 + b0.x * 0.8, 4.7));
    vec3 b2 = ground_noise(vec2(y * 1.15 - b1.x * 0.5, 9.2));
    float bed = b0.x * 0.52 + b1.x * 0.31 + b2.x * 0.17;
    // Thin horizontal bedding seams where softer rock recesses under harder cap ledges.
    float seam = smoothstep(0.06, 0.0, abs(b1.x - 0.50)) * 0.65
               + smoothstep(0.05, 0.0, abs(b2.x - 0.48)) * 0.45;
    // Near-vertical fracture joints and desert-varnish streaks running downhill along cliffs.
    vec2 cliff_u = vec2(p.x * 0.11 + p.z * 0.09, y * 0.045);
    float j0 = ground_noise(cliff_u + vec2(3.1, 7.4)).x;
    float j1 = ground_noise(cliff_u * 2.7 + vec2(-5.2, 2.8)).x;
    float v_crack = smoothstep(0.065, 0.0, abs(j0 - 0.5)) * 0.60 + smoothstep(0.045, 0.0, abs(j1 - 0.5)) * 0.35;
    crack_m = clamp(seam + v_crack, 0.0, 1.0);
    bump_y = (b0.y * 0.16 + b1.y * 0.44 + b2.y * 1.15) * 0.55 - seam * 0.35;

    if (kind == 3) {
        // Canyon sandstone: rich terracotta, burnt ochre, dusty rose, pale buff, dark ironstone & varnish.
        vec3 buff = vec3(1.18, 1.02, 0.78);
        vec3 terra = vec3(0.96, 0.68, 0.48);
        vec3 rust = vec3(0.72, 0.42, 0.28);
        vec3 varnish = vec3(0.48, 0.36, 0.32);
        vec3 c = mix(rust, terra, smoothstep(0.20, 0.54, bed));
        c = mix(c, buff, smoothstep(0.58, 0.86, bed));
        float streak = smoothstep(0.54, 0.80, ground_noise(vec2(p.x * 0.065 + p.z * 0.052, p.y * 0.012)).x);
        c = mix(c, varnish, streak * 0.44);
        return c * (1.0 - crack_m * 0.44);
    }
    // Alpine granite / basalt: jagged anisotropic shattered rock (zero rounded grid lines or stripes).
    vec2 g_warp = vec2(ground_noise(p.xz * 0.021).x, ground_noise(p.xz * 0.021 + 11.7).x) * 3.8;
    vec2 g_rot = mat2(0.84, -0.54, 0.54, 0.84) * ((p.xz + g_warp) * 0.048 + vec2(p.y * 0.058, -p.y * 0.024));
    vec2 g_rot2 = mat2(-0.62, -0.78, 0.78, -0.62) * (g_rot * 2.4 + vec2(7.1, -3.4));
    float blk0 = ground_noise(g_rot).x;
    float blk1 = ground_noise(g_rot2).x;
    float blk2 = ground_noise(g_rot2 * 2.7 + vec2(-2.9, 5.3)).x;
    float blk = blk0 * 0.50 + blk1 * 0.32 + blk2 * 0.18;
    float g_crack = smoothstep(0.052, 0.0, abs(blk1 - 0.50)) * 0.42
                  + smoothstep(0.045, 0.0, abs(blk2 - 0.48)) * 0.30;
    bump_y = (blk0 - 0.5) * 0.34 + (blk1 - 0.5) * 0.24 - g_crack * 0.28;
    crack_m = clamp(g_crack + v_crack * 0.45, 0.0, 1.0);
    vec3 dark_rock = vec3(0.64, 0.67, 0.73);
    vec3 mid_rock = vec3(0.94, 0.97, 1.04);
    vec3 pale_rock = vec3(1.18, 1.17, 1.13);
    vec3 c = mix(dark_rock, mid_rock, smoothstep(0.24, 0.62, blk * 0.82 + bed * 0.18));
    c = mix(c, pale_rock, smoothstep(0.66, 0.90, blk));
    return c * (1.0 - crack_m * 0.30);
}

// Samples compact canopy RG8 map (R = straight-down leaf litter/humus, G = sun-projected far shadow).
vec2 sample_canopy(Frame f, uint first, vec3 p) {
    Material wm = f.materials.at[first + 8u];
    if (wm.image == 0u || wm.repeat.y < 0.5) return vec2(0.0);
    vec2 uv = (p.xz - wm.color.zw) * wm.repeat.x;
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) return vec2(0.0);
    return textureLod(sampler2D(textures[nonuniformEXT(wm.image)], samplers[SMOOTH_CLAMP]), uv, 0.0).rg;
}

// Combines eroded heightfield vertex weights (slope, flow, curvature, deposit, aspect) with
// per-pixel normal/height detail so borders follow gullies, arêtes, and talus fans tightly.
void ground_weights(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal, float fbm, out float w[8], out int kind) {
    Material wm = f.materials.at[first + 8u];
    float h_max = max(wm.color.x, 10.0);
    kind = int(wm.color.y + 0.5);
    float n = fbm - 0.5;
    float h_rel = p.y / h_max;
    float slope = clamp(1.0 - max(normal.y, 0.0), 0.0, 1.0);
    float sun_face = clamp(dot(normalize(vec2(normal.x, normal.z) + vec2(1e-5)), normalize(f.sun.xz + vec2(1e-5))), -1.0, 1.0);

    float px_w[8];
    for (int i = 0; i < 8; i++) px_w[i] = 0.0;
    if (kind == 4) {
        px_w[3] = 1.0;
        px_w[1] = smoothstep(0.20, 0.04, h_rel + n * 0.10) * smoothstep(0.14, 0.02, slope) * 0.35;
    } else if (kind == 3) {
        // Canyon: crisp sandstone rock cliffs vs ochre scree/benches vs sandy floor.
        float rock = smoothstep(0.11, 0.22, slope + n * 0.045);
        float floor_sand = smoothstep(0.28, 0.09, h_rel + n * 0.06) * (1.0 - rock * 0.90);
        px_w[2] = rock;
        px_w[3] = floor_sand;
        px_w[1] = max(1.0 - rock - floor_sand, 0.04);
    } else if (kind == 2) {
        float sand = smoothstep(5.0, 1.4, p.y + n * 2.0);
        float rock = smoothstep(0.15, 0.27, slope + n * 0.045) * (1.0 - sand * 0.72);
        float dirt = smoothstep(0.08, 0.19, slope + n * 0.04) * (1.0 - rock) * (1.0 - sand) * 0.65;
        px_w[3] = sand;
        px_w[2] = rock;
        px_w[1] = dirt;
        px_w[0] = max(1.0 - sand - rock - dirt, 0.02);
    } else if (kind == 1) {
        // Mountains: sharp granite cliffs cut through high snow pockets; scree forms below cliffs.
        float rock = smoothstep(0.12, 0.21, slope + n * 0.038);
        float snow_line = 0.44 + sun_face * 0.11 + n * 0.10;
        float snow_hold = smoothstep(0.21, 0.095, slope + n * 0.028);
        float snow = smoothstep(snow_line - 0.055, snow_line + 0.045, h_rel) * snow_hold;
        float scree = smoothstep(0.065, 0.145, slope + n * 0.035) * (1.0 - rock) * (1.0 - snow * 0.92);
        float high_barren = smoothstep(0.32, 0.46, h_rel + n * 0.07);
        float grass = max(1.0 - high_barren, 0.0) * (1.0 - rock) * (1.0 - snow) * (1.0 - scree * 0.75);
        float dirt = max(1.0 - grass - rock - snow, 0.0);
        px_w[0] = grass;
        px_w[1] = dirt + scree * 0.70;
        px_w[2] = rock;
        px_w[4] = snow;
    } else {
        float rock = smoothstep(0.18, 0.30, slope + n * 0.05);
        float dirt = smoothstep(0.085, 0.19, slope + n * 0.05) * (1.0 - rock) * 0.72;
        px_w[2] = rock;
        px_w[1] = dirt;
        px_w[0] = max(1.0 - rock - dirt, 0.02);
    }

    // Blend CPU eroded-field curvature/flow/scree weights (`a, b`) with crisp per-pixel normal weights.
    float cpu_w[8] = float[8](a.x, a.y, a.z, a.w, b.x, b.y, b.z, b.w);
    float mix_cpu = (kind == 1 || kind == 3) ? 0.38 : 0.25;
    for (int i = 0; i < 5; i++) w[i] = mix(px_w[i], cpu_w[i], mix_cpu);

    // Explicit mud/road/river edits win cleanly on top (keeping high snow clear of mud).
    float snow_guard = 1.0 - smoothstep(0.18, 0.52, w[4]);
    float mud_w = b.y * snow_guard * 0.90;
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

// Height-blended selection: breaks borders with material heights (snow fills crevices, grass grows in
// cracks, rock ledges burst cleanly out) for crisp cm-to-metre transitions instead of 20 m mush.
void ground_pick_height(float w[8], vec3 p, float fbm, out uvec3 which, out vec3 part) {
    float g_fine = ground_noise(p.xz * 2.3 + vec2(3.1, -7.2)).x;
    float g_med = ground_noise(p.xz * 0.48 + vec2(-9.4, 5.1)).x;
    float g_ledge = ground_noise(vec2(p.y * 0.55 + fbm * 2.4, p.x * 0.09 + p.z * 0.08)).x;
    float mh[8];
    mh[0] = 0.25 + 0.45 * g_med + 0.30 * g_fine;     // grass tufts in soil seams
    mh[1] = 0.18 + 0.42 * g_med + 0.40 * g_fine;     // gravel & scree stones
    mh[2] = 0.34 + 0.48 * g_ledge + 0.18 * g_fine;   // rock ledges & boulders pop out sharply
    mh[3] = 0.30 + 0.30 * g_med + 0.15 * g_fine;     // sand ripples
    mh[4] = 0.22 + 0.36 * g_med + 0.12 * g_fine;     // snow settles into low gaps first
    mh[5] = 0.20 + 0.25 * g_fine;                    // wet mud low spots
    mh[6] = 0.42 + 0.20 * g_fine;                    // packed road
    mh[7] = 0.16 + 0.24 * g_fine;                    // river cobbles

    // Score each material by weight + height relief; select top 3 and sharpen within a tight depth.
    float scores[8];
    which = uvec3(0);
    vec3 best_s = vec3(-1e5);
    for (uint i = 0u; i < 8u; i++) {
        float sc = w[i] > 0.004 ? w[i] + mh[i] * 0.26 : -1.0;
        scores[i] = sc;
        if (sc > best_s.x) {
            best_s = vec3(sc, best_s.xy);
            which = uvec3(i, which.xy);
        } else if (sc > best_s.y) {
            best_s = vec3(best_s.x, sc, best_s.y);
            which = uvec3(which.x, i, which.y);
        } else if (sc > best_s.z) {
            best_s.z = sc;
            which.z = i;
        }
    }
    const float DEPTH = 0.095;
    float floor_s = best_s.x - DEPTH;
    part = max(best_s - vec3(floor_s), vec3(0.0));
    float sum = part.x + part.y + part.z;
    part = sum > 1e-5 ? part / sum : vec3(1.0, 0.0, 0.0);
}

// Distance-invariant far ground shading used by rays (reflections, GI) so rays match raster cleanly.
Ground ground_far(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal) {
    float fbm = ground_fbm(p.xz);
    float w[8];
    int kind;
    ground_weights(f, first, a, b, p, normal, fbm, w, kind);
    uvec3 which;
    vec3 part;
    ground_pick_height(w, p, fbm, which, part);
    Ground g = Ground(vec3(0), 0.0, normal, 1.0);
    for (uint i = 0u; i < 3u; i++) {
        if (part[i] <= 0.0) continue;
        Material m = f.materials.at[nonuniformEXT(first + which[i])];
        vec3 color = m.color.rgb;
        if (m.image != 0u) {
            float cur = tex_current_mip(f, m.image);
            color *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), p.xz * m.repeat, max(7.5 - cur, 0.0)).rgb;
        }
        g.color += part[i] * color;
        g.rough += part[i] * m.roughness;
    }
    float dummy_by, dummy_cr;
    vec3 strata = ground_strata_info(p, kind, fbm, dummy_by, dummy_cr);
    g.color *= mix(vec3(1.0), strata, w[2] * 0.92);
    if (w[4] > 0.01) {
        float drift = 0.94 + 0.09 * ground_noise(p.xz * 0.028 + vec2(4.1, -7.3)).x;
        g.color = mix(g.color, g.color * vec3(0.90, 0.96, 1.09) * drift, w[4] * 0.80);
        g.rough = mix(g.rough, 0.48, w[4]);
    }
    vec2 canopy = sample_canopy(f, first, p);
    float dist = distance(p, f.eye);
    vec3 litter_col = vec3(0.068, 0.052, 0.032);
    g.color = mix(g.color, litter_col, canopy.x * w[0] * 0.58);
    // Far tree sun shadow fades in smoothly past ray-shadow range (~70..112 m).
    float far_sh = canopy.y * smoothstep(70.0, 112.0, dist);
    g.color *= 1.0 - far_sh * 0.52;
    g.color *= 0.84 + 0.32 * ground_patches(p);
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

// Micro relief height used for cheap 4-step parallax occlusion within 14 m of the eye.
float ground_micro_h(vec2 xz) {
    return ground_noise(xz * 3.8).x * 0.55
         + ground_noise(xz * 11.5 + vec2(4.2, -2.7)).x * 0.30
         + ground_noise(xz * 26.0 - vec2(1.9, 6.4)).x * 0.15;
}

Ground ground_near(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal, vec3 px, vec3 py, out uint fb_pick) {
    float dist = distance(p, f.eye);
    float wide = max(length(px), length(py));
    float fine = clamp(1.0 - wide * 3.2, 0.0, 1.0), middle = clamp(1.0 - wide * 0.65, 0.0, 1.0);

    // Near-eye 4-step parallax relief (fades smoothly 0..14 m) gives tactile stones, soil, and moss depth.
    vec3 sp = p;
    float p_fade = smoothstep(14.0, 3.0, dist);
    if (p_fade > 0.01) {
        vec3 vdir = normalize(f.eye - p);
        vec2 step_uv = vdir.xz / max(vdir.y, 0.32) * (0.042 * p_fade);
        vec2 cur = p.xz;
        float layer_h = 1.0;
        for (int s = 0; s < 4; s++) {
            float h = ground_micro_h(cur);
            if (h >= layer_h) break;
            cur -= step_uv * 0.25;
            layer_h -= 0.25;
        }
        sp.xz = cur;
    }

    vec3 small = ground_noise(sp.xz * 5.6) * fine;
    vec3 large = ground_noise(sp.xz * 1.2 + 31.0) * middle;
    vec3 micro_peb = ground_noise(sp.xz * 14.5 - vec2(7.1, 3.4)) * p_fade;
    float fbm = ground_fbm(sp.xz);
    float w[8];
    int kind;
    ground_weights(f, first, a, b, sp, normal, fbm, w, kind);
    uvec3 which;
    vec3 part;
    ground_pick_height(w, sp, fbm, which, part);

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
        Material m = f.materials.at[nonuniformEXT(first + which[k])];
        has_bumps = has_bumps || m.bumps != 0u;
        vec2 lean = vec2(0);
        vec2 at = axis == 0u ? sp.zy : axis == 1u ? sp.xz : sp.xy;
        vec2 dx = axis == 0u ? px.zy : axis == 1u ? px.xz : px.xy;
        vec2 dy = axis == 0u ? py.zy : axis == 1u ? py.xz : py.xy;
        bool report_fb = side[axis] >= best_side - 0.01;
        ground_side(f, m, at, dx, dy, weight, report_fb, fb_want, fb_seen, fb_pick, g.color, orm, lean);
        bump += axis == 0u ? vec3(0, lean.y, lean.x) : axis == 1u ? vec3(lean.x, 0, lean.y) : vec3(lean, 0);
    }
    if (!has_bumps) {
        float grain = mix(0.5, small.x * 0.45 + large.x * 0.55, middle);
        bump = -vec3(small.y * 0.16 + large.y * 0.24, 0, small.z * 0.16 + large.z * 0.24);
        g.color *= 0.85 + 0.30 * grain;
        orm.r = 0.82 + 0.18 * grain;
    }

    // Rich non-periodic rock bedding, fractures, and large-scale ledge normal relief (2 m, 50 m, 1 km).
    float s_by = 0.0, s_crack = 0.0;
    vec3 strata_col = ground_strata_info(sp, kind, fbm, s_by, s_crack);
    g.color *= mix(vec3(1.0), strata_col, w[2] * 0.94);
    bump.y += s_by * w[2] * 0.38;
    // Large macro cliff facets so mountains read craggy even from 1 km away.
    vec3 macro_rk = ground_noise(sp.xz * 0.065 + vec2(11.3, -4.7));
    bump -= vec3(macro_rk.y, 0.0, macro_rk.z) * (w[2] * 0.42);
    orm.r = mix(orm.r, orm.r * (1.0 - s_crack * 0.45), w[2]);

    // Silky wind-swept alpine snow (replaces striped painted texture cleanly without divergent branch).
    vec2 sw = sp.xz + vec2(ground_noise(sp.xz * 0.017).x, ground_noise(sp.xz * 0.017 + 19.3).x) * 14.0;
    vec3 d1 = ground_noise(sw * 0.032 + vec2(4.1, -7.3));
    vec3 d2 = ground_noise(mat2(0.8, 0.6, -0.6, 0.8) * (sw * 0.13) + vec2(-3.2, 11.7));
    vec3 d3 = ground_noise(sp.xz * 2.1 + vec2(7.7, -2.1)) * fine;
    float drift = 0.94 + 0.08 * d1.x + 0.035 * (d2.x - 0.5) + 0.02 * (d3.x - 0.5);
    vec3 snow_col = vec3(0.69, 0.78, 0.92) * drift;
    g.color = mix(g.color, snow_col, part[0] * float(which[0] == 4u) * 0.92 + w[4] * 0.40);
    orm.g = mix(orm.g, 0.48, w[4] * 0.85);
    bump = mix(bump, vec3(-d1.y * 0.07 - d2.y * 0.035 - d3.y * 0.025, 0.0, -d1.z * 0.07 - d2.z * 0.035 - d3.z * 0.025), w[4] * 0.90);

    // Rich forest floor near the eye: dark humus, fallen leaves, pale twigs, dry flecks & pebbles.
    vec2 canopy = sample_canopy(f, first, p);
    float soil_mask = smoothstep(0.52, 0.74, large.x * 0.62 + small.x * 0.38);
    float twig_n = smoothstep(0.84, 0.93, ground_noise(sp.xz * 10.5 + vec2(4.4, -8.1)).x) * p_fade;
    float litter_k = clamp(canopy.x * 0.94 + soil_mask * 0.46 * p_fade, 0.0, 1.0) * w[0];
    vec3 leaf_litter = mix(vec3(0.050, 0.034, 0.018), vec3(0.115, 0.072, 0.034), small.x);
    vec3 twig_col = vec3(0.175, 0.135, 0.088);
    leaf_litter = mix(leaf_litter, twig_col, twig_n * 0.72);
    float peb = smoothstep(0.73, 0.86, micro_peb.x) * (w[0] + w[1] + w[3] * float(kind == 3)) * p_fade;
    g.color = mix(g.color, leaf_litter, litter_k * 0.82);
    vec3 peb_col = kind == 3 ? vec3(0.24, 0.125, 0.075) : vec3(0.128, 0.120, 0.108);
    g.color = mix(g.color, peb_col, peb * 0.62);
    // Canyon desert wash grit & caprock sandstone mottling break up flat tan floors and mesa tops.
    float wash = ground_noise(sp.xz * 0.045 + vec2(2.3, -6.1)).x * float(kind == 3);
    float grit = ground_noise(sp.xz * 0.38 - vec2(4.7, 9.2)).x * float(kind == 3);
    g.color = mix(g.color, g.color * vec3(0.84, 0.69, 0.58), smoothstep(0.42, 0.80, wash) * (w[3] + w[1] * 0.65) * 0.60);
    g.color = mix(g.color, g.color * vec3(1.12, 1.04, 0.92), smoothstep(0.60, 0.88, grit) * (w[1] + w[3]) * 0.45);
    // Dry warm grass flecks break up uniform green carpet.
    float dry_fleck = smoothstep(0.60, 0.80, ground_noise(sp.xz * 1.9 + vec2(-12.3, 4.5)).x) * w[0] * (1.0 - litter_k);
    g.color = mix(g.color, g.color * vec3(1.24, 1.06, 0.70), dry_fleck * 0.46);
    bump -= vec3(micro_peb.y, 0.0, micro_peb.z) * (0.34 * p_fade * (1.0 - w[4]));

    // Far tree sun-projected shadows (smoothly take over where near 3D ray shadows fade out: 72..116 m).
    float far_sh = canopy.y * smoothstep(70.0, 112.0, dist);
    g.color *= 1.0 - far_sh * 0.56;
    // Soft contact deepening directly under far tree crowns so trees always sit firmly grounded.
    g.color *= 1.0 - canopy.x * smoothstep(52.0, 100.0, dist) * 0.28;

    g.color *= 0.84 + 0.32 * ground_patches(sp);
    g.rough = clamp(mix(orm.g, 0.90, litter_k * 0.55), 0.06, 1.0);
    g.open = clamp(orm.r * (1.0 - peb * 0.15 - litter_k * 0.18), 0.1, 1.0);
    bump -= normal * dot(bump, normal);
    g.normal = normalize(normal + bump);
    return g;
}
