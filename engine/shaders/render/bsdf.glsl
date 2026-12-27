// What a surface does with light.

// Light that a surface sends to the eye for light from `l`: matt and mirrored parts.
vec3 surface(vec3 n, vec3 v, vec3 l, vec3 matt, vec3 shine, float rough) {
    float nl = clamp(dot(n, l), 0.0, 1.0), nv = max(dot(n, v), 1e-3);
    if (nl <= 0.0) return vec3(0);
    vec3 h = normalize(v + l);
    float nh = clamp(dot(n, h), 0.0, 1.0), lh = clamp(dot(l, h), 0.0, 1.0);
    float a = rough * rough, a2 = a * a;
    float d = a2 / (PI * pow((nh * a2 - nh) * nh + 1.0, 2.0));
    float g = 0.5 / max(nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2), 1e-5);
    vec3 fresnel = shine + (1.0 - shine) * pow(1.0 - lh, 5.0);
    // What is seen from behind, as leaves are whose normals follow the crown, mirrors nothing.
    fresnel *= smoothstep(-0.25, 0.1, dot(n, v));
    return (matt / PI * (1.0 - fresnel) + fresnel * d * g) * nl;
}

// How much of the light a matt surface takes from a direction: `nl` is the cosine, below 0 on the far side. In waxy ones
// light wanders around, so that it also comes out where it doesn't arrive. How far it gets is not in here.
float taken(float nl, float waxy) {
    return max(nl, 0.0) * (1.0 - 0.5 * waxy) + 0.25 * waxy * (1.0 + max(-nl, 0.0));
}
// The part of light that gets through so many metres of it.
float wanders(float thick, float waxy) { return exp(-thick / (0.1 * waxy + 1e-4)); }

// The same as `surface`, with everything that materials can have on top.
vec3 surface_rich(vec3 n, vec3 v, vec3 l, vec3 matt, vec3 shine, float rough, Rich rich) {
    float at = dot(n, l), nl = clamp(at, 0.0, 1.0), nv = max(dot(n, v), 1e-3);
    vec3 result = surface(n, v, l, matt, shine * (1.0 - 0.7 * rich.fuzz), rough);
    if (rich.waxy > 0.0) {
        // Light that went a long way inside has more of its colour.
        float most = max(max(matt.r, matt.g), max(matt.b, 1e-4));
        vec3 deep = mix(matt, matt * matt / most, clamp(0.5 - at, 0.0, 1.0));
        result += (taken(at, rich.waxy) * deep - nl * matt) / PI * (1.0 - shine);
    }
    if (nl <= 0.0) return max(result, vec3(0));
    vec3 h = normalize(v + l);
    float nh = clamp(dot(n, h), 0.0, 1.0), lh = clamp(dot(l, h), 0.0, 1.0);
    if (rich.fuzz > 0.0) {
        // Fibres stand up, so they shine where the surface is seen from the side.
        float side = sqrt(max(1.0 - nh * nh, 0.0));
        result += sqrt(matt) * (rich.fuzz * 0.6 * (2.0 + 1.0 / 0.4) * pow(side, 1.0 / 0.4) / (2.0 * PI) / (4.0 * (nl + nv - nl * nv)) * nl);
    }
    if (rich.coat > 0.0) {
        float a = rich.coat_rough * rich.coat_rough, a2 = a * a;
        float d = a2 / (PI * pow((nh * a2 - nh) * nh + 1.0, 2.0));
        float g = 0.5 / max(nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2), 1e-5);
        float back = rich.coat * (0.04 + 0.96 * pow(1.0 - lh, 5.0));
        // The layer below gets what the coat doesn't mirror.
        result = result * (1.0 - back) + back * d * g * nl;
    }
    return max(result, vec3(0));
}

// How much a surface mirrors of light from everywhere.
vec3 mirrored(vec3 shine, float rough, float nv) {
    vec4 e = rough * vec4(-1, -0.0275, -0.572, 0.022) + vec4(1, 0.0425, 1.04, -0.04);
    float e4 = min(e.x * e.x, exp2(-9.28 * nv)) * e.x + e.y;
    vec2 env = vec2(-1.04, 1.04) * e4 + e.zw;
    return shine * env.x + env.y;
}

// How strong a lamp is at a point, and the way to it.
vec3 lamp_at(Light light, vec3 at, out vec3 l, out float far) {
    vec3 to = light.position - at;
    float far2 = dot(to, to);
    far = sqrt(max(far2, 1e-6));
    l = to / far;
    float part = far2 / (light.reach * light.reach);
    if (part >= 1.0) return vec3(0);
    float fades = pow(1.0 - part * part, 2.0) / max(far2, light.size * light.size + 1e-4);
    if (light.cone > -1.0) fades *= smoothstep(light.cone, mix(light.cone, 1.0, 0.15), dot(-l, light.forward));
    return light.color * fades;
}

// The lamps that reach a point: where their list starts, and how many there are.
uvec2 lamps_near(Frame f, vec3 at) {
    if (f.light_count == 0u) return uvec2(0);
    for (uint i = 0u; i < 4u; i++) {
        ivec3 c = ivec3(floor(at / f.cells.sizes[i])) - f.cells.corners[i];
        if (any(lessThan(c, ivec3(0))) || any(greaterThanEqual(c, ivec3(16)))) continue;
        uint start = f.cells.starts.at[i * 4096u + uint(c.x + (c.y + c.z * 16) * 16)];
        return uvec2(start >> 6, start & 63u);
    }
    return uvec2(0);
}

// Random numbers that look like noise but are the same in each run.
uint stir(uint x) {
    x ^= x >> 16; x *= 0x7feb352du;
    x ^= x >> 15; x *= 0x846ca68bu;
    return x ^ (x >> 16);
}
float chance(inout uint seed) {
    seed = seed * 747796405u + 2891336453u;
    uint x = ((seed >> ((seed >> 28) + 4u)) ^ seed) * 277803737u;
    return float((x >> 22) ^ x) * (1.0 / 4294967808.0);
}

// Two directions that make a right angle with `n` and with each other.
void sides(vec3 n, out vec3 a, out vec3 b) {
    float s = n.z >= 0.0 ? 1.0 : -1.0, k = -1.0 / (s + n.z), m = n.x * n.y * k;
    a = vec3(1.0 + s * n.x * n.x * k, s * m, -s * n.x);
    b = vec3(m, s + n.y * n.y * k, -n.y);
}
