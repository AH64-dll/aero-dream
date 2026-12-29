// Ground shading: height-blended crisp borders driven by eroded heightfield weights + per-pixel relief,
// angular fractured rock with moss in hollows/north faces, trodden stony paths, grass matching blade
// mean colour, near-eye parallax relief, and RGBA8 far canopy domes/shadows beyond ~260 m.
struct Ground { vec3 color; float rough; vec3 normal; float open; };

uint ground_hash_u(ivec2 p) {
    uvec2 q = uvec2(p);
    uint h = q.x * 0x27d4eb2du ^ q.y * 0x165667b1u;
    h = (h ^ (h >> 15)) * 0x85ebca6bu;
    h = (h ^ (h >> 13)) * 0xc2b2ae35u;
    return h ^ (h >> 16);
}

// The picture with random numbers. Whoever asks for ground sets it.
uint ground_dice = 0u;

vec2 ground_hash2(ivec2 p) {
    uint h = ground_hash_u(p);
    return vec2(float(h & 0xffffu), float((h >> 16) & 0xffffu)) / 65535.0;
}

// Smooth quintic value noise from 0 to 1, and its XZ gradient. Its random numbers are in a picture of 512 by 512, four of them
// in one look: working them out took most of the time of land. Matches draw.rs.
vec3 ground_noise(vec2 p) {
    vec2 i = floor(p), f = p - i;
    vec2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0), du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    vec4 four = textureGather(sampler2D(textures[ground_dice], samplers[SMOOTH_REPEAT]), (i + 1.0) / 512.0, 0);
    float a = four.w, b = four.z, c = four.x, d = four.y;
    float k = a - b - c + d;
    return vec3(a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y, du * (vec2(b - a, c - a) + k * u.yx));
}

// Angular cellular rock fracture facets: returns (cell_id, edge_dist, facet_slope.xy).
vec4 ground_voronoi(vec2 p) {
    ivec2 ip = ivec2(floor(p));
    vec2 fp = fract(p);
    float f1 = 8.0, f2 = 8.0;
    vec2 r1 = vec2(0.0), r2 = vec2(0.0);
    float cid = 0.0;
    for (int j = -1; j <= 1; j++) {
        for (int i = -1; i <= 1; i++) {
            ivec2 g = ivec2(i, j);
            vec2 o = ground_hash2(ip + g) * 0.82 + 0.09;
            vec2 r = vec2(g) + o - fp;
            float d = dot(r, r);
            if (d < f1) {
                f2 = f1; r2 = r1;
                f1 = d; r1 = r;
                cid = float(ground_hash_u(ip + g) & 0xffffu) / 65535.0;
            } else if (d < f2) {
                f2 = d; r2 = r;
            }
        }
    }
    vec2 mid = 0.5 * (r1 + r2);
    vec2 diff = normalize(r2 - r1 + vec2(1e-5));
    float edge = dot(mid, diff);
    return vec4(cid, clamp(edge, 0.0, 1.0), r1);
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

float ground_patches(vec3 p) {
    mat2 r = mat2(0.8, 0.6, -0.6, 0.8);
    return ground_noise(p.xz * 0.013).x * 0.45
         + ground_noise(r * (p.xz * 0.061) + 17.0).x * 0.32
         + ground_noise(p.xz * 0.31 + 5.0).x * 0.23;
}

// Crisp angular rock planes, cracks, layers, and north/hollow moss (0-40 m),
// smoothly fading into non-tiled jagged alpine granite/sandstone at mountain distances.
vec3 ground_rock_detail(vec3 p, vec3 normal, int kind, float fbm, float dist, out vec3 rock_bump, out float crack_m, out float moss_k) {
    vec2 wp = p.xz * 0.0085;
    float dip = ground_noise(wp).x * 11.0 + ground_noise(wp * 2.9 + 13.1).x * 3.8 + fbm * 2.6;
    float y = p.y + dip;
    vec3 b0 = ground_noise(vec2(y * 0.14, 1.3));
    vec3 b1 = ground_noise(vec2(y * 0.36 + b0.x * 0.9, 4.7));
    vec3 b2 = ground_noise(vec2(y * 0.92 - b1.x * 0.6, 9.2));
    float bed = b0.x * 0.54 + b1.x * 0.30 + b2.x * 0.16;
    float seam = smoothstep(0.055, 0.0, abs(b1.x - 0.50)) * 0.55;

    // Near-eye only (< 45 m): angular cleaved rock planes & fracture crevices (never tile mountains!).
    float near_k = smoothstep(52.0, 14.0, dist);
    vec2 proj = abs(normal.y) > 0.68 ? p.xz : abs(normal.x) > abs(normal.z) ? p.zy : p.xy;
    vec2 aniso = vec2(0);
    vec4 v_big = vec4(0.5, 1, 0, 0), v_mid = v_big;
    float c_big = 0.0, c_mid = 0.0;
    if (near_k > 0.0) {
        vec2 warp = vec2(ground_noise(proj * 0.19 + 3.1).x, ground_noise(proj * 0.19 - 7.4).x) * 0.58;
        // Anisotropic stretch avoids polygonal cobblestone/bathroom-tile look.
        aniso = mat2(0.86, -0.50, 0.28, 0.96) * (proj * vec2(0.28, 0.58) + warp);
        v_big = ground_voronoi(aniso);
        v_mid = ground_voronoi(mat2(0.75, 0.66, -0.38, 0.92) * (aniso * 2.1 + vec2(4.3, -2.9)));
        // Break crack continuity with noise so only sharp weathered fissures show, never closed rings.
        float brk = smoothstep(0.32, 0.72, ground_noise(proj * 0.72 + vec2(-6.1, 8.3)).x);
        c_big = smoothstep(0.058, 0.008, v_big.y) * brk * near_k;
        c_mid = smoothstep(0.045, 0.006, v_mid.y) * (0.4 + 0.6 * brk) * near_k * 0.55;
    }
    float ledge_c = seam * (0.35 + 0.65 * near_k) * float(kind == 3 ? 1.0 : 0.45);
    crack_m = clamp(c_big + c_mid + ledge_c, 0.0, 1.0);

    // Anisotropic shattered alpine granite for mid/far cliffs (matches crisp Round 3 ridges).
    vec2 g_warp = vec2(ground_noise(p.xz * 0.021).x, ground_noise(p.xz * 0.021 + 11.7).x) * 3.8;
    vec2 g_rot = mat2(0.84, -0.54, 0.54, 0.84) * ((p.xz + g_warp) * 0.048 + vec2(p.y * 0.058, -p.y * 0.024));
    vec2 g_rot2 = mat2(-0.62, -0.78, 0.78, -0.62) * (g_rot * 2.3 + vec2(7.1, -3.4));
    float blk0 = ground_noise(g_rot).x;
    float blk1 = ground_noise(g_rot2).x;
    float blk = blk0 * 0.58 + blk1 * 0.42;

    // Flat planar facet tilt near eye + macro craggy cliff relief in distance.
    vec2 f_dir = (ground_hash2(ivec2(floor(aniso))) - 0.5) * 1.1 * near_k;
    rock_bump = vec3(
        f_dir.x * 0.60 - v_big.z * c_big * 0.85 - (blk0 - 0.5) * 0.35,
        ((b1.y * 0.45 + b2.y * 0.55) * near_k + (blk1 - 0.5) * 0.32) - ledge_c * 0.38,
        f_dir.y * 0.60 - v_big.w * c_big * 0.85 - (blk1 - 0.5) * 0.35
    );

    vec3 c;
    if (kind == 3) {
        vec3 buff = vec3(0.32, 0.24, 0.16);
        vec3 terra = vec3(0.24, 0.125, 0.072);
        vec3 rust = vec3(0.145, 0.068, 0.038);
        vec3 varnish = vec3(0.088, 0.058, 0.046);
        c = mix(rust, terra, smoothstep(0.20, 0.55, bed));
        c = mix(c, buff, smoothstep(0.58, 0.88, bed));
        c *= 0.86 + 0.28 * mix(blk, v_big.x, near_k * 0.65);
        float streak = smoothstep(0.54, 0.82, ground_noise(vec2(p.x * 0.065 + p.z * 0.052, p.y * 0.014)).x);
        c = mix(c, varnish, streak * 0.46);
        moss_k = 0.0;
    } else {
        vec3 dark_slate = vec3(0.068, 0.074, 0.084);
        vec3 mid_granite = vec3(0.132, 0.138, 0.148);
        vec3 pale_plane = vec3(0.198, 0.196, 0.192);
        float plane_t = mix(blk * 0.82 + bed * 0.18, v_big.x * 0.58 + v_mid.x * 0.24 + blk * 0.18, near_k * 0.72);
        c = mix(dark_slate, mid_granite, smoothstep(0.20, 0.62, plane_t));
        c = mix(c, pale_plane, smoothstep(0.68, 0.94, plane_t));
        float lichen = smoothstep(0.74, 0.92, ground_noise(proj * 1.3 + vec2(9.1, -2.3)).x) * near_k;
        c = mix(c, vec3(0.16, 0.165, 0.115), lichen * 0.24);
        // Moss grows in hollows/cracks, flatter ledges, and shaded north side (-Z).
        float north_side = smoothstep(-0.10, 0.52, -normal.z * 0.72 + normal.y * 0.52);
        float in_hollow = clamp(crack_m * 0.90 + smoothstep(0.54, 0.88, normal.y) * 0.78, 0.0, 1.0);
        float moss_n = ground_noise(p.xz * 0.55 + vec2(-4.2, 6.8)).x * 0.6 + ground_noise(p.xz * 1.9).x * 0.4;
        float high_cold = float(kind != 1) + float(kind == 1) * smoothstep(140.0, 52.0, p.y);
        moss_k = clamp(smoothstep(0.30, 0.68, in_hollow * 0.62 + north_side * 0.54 + moss_n * 0.36 - 0.16) * high_cold * (0.25 + 0.75 * near_k), 0.0, 0.82);
        vec3 moss_col = mix(vec3(0.030, 0.060, 0.014), vec3(0.068, 0.104, 0.022), moss_n);
        c = mix(c, moss_col, moss_k);
    }
    return c * (1.0 - crack_m * 0.50 * (1.0 - moss_k * 0.52));
}

// Ridges and clefts in rock along two directions of its face, three sizes of them with these shares: how that changes along
// both, and how high it is.
vec3 crag(vec2 q, float level, vec3 shares) {
    vec3 sum = vec3(0);
    for (int i = 0; i < 3; i++) {
        // Each size is turned its own way, and always the same, whatever size comes first.
        float size = level + float(i), c = cos(size * 0.7), s = sin(size * 0.7);
        mat2 turned = mat2(c, s, -s, c);
        vec3 n = ground_noise(turned * q * exp2(size) + size * 17.3);
        // The fold of a noise makes sharp edges.
        sum += vec3(n.yz * turned * (n.x < 0.5 ? 2.0 : -2.0), 1.0 - abs(n.x * 2.0 - 1.0)) * shares[i];
    }
    return sum;
}

// Rock of any size: at every distance it has as many edges as pixels can show. `wide` is a pixel in metres. Gives which way
// the surface leans, and how high it is between clefts and ridges.
vec4 crags(vec3 p, vec3 normal, float wide) {
    vec3 side = pow(abs(normal), vec3(4));
    side = max(side / (side.x + side.y + side.z) - 0.20, 0.0);
    side /= side.x + side.y + side.z;
    float level = clamp(log2(1.0 / (wide * 10.0)), -7.0, 1.0), whole = floor(level), part = level - whole;
    // The middle one of three is always there, the others come and go.
    vec3 shares = vec3(0.60 * (1.0 - part), 0.40 + 0.20 * part, 0.40 * part);
    vec4 sum = vec4(0);
    // Clefts run down the face, so everything is higher than wide.
    if (side.x > 0.0) { vec3 c = crag(p.zy * vec2(1.0, 0.55), whole, shares); sum += vec4(0, c.y * 0.55, c.x, c.z) * side.x; }
    if (side.z > 0.0) { vec3 c = crag(p.xy * vec2(1.0, 0.55), whole, shares); sum += vec4(c.x, c.y * 0.55, 0, c.z) * side.z; }
    if (side.y > 0.0) { vec3 c = crag(p.xz, whole, shares); sum += vec4(c.x, 0, c.y, c.z) * side.y; }
    return sum;
}

// Samples compact canopy RGBA8 map: R = cover/litter, G = shadow, B = crown dome, A = species hue.
vec4 sample_canopy(Frame f, uint first, vec3 p) {
    Material wm = f.materials.at[first + 8u];
    if (wm.image == 0u || wm.repeat.y < 0.5) return vec4(0.0);
    vec2 uv = (p.xz - wm.color.zw) * wm.repeat.x;
    if (any(lessThan(uv, vec2(0.0))) || any(greaterThan(uv, vec2(1.0)))) return vec4(0.0);
    return textureLod(sampler2D(textures[nonuniformEXT(wm.image)], samplers[SMOOTH_CLAMP]), uv, 0.0);
}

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

    float cpu_w[8] = float[8](a.x, a.y, a.z, a.w, b.x, b.y, b.z, b.w);
    // Together they are less than 1 where somebody has painted: there the pixels have nothing to add.
    float whole = 0.0;
    for (int i = 0; i < 8; i++) whole += cpu_w[i];
    float painted = clamp((1.0 - whole) * 4.0, 0.0, 1.0);
    for (int i = 0; i < 8; i++) cpu_w[i] /= max(whole, 1e-3);
    float mix_cpu = max((kind == 1 || kind == 3) ? 0.38 : 0.25, painted);
    for (int i = 0; i < 5; i++) w[i] = mix(px_w[i], cpu_w[i], mix_cpu);

    float snow_guard = 1.0 - smoothstep(0.18, 0.52, w[4]);
    float mud_w = cpu_w[5] * snow_guard * 0.90;
    float road_w = cpu_w[6];
    float river_w = cpu_w[7] * snow_guard;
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

void ground_pick_height(float w[8], vec3 p, float fbm, out uvec3 which, out vec3 part) {
    float g_fine = ground_noise(p.xz * 2.3 + vec2(3.1, -7.2)).x;
    float g_med = ground_noise(p.xz * 0.48 + vec2(-9.4, 5.1)).x;
    float g_ledge = ground_noise(vec2(p.y * 0.55 + fbm * 2.4, p.x * 0.09 + p.z * 0.08)).x;
    float mh[8];
    mh[0] = 0.25 + 0.45 * g_med + 0.30 * g_fine;
    mh[1] = 0.18 + 0.42 * g_med + 0.40 * g_fine;
    mh[2] = 0.34 + 0.48 * g_ledge + 0.18 * g_fine;
    mh[3] = 0.30 + 0.30 * g_med + 0.15 * g_fine;
    mh[4] = 0.22 + 0.36 * g_med + 0.12 * g_fine;
    mh[5] = 0.20 + 0.25 * g_fine;
    mh[6] = 0.44 + 0.18 * g_fine;
    mh[7] = 0.16 + 0.24 * g_fine;

    which = uvec3(0);
    vec3 best_s = vec3(-1e5);
    for (uint i = 0u; i < 8u; i++) {
        float sc = w[i] > 0.004 ? w[i] + mh[i] * 0.26 : -1.0;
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

// Shared far canopy crown color + crisp individual crown domes beyond ~380 m.
vec3 canopy_far_color(Frame f, uint first, vec3 p, vec4 canopy, out vec3 dome_n) {
    float c_left = sample_canopy(f, first, p + vec3(-4.5, 0.0, 0.0)).b;
    float c_right = sample_canopy(f, first, p + vec3(4.5, 0.0, 0.0)).b;
    float c_back = sample_canopy(f, first, p + vec3(0.0, 0.0, -4.5)).b;
    float c_fwd = sample_canopy(f, first, p + vec3(0.0, 0.0, 4.5)).b;
    // Cellular lumpy tree crowns at ~6-9 m spacing break up the far forest carpet into crisp crowns.
    vec4 crown_v = ground_voronoi(p.xz * 0.145);
    float dome = clamp(1.0 - length(crown_v.zw) * 1.45, 0.0, 1.0);
    vec3 micro = ground_noise(p.xz * 0.38 + vec2(3.1, -9.7));
    dome_n = normalize(vec3((c_left - c_right) * 3.5 - crown_v.z * 1.8 - micro.y * 0.45, 1.0,
                            (c_back - c_fwd) * 3.5 - crown_v.w * 1.8 - micro.z * 0.45));
    // Match species hue stamped into canopy.a closely to sunlit 3D/impostor crowns so the seam disappears.
    vec3 evergreen = vec3(0.032, 0.082, 0.034);
    vec3 oak_col = vec3(0.082, 0.148, 0.030);
    vec3 birch_col = vec3(0.132, 0.195, 0.042);
    float sp = canopy.a;
    vec3 col = sp < 0.5 ? mix(evergreen, oak_col, sp * 2.0) : mix(oak_col, birch_col, (sp - 0.5) * 2.0);
    float crown_ao = (0.48 + 0.68 * dome) * (0.70 + 0.42 * canopy.b) * (0.80 + 0.40 * crown_v.x);
    return col * crown_ao;
}

// What a ray sees of bare rock: its colour in broad strokes. Rays need no cracks, and the program they run stays small,
// which counts for every ray and not only for those that meet land.
vec3 ground_rock_far(vec3 p, int kind, float fbm) {
    float bed = ground_noise(vec2((p.y + fbm * 14.0) * 0.14, 1.3)).x;
    float t = bed * 0.45 + ground_noise(p.xz * 0.048 + p.y * 0.05).x * 0.55;
    if (kind == 3) return mix(mix(vec3(0.145, 0.068, 0.038), vec3(0.24, 0.125, 0.072), smoothstep(0.20, 0.55, t)), vec3(0.32, 0.24, 0.16), smoothstep(0.58, 0.88, t));
    return mix(mix(vec3(0.068, 0.074, 0.084), vec3(0.132, 0.138, 0.148), smoothstep(0.20, 0.62, t)), vec3(0.198, 0.196, 0.192), smoothstep(0.68, 0.94, t));
}

vec3 canopy_far_quick(vec4 canopy) {
    vec3 col = canopy.a < 0.5 ? mix(vec3(0.032, 0.082, 0.034), vec3(0.082, 0.148, 0.030), canopy.a * 2.0) : mix(vec3(0.082, 0.148, 0.030), vec3(0.132, 0.195, 0.042), canopy.a * 2.0 - 1.0);
    return col * ((0.70 + 0.42 * canopy.b) * 0.75);
}

Ground ground_far(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal) {
    ground_dice = f.dice;
    float fbm = ground_fbm(p.xz);
    float w[8];
    int kind;
    ground_weights(f, first, a, b, p, normal, fbm, w, kind);
    Ground g = Ground(vec3(0), 0.0, normal, 1.0);
    for (uint i = 0u; i < 8u; i++) {
        if (w[i] <= 0.02) continue;
        Material m = f.materials.at[nonuniformEXT(first + i)];
        vec3 color = m.color.rgb;
        if (m.image != 0u) {
            float cur = tex_current_mip(f, m.image);
            color *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), p.xz * m.repeat, max(7.5 - cur, 0.0)).rgb;
        }
        g.color += w[i] * color;
        g.rough += w[i] * m.roughness;
    }
    if (w[2] > 0.01) g.color = mix(g.color, ground_rock_far(p, kind, fbm), w[2] * 0.90);
    if (w[4] > 0.01) {
        float drift = 0.94 + 0.09 * ground_noise(p.xz * 0.028 + vec2(4.1, -7.3)).x;
        g.color = mix(g.color, g.color * vec3(0.90, 0.96, 1.09) * drift, w[4] * 0.80);
        g.rough = mix(g.rough, 0.48, w[4]);
    }
    vec4 canopy = sample_canopy(f, first, p);
    float dist = distance(p, f.eye);
    float canopy_blend = smoothstep(340.0, 520.0, dist) * smoothstep(0.10, 0.48, canopy.r) * (1.0 - w[4]);
    if (canopy_blend > 0.01) {
        g.color = mix(g.color, canopy_far_quick(canopy), canopy_blend * 0.94);
        g.rough = mix(g.rough, 0.88, canopy_blend);
    } else {
        vec3 litter_col = vec3(0.056, 0.040, 0.022);
        g.color = mix(g.color, litter_col, canopy.r * w[0] * 0.56);
    }
    float far_sh = canopy.g * smoothstep(68.0, 108.0, dist) * (1.0 - canopy_blend * 0.55);
    g.color *= 1.0 - far_sh * 0.56;
    g.color *= 0.86 + 0.28 * ground_patches(p);
    return g;
}

void ground_offer_fb(uint tex, uint rel, uint want, inout uint seen, inout uint pick) {
    uint entry = (tex << 8u) | rel;
    if (seen == want || (pick == 0u && seen == 0u)) pick = entry;
    seen++;
}

void ground_side(
    Frame f, Material m, vec2 at, vec2 dx, vec2 dy, float weight,
    bool report_fb, uint want, inout uint fb_seen, inout uint fb_pick,
    inout vec3 color, inout vec3 orm, inout vec2 lean
) {
    at *= m.repeat; dx *= m.repeat; dy *= m.repeat;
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

float ground_micro_h(vec2 xz) {
    return ground_noise(xz * 3.8).x * 0.55
         + ground_noise(xz * 11.5 + vec2(4.2, -2.7)).x * 0.30
         + ground_noise(xz * 26.0 - vec2(1.9, 6.4)).x * 0.15;
}

Ground ground_near(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal, vec3 px, vec3 py, out uint fb_pick) {
    ground_dice = f.dice;
    float dist = distance(p, f.eye);
    float wide = max(length(px), length(py));
    float fine = clamp(1.0 - wide * 3.2, 0.0, 1.0), middle = clamp(1.0 - wide * 0.65, 0.0, 1.0);

    vec3 sp = p;
#ifdef SIMPLE
    float p_fade = 0.0;
#else
    float p_fade = smoothstep(14.0, 3.0, dist);
#endif
    if (p_fade > 0.01) {
        vec3 vdir = normalize(f.eye - p);
        vec2 step_uv = vdir.xz / max(vdir.y, 0.32) * (0.042 * p_fade);
        vec2 cur = p.xz;
        float layer_h = 1.0;
        for (int s = 0; s < 4; s++) {
            if (ground_micro_h(cur) >= layer_h) break;
            cur -= step_uv * 0.25;
            layer_h -= 0.25;
        }
        sp.xz = cur;
    }

    vec3 small = fine > 0.0 ? ground_noise(sp.xz * 5.6) * fine : vec3(0);
    vec3 large = middle > 0.0 ? ground_noise(sp.xz * 1.2 + 31.0) * middle : vec3(0);
    vec3 micro_peb = p_fade > 0.0 ? ground_noise(sp.xz * 14.5 - vec2(7.1, 3.4)) * p_fade : vec3(0);
    float fbm = ground_fbm(sp.xz);
    float w[8];
    int kind;
    ground_weights(f, first, a, b, sp, normal, fbm, w, kind);
    uvec3 which;
    vec3 part;
    ground_pick_height(w, sp, fbm, which, part);

    vec3 side = pow(abs(normal), vec3(6));
    side /= side.x + side.y + side.z;
#ifdef SIMPLE
    // Fewer images for each pixel. (Not one look at each instead of two: with that, AMD's driver mixes up the images of
    // neighbours that share a block of 8 x 8 pixels.)
    side = max(side - 0.2, 0.0);
    part = max(part - 0.12, vec3(0));
    part /= max(part.x + part.y + part.z, 1e-4);
#else
    side = max(side - 0.04, 0.0);
#endif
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

    // Angular planar rock with cracks, layers, and north/hollow moss (0-45 m; sleek granite afar).
    vec3 rock_bump = vec3(0.0);
    float s_crack = 0.0, moss_k = 0.0;
    if (w[2] > 0.0) {
        g.color = mix(g.color, ground_rock_detail(sp, normal, kind, fbm, dist, rock_bump, s_crack, moss_k), w[2] * 0.90);
        bump = mix(bump, rock_bump + bump * 0.25, w[2] * 0.85);
        vec3 macro_rk = ground_noise(sp.xz * 0.055 + vec2(11.3, -4.7));
        vec3 crag_rk = ground_noise(mat2(0.8, 0.6, -0.6, 0.8) * (sp.xz * 0.16) + vec2(-6.4, 9.2));
        bump -= vec3(macro_rk.y * 0.58 + crag_rk.y * 0.34, 0.0, macro_rk.z * 0.58 + crag_rk.z * 0.34) * w[2];
        g.color *= mix(1.0, 0.82 + 0.36 * crag_rk.x, w[2] * 0.65);
        orm.r = mix(orm.r, (0.94 - s_crack * 0.48), w[2]);
        orm.g = mix(orm.g, mix(0.76, 0.94, moss_k), w[2] * 0.80);
    }

    float afar = smoothstep(18.0, 60.0, dist) * w[2];
    if (afar > 0.01) {
        vec4 c = crags(p, normal, sqrt(length(px) * length(py)) + 1e-4);
        bump = mix(bump, -c.xyz * 0.62, afar * 0.85);
        // Layers that lie a bit askew, weathered in bands.
        float layer = ground_noise(vec2((p.y + fbm * 22.0 + p.x * 0.06) * 0.16, 2.7)).x * 0.6 + ground_noise(vec2((p.y + fbm * 22.0) * 0.52, 8.1)).x * 0.4;
        float cleft = smoothstep(0.62, 0.30, c.w);
        g.color *= mix(1.0, (0.40 + 0.56 * layer) * mix(1.10, 0.36, cleft), afar);
        orm.r = mix(orm.r, mix(1.0, 0.45, cleft), afar);
        // High up snow stays in clefts and on ledges.
        if (kind == 1) {
            float high = smoothstep(0.50, 0.78, p.y / max(f.materials.at[first + 8u].color.x, 10.0) + (fbm - 0.5) * 0.12);
            float lies = smoothstep(0.50, 0.68, normal.y - c.y * 0.34 + cleft * 0.10) * high * afar;
            g.color = mix(g.color, vec3(0.62, 0.70, 0.82), lies);
            bump *= 1.0 - 0.6 * lies;
        }
    }

    // Trodden forest/mountain dirt path: compacted bare earth center, subtle grit & warm embedded stones.
    if (w[6] > 0.02) {
        float center_k = smoothstep(0.14, 0.64, w[6]);
        float rut_n = ground_noise(sp.xz * 0.62 + vec2(2.3, -6.1)).x;
        float loam_n = ground_noise(sp.xz * 2.4 - vec2(1.7, 5.2)).x;
        float grit_n = ground_noise(sp.xz * 12.0 + vec2(8.1, -3.4)).x;
        // Occasional small dusty brown-grey stones tucked into the dirt (no round white polka dots).
        vec2 sw_p = sp.xz * vec2(1.15, 0.92) + vec2(ground_noise(sp.xz * 1.4).x, ground_noise(sp.xz * 1.4 + 9.2).x) * 0.35;
        vec4 pstone = ground_voronoi(sw_p * 4.2);
        vec2 s_off = pstone.zw * vec2(1.35, 0.85);
        float stone_sel = smoothstep(0.72, 0.78, pstone.x);
        float stone_m = smoothstep(0.27, 0.12, length(s_off)) * stone_sel;
        float stone_ao = smoothstep(0.34, 0.22, length(s_off)) * (1.0 - stone_m) * stone_sel;
        vec3 soil_dark = vec3(0.058, 0.042, 0.024);
        vec3 soil_warm = vec3(0.118, 0.084, 0.048);
        vec3 soil_c = mix(soil_dark, soil_warm, rut_n * 0.50 + loam_n * 0.32 + grit_n * 0.18);
        vec3 stone_c = mix(soil_warm * 1.15, vec3(0.155, 0.140, 0.120), 0.42 + 0.35 * pstone.x);
        vec3 worn_grass = mix(vec3(0.058, 0.072, 0.024), vec3(0.095, 0.082, 0.032), rut_n);
        vec3 path_c = mix(worn_grass, soil_c, center_k);
        path_c *= 1.0 - stone_ao * 0.22 * center_k;
        path_c = mix(path_c, stone_c, stone_m * 0.85 * (0.35 + 0.65 * center_k));
        // Subtle tiny gravel flecks scattered unevenly across soil.
        float gravel = smoothstep(0.76, 0.90, grit_n) * center_k;
        path_c = mix(path_c, vec3(0.145, 0.122, 0.096), gravel * 0.50);
        float path_blend = smoothstep(0.05, 0.30, w[6]);
        g.color = mix(g.color, path_c, path_blend);
        orm.g = mix(orm.g, mix(0.94, 0.72, stone_m), path_blend * 0.92);
        vec3 gr_n = ground_noise(sp.xz * 7.2 + vec2(3.1, -4.4));
        vec3 p_bump = -vec3(gr_n.y * 0.14, 0.0, gr_n.z * 0.14)
                      - vec3(pstone.z, 0.0, pstone.w) * (stone_m * 0.75);
        bump = mix(bump, p_bump, path_blend * 0.94);
    }

    // Match grass ground albedo directly to mean blade color + fine micro-turf breakup.
    float grass_k = w[0] * (1.0 - w[6] * 0.85);
    if (kind <= 2 && grass_k > 0.0) {
        float meadow_n = ground_noise(sp.xz * 0.26 + vec2(-8.2, 4.9)).x;
        // Seen from further away than its grain, turf is as bright as its mean.
        float turf_n = fine > 0.0 ? mix(0.5, ground_noise(sp.xz * 7.8 + vec2(3.3, -5.7)).x * 0.6 + ground_noise(sp.xz * 19.0).x * 0.4, min(fine * 2.0, 1.0)) : 0.5;
        float dry_fleck = smoothstep(0.58, 0.82, ground_noise(sp.xz * 1.7 + vec2(-12.3, 4.5)).x);
        vec3 blade_mean = mix(vec3(0.044, 0.078, 0.017), vec3(0.072, 0.108, 0.024), meadow_n);
        blade_mean = mix(blade_mean, vec3(0.118, 0.096, 0.034), dry_fleck * 0.34);
        g.color = mix(g.color, blade_mean * (0.84 + 0.30 * turf_n), grass_k * 0.78);
        // Where blades get few, tufts go on, as small as pixels can show. Otherwise a lawn would begin there.
        float tufts = smoothstep(16.0, 60.0, dist) * smoothstep(3.0, 0.8, wide) * grass_k;
        if (tufts > 0.0) {
            float level = clamp(log2(1.0 / (sqrt(length(px) * length(py)) * 2.4)), -1.0, 3.0), whole = floor(level);
            vec3 big = ground_noise(sp.xz * exp2(whole) + whole * 17.3), less = ground_noise(sp.xz * exp2(whole + 1.0) + (whole + 1.0) * 17.3);
            vec3 tuft = mix(big, less, level - whole);
            float deep = smoothstep(0.25, 0.75, tuft.x);
            g.color *= mix(1.0, 0.86 + 0.26 * deep, tufts);
            g.color = mix(g.color, g.color * vec3(1.16, 1.02, 0.88), smoothstep(0.62, 0.85, ground_noise(sp.xz * 0.45 + 9.1).x) * tufts * 0.6);
            bump -= vec3(tuft.y, 0.0, tuft.z) * (0.07 * tufts);
        }
    }

    // Silky wind-swept alpine snow.
    float snows = part[0] * float(which[0] == 4u) * 0.92 + w[4] * 0.40;
    if (snows > 0.0) {
        vec2 sw = sp.xz + vec2(ground_noise(sp.xz * 0.017).x, ground_noise(sp.xz * 0.017 + 19.3).x) * 14.0;
        vec3 d1 = ground_noise(sw * 0.032 + vec2(4.1, -7.3));
        vec3 d2 = ground_noise(mat2(0.8, 0.6, -0.6, 0.8) * (sw * 0.13) + vec2(-3.2, 11.7));
        vec3 d3 = ground_noise(sp.xz * 2.1 + vec2(7.7, -2.1)) * fine;
        float drift = 0.94 + 0.08 * d1.x + 0.035 * (d2.x - 0.5) + 0.02 * (d3.x - 0.5);
        vec3 snow_col = vec3(0.69, 0.78, 0.92) * drift;
        g.color = mix(g.color, snow_col, snows);
        orm.g = mix(orm.g, 0.48, w[4] * 0.85);
        bump = mix(bump, vec3(-d1.y * 0.07 - d2.y * 0.035 - d3.y * 0.025, 0.0, -d1.z * 0.07 - d2.z * 0.035 - d3.z * 0.025), w[4] * 0.90);
    }

    // Warm forest floor leaf litter & twigs so dappled sunbeams glow warmly inside closed woods.
    vec4 canopy = sample_canopy(f, first, p);
    float soil_mask = smoothstep(0.56, 0.78, large.x * 0.62 + small.x * 0.38);
    float twig_n = p_fade > 0.0 ? smoothstep(0.84, 0.93, ground_noise(sp.xz * 10.5 + vec2(4.4, -8.1)).x) * p_fade : 0.0;
    float litter_k = clamp(canopy.r * 0.78 + soil_mask * 0.38 * p_fade, 0.0, 1.0) * grass_k;
    vec3 leaf_litter = mix(vec3(0.082, 0.052, 0.025), vec3(0.155, 0.098, 0.046), small.x);
    leaf_litter = mix(leaf_litter, vec3(0.225, 0.172, 0.105), twig_n * 0.72);
    g.color = mix(g.color, leaf_litter, litter_k * 0.66);
    float peb = smoothstep(0.74, 0.88, micro_peb.x) * (w[1] + w[3] * float(kind == 3)) * p_fade;
    vec3 peb_col = kind == 3 ? vec3(0.24, 0.125, 0.075) : vec3(0.122, 0.115, 0.104);
    g.color = mix(g.color, peb_col, peb * 0.58);
    bump -= vec3(micro_peb.y, 0.0, micro_peb.z) * (0.28 * p_fade * (1.0 - w[4]));

    // Canyon desert wash grit & caprock sandstone mottling.
    if (kind == 3) {
        float wash = ground_noise(sp.xz * 0.045 + vec2(2.3, -6.1)).x, grit = ground_noise(sp.xz * 0.38 - vec2(4.7, 9.2)).x;
        g.color = mix(g.color, g.color * vec3(0.84, 0.69, 0.58), smoothstep(0.42, 0.80, wash) * (w[3] + w[1] * 0.65) * 0.60);
        g.color = mix(g.color, g.color * vec3(1.12, 1.04, 0.92), smoothstep(0.60, 0.88, grit) * (w[1] + w[3]) * 0.45);
    }

    // Smooth canopy transition beyond ~340 m (matches impostor far fade 380..560 m).
    float canopy_blend = smoothstep(340.0, 520.0, dist) * smoothstep(0.10, 0.48, canopy.r) * (1.0 - w[4]);
    vec3 final_n = normal + bump;
    if (canopy_blend > 0.01) {
        vec3 dome_n;
        vec3 c_col = canopy_far_color(f, first, p, canopy, dome_n);
        g.color = mix(g.color, c_col, canopy_blend * 0.94);
        final_n = mix(final_n, dome_n, canopy_blend * 0.88);
        orm.g = mix(orm.g, 0.88, canopy_blend);
    }

    float far_sh = canopy.g * smoothstep(68.0, 108.0, dist) * (1.0 - canopy_blend * 0.55);
    g.color *= 1.0 - far_sh * 0.56;
    g.color *= 1.0 - canopy.r * smoothstep(48.0, 92.0, dist) * (1.0 - canopy_blend) * 0.24;
    g.color *= 0.86 + 0.28 * ground_patches(sp);
    g.rough = clamp(mix(orm.g, 0.90, litter_k * 0.45), 0.06, 1.0);
    g.open = clamp(orm.r * (1.0 - peb * 0.14 - litter_k * 0.16), 0.1, 1.0);
    vec3 tn = final_n - normal * dot(final_n, normal);
    g.normal = normalize(normal + tn);
    return g;
}
