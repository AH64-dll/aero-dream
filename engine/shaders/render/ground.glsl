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

// The two or three looks that matter most, with their parts. Sharp borders between grains, not a blur.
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
    // Each look has its own pattern of high and low places. Where a look is nearly gone only its peaks are left.
    vec3 high = part + 0.35 * vec3(grain, 1.0 - grain, abs(grain * 2.0 - 1.0)) * step(vec3(0.004), part);
    float top = max(high.x, max(high.y, high.z)) - 0.2;
    part = max(high - top, 0.0) * step(vec3(0.004), part);
    part /= max(part.x + part.y + part.z, 1e-5);
}

// Large patches of slightly different colour, so that no pattern is seen from afar.
float ground_patches(vec3 p) {
    return ground_noise(p.xz * 0.013).x * 0.5 + ground_noise(p.xz * 0.061 + 17.0).x * 0.3 + ground_noise(p.xz * 0.31 + 5.0).x * 0.2;
}

// For rays, which don't see details.
Ground ground_far(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal) {
    uvec3 which;
    vec3 part;
    ground_pick(a, b, 0.5, which, part);
    Ground g = Ground(vec3(0), 0.0, normal, 1.0);
    for (uint i = 0u; i < 3u; i++) {
        if (part[i] <= 0.0) continue;
        Material m = f.materials.at[first + which[i]];
        vec3 color = m.color.rgb;
        if (m.image != 0u) color *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), p.xz * m.repeat, 7.0).rgb;
        g.color += part[i] * color;
        g.rough += part[i] * m.roughness;
    }
    g.color *= 0.7 + 0.6 * ground_patches(p);
    return g;
}

// One look from one side. `at` is the place on it in metres, and `right` and `up` its two directions.
void ground_side(Material m, vec2 at, vec2 dx, vec2 dy, float weight, inout vec3 color, inout vec3 orm, inout vec2 lean) {
    at *= m.repeat;
    dx *= m.repeat;
    dy *= m.repeat;
    // The same picture again, larger and turned: two patterns that don't repeat together.
    mat2 turned = mat2(0.2, 0.13, -0.13, 0.2);
    vec3 c = m.color.rgb;
    if (m.image != 0u) {
        c *= 0.6 * textureGrad(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), at, dx, dy).rgb
            + 0.4 * textureGrad(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), turned * at, turned * dx, turned * dy).rgb;
    }
    color += weight * c;
    vec3 s = vec3(1);
    if (m.surface != 0u) s = textureGrad(sampler2D(textures[nonuniformEXT(m.surface)], samplers[SMOOTH_REPEAT]), at, dx, dy).rgb;
    orm += weight * vec3(s.r, s.g * m.roughness, s.b * m.metal);
    if (m.bumps != 0u) lean += weight * (textureGrad(sampler2D(textures[nonuniformEXT(m.bumps)], samplers[SMOOTH_REPEAT]), at, dx, dy).rg * 2.0 - 1.0);
}

// `px` and `py` are how far the place moves to the next pixel.
Ground ground_near(Frame f, uint first, vec4 a, vec4 b, vec3 p, vec3 normal, vec3 px, vec3 py) {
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
    for (uint i = 0u; i < 3u; i++) {
        if (part[i] <= 0.0) continue;
        Material m = f.materials.at[first + which[i]];
        has_bumps = has_bumps || m.bumps != 0u;
        vec2 lean = vec2(0);
        float rest = 0.0;
        if (side.y > 0.04) {
            ground_side(m, p.xz, px.xz, py.xz, part[i] * side.y, g.color, orm, lean);
            bump += vec3(lean.x, 0, lean.y);
            rest += side.y;
        }
        if (side.x > 0.04) {
            lean = vec2(0);
            ground_side(m, p.zy, px.zy, py.zy, part[i] * side.x, g.color, orm, lean);
            bump += vec3(0, lean.y, lean.x);
            rest += side.x;
        }
        if (side.z > 0.04) {
            lean = vec2(0);
            ground_side(m, p.xy, px.xy, py.xy, part[i] * side.z, g.color, orm, lean);
            bump += vec3(lean.x, lean.y, 0);
            rest += side.z;
        }
        float missing = part[i] * (1.0 - rest);
        g.color += missing * m.color.rgb * (m.image != 0u ? 0.0 : 1.0);
        orm += missing * vec3(1, m.roughness, 0);
    }
    if (!has_bumps) {
        // Without pictures the ground still has clods and grains.
        bump = -vec3(small.y * 0.16 + large.y * 0.22, 0, small.z * 0.16 + large.z * 0.22);
        g.color *= 0.8 + 0.4 * grain;
        orm.r = 0.75 + 0.25 * grain;
    }
    g.color *= 0.7 + 0.6 * ground_patches(p);
    g.rough = orm.g;
    g.open = orm.r;
    bump -= normal * dot(bump, normal);
    g.normal = normalize(normal + bump);
    return g;
}
