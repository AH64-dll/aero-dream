// Rays through the whole scene, and what they find. Needs frame.glsl, bsdf.glsl and around.glsl.
#extension GL_EXT_ray_query : require

struct Hit { float far; uint instance; uint triangle; vec2 share; };

bool is_blocked(Frame f, vec3 from, vec3 way, float reach) {
    rayQueryEXT ray;
    rayQueryInitializeEXT(ray, accelerationStructureEXT(f.rays), gl_RayFlagsOpaqueEXT | gl_RayFlagsTerminateOnFirstHitEXT, 0xffu, from, 0.0, way, reach);
    while (rayQueryProceedEXT(ray)) {}
    return rayQueryGetIntersectionTypeEXT(ray, true) != gl_RayQueryCommittedIntersectionNoneEXT;
}

bool trace(Frame f, vec3 from, vec3 way, float reach, out Hit hit) {
    rayQueryEXT ray;
    rayQueryInitializeEXT(ray, accelerationStructureEXT(f.rays), gl_RayFlagsOpaqueEXT, 0xffu, from, 0.0, way, reach);
    while (rayQueryProceedEXT(ray)) {}
    if (rayQueryGetIntersectionTypeEXT(ray, true) == gl_RayQueryCommittedIntersectionNoneEXT) {
        hit.far = reach;
        return false;
    }
    hit.far = rayQueryGetIntersectionTEXT(ray, true);
    hit.instance = uint(rayQueryGetIntersectionInstanceCustomIndexEXT(ray, true));
    hit.triangle = uint(rayQueryGetIntersectionPrimitiveIndexEXT(ray, true));
    hit.share = rayQueryGetIntersectionBarycentricsEXT(ray, true);
    return true;
}

struct Found { vec3 at; vec3 normal; vec3 face; vec3 color; float rough; float metal; vec3 glow; bool is_back; };

Found found(Frame f, Hit hit, vec3 from, vec3 way) {
    Instance instance = f.instances.at[hit.instance];
    Mesh mesh = f.meshes.at[instance.mesh];
    Vertex v[3];
    vec3 world[3];
    for (uint i = 0u; i < 3u; i++) {
        v[i] = mesh.vertices.at[mesh.rays.at[hit.triangle * 3u + i]];
        world[i] = place(instance.rows, v[i].position);
    }
    vec3 share = vec3(1.0 - hit.share.x - hit.share.y, hit.share);
    vec3 normal = share.x * unfold(v[0].normal) + share.y * unfold(v[1].normal) + share.z * unfold(v[2].normal);
    vec3 r0 = instance.rows[0].xyz, r1 = instance.rows[1].xyz, r2 = instance.rows[2].xyz;
    normal = normalize(vec3(dot(cross(r1, r2), normal), dot(cross(r2, r0), normal), dot(cross(r0, r1), normal)));
    Found o;
    o.at = from + way * hit.far;
    o.face = normalize(cross(world[1] - world[0], world[2] - world[0]));
    o.is_back = dot(o.face, normal) * dot(o.face, way) > 0.0;
    if (dot(o.face, way) > 0.0) o.face = -o.face;
    if (dot(o.face, normal) < 0.0) normal = -normal;
    o.normal = normal;
    Material m = f.materials.at[instance.material];
    vec4 color = m.color;
    if (m.image != 0u) {
        vec2 uv = share.x * v[0].uv + share.y * v[1].uv + share.z * v[2].uv;
        color *= textureLod(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), uv * m.repeat, clamp(2.0 + log2(1.0 + hit.far), 0.0, 6.0));
    }
    o.color = color.rgb;
    o.rough = m.roughness;
    o.metal = m.metal;
    o.glow = m.glow * color.rgb;
    return o;
}

// Light that leaves a found point back along the ray.
vec3 lit(Frame f, Found p, vec3 way, inout uint seed, bool asks) {
    // Rays see the matt part of metals too, since what they mirror isn't followed any further.
    vec3 matt = p.color * (1.0 - p.metal * 0.5);
    vec3 from = p.at + p.face * (0.002 + 0.0005 * distance(p.at, f.eye));
    vec3 light = vec3(0);
    float toward = dot(p.normal, f.sun);
    if (toward > 0.0 && f.sun.y > -0.05 && !is_blocked(f, from, f.sun, 1000.0)) {
        light += f.sun_color * toward * smoothstep(-0.05, 0.02, f.sun.y);
    }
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
    if (chosen_weight > 0.0 && !is_blocked(f, from, chosen_way, max(chosen_far - 0.05, 0.0))) light += chosen * (sum / chosen_weight);
    vec3 result = p.glow + matt * light / PI;
    Around known = around(f, p.at, p.normal, -way, asks, chance(seed));
    result += matt * arrives(known.r, known.g, known.b, p.normal);
    vec3 shine = p.color * p.metal * 0.5;
    if (p.metal > 0.0) result += shine * arrives(known.r, known.g, known.b, reflect(way, p.normal));
    return result;
}

vec3 sky_seen(Frame f, vec3 way, float level) {
    return textureLod(sampler2D(textures[f.sky], samplers[SMOOTH_REPEAT]), sky_uv(way), level).rgb * f.sky_light;
}
