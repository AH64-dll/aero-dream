// Rays through the whole scene, and what they find. Needs frame.glsl, bsdf.glsl and around.glsl.
#extension GL_EXT_ray_query : require
#include "render/ground.glsl"
#include "render/air_noise.glsl"
#include "render/weather.glsl"

// Matches kept.rs: 1 is anything solid, 2 is glass, 4 is anything solid with leaves that have no holes, which takes a third
// of the time. Programs that only want to know what light comes from everywhere choose that before they include this.
#ifndef SOLID
#define SOLID 1u
#endif
struct Hit { float far; uint instance; uint triangle; vec2 share; };

// Whether there is no hole where a ray meets a triangle. Only asked for things that can have some. Glass is a hole, unless
// the ray looks for it.
bool is_solid(Frame f, uint number, uint triangle, vec2 where, bool sees_glass) {
    Instance instance = f.instances.at[number];
    Mesh mesh = f.meshes.at[instance.mesh];
    Material m = f.materials.at[instance.material];
    if (m.clear > 0.5) return sees_glass;
    if (((m.flags >> 8u) & 255u) >= FALLING) return false;
    vec3 share = vec3(1.0 - where.x - where.y, where);
    vec2 uv = vec2(0);
    float alpha = m.color.a;
    for (uint i = 0u; i < 3u; i++) uv += share[i] * hit_vertices(mesh).at[mesh.rays.at[triangle * 3u + i]].uv;
    if (m.image != 0u) {
        float cur = tex_current_mip(f, m.image);
        alpha *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), uv * m.repeat, max(1.0 - cur, 0.0)).a;
    }
    return alpha > ((m.flags & THIN) != 0u ? 0.5 : m.cutoff);
}

// Leaves let a third of the light through. That a third of them throws no shadow at all looks the same under a tree, costs
// nothing, and doesn't flicker.
bool lets_light_by(Frame f, uint number, uint triangle) {
    Material m = f.materials.at[f.instances.at[number].material];
    uint seed = triangle * 2654435761u + number * 97u;
    return m.waxy >= 0.5 && (m.flags & HOLES) != 0u && (seed ^ seed >> 15) % 100u < 36u;
}

// Whether something solid is on the way. Glass doesn't count.
bool is_blocked(Frame f, vec3 from, vec3 way, float reach) {
    rayQueryEXT ray;
    rayQueryInitializeEXT(ray, accelerationStructureEXT(f.rays), gl_RayFlagsTerminateOnFirstHitEXT, SOLID, from, 0.0, way, reach);
    while (rayQueryProceedEXT(ray)) {
        uint number = uint(rayQueryGetIntersectionInstanceCustomIndexEXT(ray, false)), triangle = uint(rayQueryGetIntersectionPrimitiveIndexEXT(ray, false));
        if (!lets_light_by(f, number, triangle) && is_solid(f, number, triangle, rayQueryGetIntersectionBarycentricsEXT(ray, false), false)) rayQueryConfirmIntersectionEXT(ray);
    }
    return rayQueryGetIntersectionTypeEXT(ray, true) != gl_RayQueryCommittedIntersectionNoneEXT;
}

// How much light gets along a ray: nothing past solid things, and less where glass is on the way. Counting its sides would
// stop at each of them, which took longer than all else.
// Whoever has no need to know about glass doesn't `mind` it.
float gets_through(Frame f, vec3 from, vec3 way, float reach, bool minds) {
    if (is_blocked(f, from, way, reach)) return 0.0;
    if (!minds || (f.flags & GLASS) == 0u) return 1.0;
    rayQueryEXT ray;
    rayQueryInitializeEXT(ray, accelerationStructureEXT(f.rays), gl_RayFlagsTerminateOnFirstHitEXT | gl_RayFlagsOpaqueEXT, 2u, from, 0.0, way, reach);
    rayQueryProceedEXT(ray);
    return rayQueryGetIntersectionTypeEXT(ray, true) != gl_RayQueryCommittedIntersectionNoneEXT ? 0.72 : 1.0;
}

float gets_through(Frame f, vec3 from, vec3 way, float reach) { return gets_through(f, from, way, reach, true); }

// From a piece of a leaf to the triangle that it was cut out of. Matches cutout.rs.
void whole_leaf(Frame f, inout Hit hit) {
    uint word = f.meshes.at[f.instances.at[hit.instance].mesh].cut.at[hit.triangle], code = word >> 20;
    vec3 a = vec3(1, 0, 0), b = vec3(0, 1, 0), c = vec3(0, 0, 1);
    for (uint i = 0u; i < code >> 6; i++) {
        uint k = code >> (2u * i) & 3u;
        vec3 ab = (a + b) * 0.5, bc = (b + c) * 0.5, ca = (c + a) * 0.5;
        if (k == 0u) { b = ab; c = ca; }
        else if (k == 1u) { a = ab; c = bc; }
        else if (k == 2u) { a = ca; b = bc; }
        else { a = bc; b = ca; c = ab; }
    }
    vec3 at = a * (1.0 - hit.share.x - hit.share.y) + b * hit.share.x + c * hit.share.y;
    hit.triangle = word & 0xfffffu;
    hit.share = at.yz;
}

bool trace_to(Frame f, vec3 from, vec3 way, float reach, bool sees_glass, out Hit hit) {
    rayQueryEXT ray;
    rayQueryInitializeEXT(ray, accelerationStructureEXT(f.rays), gl_RayFlagsNoneEXT, sees_glass ? SOLID | 2u : SOLID, from, 0.0, way, reach);
    while (rayQueryProceedEXT(ray)) {
        if (is_solid(f, uint(rayQueryGetIntersectionInstanceCustomIndexEXT(ray, false)), uint(rayQueryGetIntersectionPrimitiveIndexEXT(ray, false)), rayQueryGetIntersectionBarycentricsEXT(ray, false), sees_glass)) {
            rayQueryConfirmIntersectionEXT(ray);
        }
    }
    if (rayQueryGetIntersectionTypeEXT(ray, true) == gl_RayQueryCommittedIntersectionNoneEXT) {
        hit.far = reach;
        return false;
    }
    hit.far = rayQueryGetIntersectionTEXT(ray, true);
    hit.instance = uint(rayQueryGetIntersectionInstanceCustomIndexEXT(ray, true));
    hit.triangle = uint(rayQueryGetIntersectionPrimitiveIndexEXT(ray, true));
    hit.share = rayQueryGetIntersectionBarycentricsEXT(ray, true);
    // Matches CUT in kept.rs.
    if (SOLID == 1u && hit.instance >> 23 != 0u) {
        hit.instance &= 0x7fffffu;
        whole_leaf(f, hit);
    }
    return true;
}

bool trace(Frame f, vec3 from, vec3 way, float reach, out Hit hit) { return trace_to(f, from, way, reach, false, hit); }

struct Found { vec3 at; vec3 normal; vec3 face; vec3 color; float rough; float metal; vec3 glow; bool is_back; float waxy; };

// Snow on what a ray met.
void snowed(Frame f, inout Found o) {
    if (f.weather == 0ul) return;
    Weather w = Weather(f.weather);
    if (w.white <= 0.0 || o.normal.y < 0.2) return;
    float lies = smoothstep(0.0, 0.22, o.normal.y - mix(1.15, 0.3, w.white * exposed_at(w, f.eye, o.at, 1.0, 0.0, 0.0)));
    o.color = mix(o.color, vec3(0.80, 0.84, 0.90), lies);
    o.rough = mix(o.rough, 0.8, lies);
    o.metal *= 1.0 - lies;
    o.glow *= 1.0 - lies;
}

Found found(Frame f, Hit hit, vec3 from, vec3 way) {
    Instance instance = f.instances.at[hit.instance];
    Mesh mesh = f.meshes.at[instance.mesh];
    Vertex v[3];
    vec3 world[3];
    vec4 tone[3];
    Material m = f.materials.at[instance.material];
    bool is_ground = (m.flags & GROUND) != 0u;
    vec3 share = vec3(1.0 - hit.share.x - hit.share.y, hit.share);
    vec4 looks[2] = vec4[2](vec4(0), vec4(0));
    for (uint i = 0u; i < 3u; i++) {
        uint corner = mesh.rays.at[hit.triangle * 3u + i];
        v[i] = hit_vertices(mesh).at[corner];
        world[i] = place(instance.rows, v[i].position);
        tone[i] = uint64_t(mesh.colors) == 0 || is_ground ? vec4(1) : unpackUnorm4x8(mesh.colors.at[corner]);
        tone[i].rgb *= tone[i].rgb;
        if (is_ground) {
            looks[0] += share[i] * unpackUnorm4x8(mesh.colors.at[corner * 2u]);
            looks[1] += share[i] * unpackUnorm4x8(mesh.colors.at[corner * 2u + 1u]);
        }
    }
    vec3 normal = share.x * unfold(v[0].normal) + share.y * unfold(v[1].normal) + share.z * unfold(v[2].normal);
    vec3 r0 = instance.rows[0].xyz, r1 = instance.rows[1].xyz, r2 = instance.rows[2].xyz;
    normal = normalize(vec3(dot(cross(r1, r2), normal), dot(cross(r2, r0), normal), dot(cross(r0, r1), normal)));
    Found o;
    o.at = from + way * hit.far;
    o.face = normalize(cross(world[1] - world[0], world[2] - world[0]));
    // Leaves have no inside: they are lit through from both sides.
    o.waxy = m.waxy;
    o.is_back = dot(o.face, normal) * dot(o.face, way) > 0.0 && m.waxy < 0.5;
    if (dot(o.face, way) > 0.0) o.face = -o.face;
    if (dot(o.face, normal) < 0.0) normal = -normal;
    o.normal = normal;
    if (is_ground) {
        Ground g = ground_far(f, m.first_look, looks[0], looks[1], o.at, normal);
        o.color = g.color;
        o.rough = g.rough;
        o.metal = 0.0;
        o.glow = vec3(0);
    } else {
        vec4 mixed = share.x * tone[0] + share.y * tone[1] + share.z * tone[2];
        // Where the corners' colour is the whole colour (see RAW), the material and its picture count for nothing. Whole
        // triangles at a time and by the colour's last part alone: asking for the flag too, or keeping a second colour for
        // later, doubled the time of every ray (0.15 -> 0.32 ms in the fog scene).
        if (mixed.a < 0.05) {
            m.color = vec4(1);
            m.image = 0u;
        }
        vec3 color = m.color.rgb * mixed.rgb;
        vec2 uv = (share.x * v[0].uv + share.y * v[1].uv + share.z * v[2].uv) * m.repeat;
        float level = clamp(2.0 + log2(1.0 + hit.far), 0.0, 6.0);
        if (m.image != 0u) {
            float cur = tex_current_mip(f, m.image);
            color *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), uv, max(level - cur, 0.0)).rgb;
        }
        o.color = color;
        o.rough = m.roughness;
        o.metal = m.metal;
        if (m.surface != 0u) {
            float cur = tex_current_mip(f, m.surface);
            vec3 s = textureLod(sampler2D(textures[nonuniformEXT(m.surface)], samplers[SMOOTH_REPEAT]), uv, max(level - cur, 0.0)).rgb;
            o.rough *= s.g;
            o.metal *= s.b;
        }
        o.glow = m.glow * color + m.shine;
        if (m.shine_image != 0u) {
            float cur = tex_current_mip(f, m.shine_image);
            o.glow = m.glow * color + m.shine * textureLod(sampler2D(textures[nonuniformEXT(m.shine_image)], samplers[SMOOTH_REPEAT]), uv, max(level - cur, 0.0)).rgb;
        }
    }
    snowed(f, o);
    return o;
}

// Light that leaves a found point back along the ray. One more ray looks for the sun or one lamp, chosen by how much each
// matters: a single place for it in the program lets neighbours trace theirs together, which halves the time.
vec3 lit(Frame f, Found p, vec3 way, inout uint seed, bool asks) {
    // Rays see the matt part of metals too, since what they mirror isn't followed any further.
    vec3 matt = p.color * (1.0 - p.metal * 0.5);
    vec3 from = p.at + p.face * (0.002 + 0.0005 * distance(p.at, f.eye));
    vec3 light = vec3(0);
    float toward = dot(p.normal, f.sun);
    vec3 sun = vec3(0);
    if (toward < 0.0 && p.waxy >= 0.5) {
        toward *= -0.7 * p.waxy;
        from -= p.face * (0.004 + 0.001 * distance(p.at, f.eye));
    }
    if (toward > 0.0 && f.sun.y > -0.05) sun = f.sun_color * (toward * smoothstep(-0.05, 0.02, f.sun.y) * cloud_shade(f, p.at));
    // One lamp, chosen by how much it matters.
    uvec2 near = lamps_near(f, p.at);
    float sum = 0.0;
    vec3 chosen = vec3(0), chosen_way = vec3(0);
    float chosen_far = 0.0, chosen_weight = 0.0;
    for (uint i = 0u; i < near.y; i++) {
        vec3 l;
        float far;
        vec3 power = lamp_at(f.lights.at[f.cells.list.at[near.x + i]], p.at, l, far) * max(dot(p.normal, l), 0.0);
        float w = luminance(power);
        if (w <= 0.0) continue;
        sum += w;
        if (chance(seed) * sum < w) { chosen = power; chosen_way = l; chosen_far = far; chosen_weight = w; }
    }
    if (chosen_weight > 0.0) chosen *= sum / chosen_weight;
    float suns = luminance(sun);
    if (suns + sum > 0.0) {
        bool is_sun = chance(seed) * (suns + sum) < suns;
        vec3 power = is_sun ? sun * ((suns + sum) / suns) : chosen * ((suns + sum) / sum);
        light = power * gets_through(f, from, is_sun ? f.sun : chosen_way, is_sun ? 1000.0 : max(chosen_far - 0.05, 0.0), is_sun);
    }
    vec3 result = p.glow + matt * light / PI;
    Around known = around(f, p.at, p.normal, -way, asks, chance(seed));
    result += matt * arrives(known.r, known.g, known.b, p.normal);
    if (p.waxy >= 0.5) result += matt * (0.7 * p.waxy) * arrives(known.r, known.g, known.b, -p.normal);
    vec3 shine = p.color * p.metal * 0.5;
    if (p.metal > 0.0) result += shine * arrives(known.r, known.g, known.b, reflect(way, p.normal));
    return result;
}

vec3 sky_seen(Frame f, vec3 way, float level) {
    return sky_look(f, way, level).rgb * f.sky_light;
}
