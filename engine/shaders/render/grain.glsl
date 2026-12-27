// The insides of things, where they broke: fired clay, mortar, concrete with its gravel, split wood, rust.
// Worked out at each pixel from metres on the face, without pictures. What is finer than a pixel is left out, and costs nothing.
// The numbers are those of `Stuff` in crates/aero-app/src/broken_looks.rs, which come with the colour of each corner.
const uint OF_CLAY = 1, OF_MORTAR = 2, OF_CONCRETE = 3, OF_WOOD = 4, OF_RUST = 5, OF_STEEL = 6, OF_PEBBLE = 7, OF_BED = 8;

struct Grain { vec3 color; float rough, metal, open; vec2 slope; };

uint grain_hash(ivec2 p) {
    uint h = uint(p.x) * 0x27d4eb2du ^ uint(p.y) * 0x165667b1u;
    h = (h ^ (h >> 15)) * 0x85ebca6bu;
    h = (h ^ (h >> 13)) * 0xc2b2ae35u;
    return h ^ (h >> 16);
}

vec2 grain_way(ivec2 p) { uint h = grain_hash(p); return vec2(h & 0xffffu, h >> 16) * (2.0 / 65535.0) - 1.0; }

// Smooth noise around 0 (mostly -0.5 to 0.5), and how it changes with x and y. From slopes at the corners, so without squares.
vec3 grain_noise(vec2 p) {
    ivec2 at = ivec2(floor(p));
    vec2 f = p - floor(p), u = f * f * (3.0 - 2.0 * f), du = 6.0 * f * (1.0 - f);
    vec2 ga = grain_way(at), gb = grain_way(at + ivec2(1, 0)), gc = grain_way(at + ivec2(0, 1)), gd = grain_way(at + ivec2(1, 1));
    float a = dot(ga, f), b = dot(gb, f - vec2(1, 0)), c = dot(gc, f - vec2(0, 1)), d = dot(gd, f - 1.0), k = a - b - c + d;
    vec2 slope = ga + u.x * (gb - ga) + u.y * (gc - ga) + u.x * u.y * (ga - gb - gc + gd) + du * (vec2(b, c) - a + k * u.yx);
    return vec3(a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y, slope) * 1.25;
}

// Stones packed in cells: how far from the middle of the nearest one, the way to it, and a number of its own.
vec4 grain_stones(vec2 p) {
    ivec2 at = ivec2(floor(p));
    vec4 best = vec4(9);
    for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
        uint h = grain_hash(at + ivec2(x, y));
        vec2 way = p - vec2(at + ivec2(x, y)) - vec2(h & 255u, (h >> 8) & 255u) * (0.8 / 255.0) - 0.1;
        // Longer one way than the other, and of any size.
        way *= 1.0 + 0.5 * vec2((h >> 16) & 15u, (h >> 20) & 15u) / 15.0;
        float far = length(way);
        if (far < best.x) best = vec4(far, way, float(h >> 24) / 255.0);
    }
    return best;
}

float grain_seen(float often, float pixel) { return 1.0 - smoothstep(0.2, 0.6, often * pixel); }

// `at` is in metres, along the fibres first, and `pixel` is how many of them one pixel covers.
Grain grain_of(uint stuff, vec3 color, float rough, float metal, vec2 at, float pixel) {
    Grain g = Grain(color, rough, metal, 1.0, vec2(0));
    float coarse = grain_seen(9.0, pixel), mid = grain_seen(40.0, pixel), fine = grain_seen(150.0, pixel);
    if (coarse <= 0.0) return g;
    if (stuff == OF_WOOD) {
        // Split along the fibres, which run in rings.
        vec3 warp = grain_noise(at * vec2(1.3, 6.0));
        float ring = sin((at.y * 160.0 + warp.x * 14.0));
        g.color *= 1.0 + 0.22 * ring * mid;
        g.slope.y += 0.10 * cos(at.y * 160.0 + warp.x * 14.0) * mid;
        vec3 long_split = grain_noise(at * vec2(4.0, 95.0) + 7.3);
        g.color *= 1.0 + (0.7 * long_split.x - 0.45 * smoothstep(0.2, 0.42, -long_split.x)) * mid;
        g.slope += long_split.yz * vec2(0.03, 0.35) * mid;
        if (fine > 0.0) {
            vec3 fibre = grain_noise(at * vec2(14.0, 230.0) + 3.1);
            g.color *= 1.0 + 0.5 * fibre.x * fine;
            g.slope += fibre.yz * vec2(0.02, 0.25) * fine;
        }
        g.rough = 0.8;
        g.open = 1.0 - 0.4 * smoothstep(0.2, 0.42, -long_split.x) * mid;
        return g;
    }
    vec3 broad = grain_noise(at * 9.0);
    vec3 grit = mid > 0.0 ? grain_noise(at * 38.0 + 5.7) * mid : vec3(0);
    vec3 sand = fine > 0.0 ? grain_noise(at * 150.0 + 9.1) * fine : vec3(0);
    broad *= coarse;
    if (stuff == OF_BED) {
        // Mortar sticks to it in patches, thicker than the brick.
        float left = smoothstep(-0.06, 0.05, broad.x + 0.35 * grit.x) * coarse;
        g.color = mix(color * (1.0 + 0.3 * grit.x + 0.35 * sand.x), vec3(0.30, 0.28, 0.245) * (1.0 + 0.2 * grit.x + 0.45 * sand.x), left * 0.85);
        g.slope = broad.yz * 0.35 * (1.0 - abs(left * 2.0 - 1.0)) + grit.yz * 0.13 + sand.yz * mix(0.14, 0.22, left);
        g.rough = 0.95;
    } else if (stuff == OF_CLAY) {
        // Fired unevenly: a darker heart, burnt specks and pale grains. Where it snapped it is as coarse as bread.
        float burnt = smoothstep(0.2, 0.5, grit.x - 0.3 * broad.x), pale = smoothstep(0.3, 0.5, -grit.x);
        g.color *= 1.0 + 0.35 * broad.x + 0.35 * sand.x;
        g.color = mix(g.color, g.color * vec3(0.45, 0.38, 0.36), burnt * 0.45);
        g.color = mix(g.color, g.color * 1.1 + vec3(0.04, 0.035, 0.03), pale * 0.5);
        float pore = smoothstep(0.2, 0.36, -sand.x);
        g.color *= 1.0 - 0.45 * pore;
        g.open = 1.0 - 0.4 * pore;
        g.slope = (broad.yz * 0.12 + grit.yz * 0.17) * 1.3 + sand.yz * 0.3;
        g.rough = 0.93;
    } else if (stuff == OF_MORTAR) {
        g.color *= 1.0 + 0.3 * broad.x + 0.2 * grit.x + 0.5 * sand.x;
        g.slope = broad.yz * 0.12 + grit.yz * 0.16 + sand.yz * 0.22;
        g.open = 1.0 - 0.3 * smoothstep(0.2, 0.4, -sand.x);
        g.rough = 0.95;
    } else if (stuff == OF_CONCRETE) {
        // Cement that broke around its gravel. Some stones stayed in the other half, and left their beds.
        g.color *= 1.0 + 0.3 * broad.x + 0.3 * grit.x + 0.35 * sand.x;
        g.slope = broad.yz * 0.14 + grit.yz * 0.18 + sand.yz * 0.18;
        g.rough = 0.94;
        float seen = grain_seen(34.0, pixel);
        if (seen > 0.0) {
            vec4 stone = grain_stones(at * 34.0 + broad.x * 0.8);
            float size = 0.24 + 0.24 * fract(stone.w * 7.0), edge = stone.x / size;
            float inside = (1.0 - smoothstep(0.86, 1.05, edge)) * seen * step(0.25, stone.w);
            bool is_gone = stone.w < 0.42;
            vec3 rock = stone.w < 0.6 ? vec3(0.13, 0.13, 0.14) : stone.w < 0.8 ? vec3(0.33, 0.25, 0.17) : vec3(0.47, 0.45, 0.41);
            rock *= 1.0 + 0.5 * sand.x + 0.4 * grit.x;
            g.color = mix(g.color, is_gone ? g.color * 0.62 : rock, inside);
            g.slope = mix(g.slope, stone.yz / size * (is_gone ? 0.55 : -0.5) + sand.yz * 0.08, inside);
            g.rough = mix(g.rough, is_gone ? 0.95 : 0.6, inside);
            // Dark where a stone meets the cement.
            float rim = (1.0 - smoothstep(0.0, 0.22, abs(edge - 1.0))) * seen * step(0.25, stone.w);
            g.open = 1.0 - 0.4 * rim - (is_gone ? 0.35 * inside : 0.0);
        }
    } else if (stuff == OF_RUST || stuff == OF_STEEL) {
        float rust = stuff == OF_RUST ? 1.0 : smoothstep(0.05, 0.3, broad.x + 0.5 * grit.x);
        vec3 red = vec3(0.13, 0.052, 0.024) * (1.0 + 0.9 * grit.x + 0.7 * sand.x + 0.6 * broad.x);
        g.color = mix(color, red, rust * 0.85);
        g.rough = mix(rough, 0.92, rust);
        g.metal = mix(max(metal, 0.7), 0.1, rust);
        g.slope = (grit.yz * 0.22 + sand.yz * 0.22) * rust;
    } else if (stuff == OF_PEBBLE) {
        g.color *= 1.0 + 0.5 * grit.x + 0.5 * sand.x;
        g.slope = sand.yz * 0.08;
        g.rough = 0.6;
    }
    return g;
}
