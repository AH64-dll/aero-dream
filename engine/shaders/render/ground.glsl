// How ground looks: eight materials, of which the few that matter at a place are mixed by how high their grains stand.
struct Ground { vec3 color; float rough; vec3 normal; float open; };

float ground_hash(vec2 p) {
    uvec2 q = uvec2(ivec2(p));
    uint h = q.x * 0x27d4eb2du ^ q.y * 0x165667b1u;
    h = (h ^ (h >> 15)) * 0x85ebca6bu;
    return float((h ^ (h >> 13)) & 0xffffu) / 65535.0;
}

// Smooth noise from 0 to 1, and how it rises along X and Z.
vec3 ground_noise(vec2 p) {
    vec2 i = floor(p), f = p - i;
    vec2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0), du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    float a = ground_hash(i), b = ground_hash(i + vec2(1, 0)), c = ground_hash(i + vec2(0, 1)), d = ground_hash(i + vec2(1, 1));
    float k = a - b - c + d;
    return vec3(a + (b - a) * u.x + (c - a) * u.y + k * u.x * u.y, du * (vec2(b - a, c - a) + k * u.yx));
}

// The two or three looks that matter most, smoothly blended by each look's own grain height.
// Keying grain to material index `which[k]` (not sort order) removes contour outlines where weights cross.
void ground_pick(vec4 a, vec4 b, float grain, out uvec3 which, out vec3 part) {
    which = uvec3(0);
    part = vec3(0);
    for (uint i = 0u; i < 8u; i++) {
        float w = i < 4u ? a[i] : b[i - 4u];
        if (w > part.x) {
            part = vec3(w, part.xy);
            which = uvec3(i, which.xy);
        } else if (w > part.y) {
            part = vec3(part.x, w, part.y);
            which = uvec3(which.x, i, which.y);
        } else if (w > part.z) {
            part.z = w;
            which.z = i;
        }
    }
    vec3 fade = smoothstep(vec3(0.0), vec3(0.18), part);
    vec3 phase = vec3(which) * 2.39996 + grain * 6.28318;
    vec3 mat_h = 0.5 + 0.5 * sin(phase);
    vec3 high = part + 0.22 * mat_h * fade;
    float top = max(high.x, max(high.y, high.z)) - 0.34;
    part = max(high - top, 0.0) * fade;
    part /= max(part.x + part.y + part.z, 1e-5);
}

// Large patches of slightly different colour, so that no pattern is seen from afar.
float ground_patches(vec3 p) {
    return ground_noise(p.xz * 0.013).x * 0.5 + ground_noise(p.xz * 0.061 + 17.0).x * 0.3 + ground_noise(p.xz * 0.31 + 5.0).x * 0.2;
}

// For rays and distant shading: direct normalized blend matches the spatial average of `ground_near`.
Ground ground_far(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal) {
    uvec3 which = uvec3(0);
    vec3 part = vec3(0);
    for (uint i = 0u; i < 8u; i++) {
        float w = i < 4u ? a[i] : b[i - 4u];
        if (w > part.x) {
            part = vec3(w, part.xy);
            which = uvec3(i, which.xy);
        } else if (w > part.y) {
            part = vec3(part.x, w, part.y);
            which = uvec3(which.x, i, which.y);
        } else if (w > part.z) {
            part.z = w;
            which.z = i;
        }
    }
    part /= max(part.x + part.y + part.z, 1e-5);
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
    g.color *= 0.78 + 0.44 * ground_patches(p);
    return g;
}

void ground_offer_fb(uint tex, uint rel, uint want, inout uint seen, inout uint pick) {
    uint entry = (tex << 8u) | rel;
    if (seen == want || (pick == 0u && seen == 0u)) pick = entry;
    seen++;
}

// One look from one side. `at` is the place on it in metres, and `right` and `up` its two directions.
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
    // The same picture again, larger and turned: two patterns that don't repeat together.
    mat2 turned = mat2(0.2, 0.13, -0.13, 0.2);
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
        uint rel;
        s = sample_streamed(f, m.surface, at, dx, dy, rel).rgb;
        if (report_fb) ground_offer_fb(m.surface, rel, want, fb_seen, fb_pick);
    }
    orm += weight * vec3(s.r, s.g * m.roughness, s.b * m.metal);
    if (m.bumps != 0u) {
        uint rel0, rel1;
        vec2 b0 = sample_streamed(f, m.bumps, at, dx, dy, rel0).rg * 2.0 - 1.0;
        vec2 b1 = sample_streamed(f, m.bumps, turned * at, turned * dx, turned * dy, rel1).rg * 2.0 - 1.0;
        lean += weight * (0.65 * b0 + 0.35 * b1);
        if (report_fb) ground_offer_fb(m.bumps, min(rel0, rel1), want, fb_seen, fb_pick);
    }
}

// `px` and `py` are how far the place moves to the next pixel.
Ground ground_near(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal, vec3 px, vec3 py, out uint fb_pick) {
    float wide = max(length(px), length(py));
    // Details smaller than a pixel would only sparkle.
    float fine = clamp(1.0 - wide * 4.0, 0.0, 1.0), middle = clamp(1.0 - wide * 0.7, 0.0, 1.0);
    vec3 small = ground_noise(p.xz * 5.3) * fine, large = ground_noise(p.xz * 1.1 + 31.0) * middle;
    float grain = mix(0.5, small.x * 0.45 + large.x * 0.55, middle);
    uvec3 which;
    vec3 part;
    ground_pick(a, b, grain, which, part);
    // Pictures come from above, and on steep places from the side that looks at them most.
    vec3 side = pow(abs(normal), vec3(6));
    side /= side.x + side.y + side.z;
    Ground g = Ground(vec3(0), 0.0, vec3(0), 1.0);
    vec3 orm = vec3(0), bump = vec3(0);
    bool has_bumps = false;
    // One loop with one call: written out nine times it took the driver seconds to compile.
    side = max(side - 0.04, 0.0);
    side /= side.x + side.y + side.z;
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
        // Without pictures the ground still has clods, grains, and subtle rock strata bands on cliffs.
        bump = -vec3(small.y * 0.14 + large.y * 0.22, 0, small.z * 0.14 + large.z * 0.22);
        float steep = clamp((0.86 - abs(normal.y)) * 3.0, 0.0, 1.0);
        float strata = 0.88 + 0.12 * sin(p.y * 1.15 + large.x * 3.5);
        g.color *= mix(1.0, strata, steep);
        g.color *= 0.84 + 0.32 * grain;
        orm.r = 0.80 + 0.20 * grain;
    }
    g.color *= 0.78 + 0.44 * ground_patches(p);
    g.rough = orm.g;
    g.open = orm.r;
    bump -= normal * dot(bump, normal);
    g.normal = normalize(normal + bump);
    return g;
}
