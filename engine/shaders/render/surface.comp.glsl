#version 460
// Works out the surface of each pixel from the triangle that owns it: colour, normal, roughness and movement.
#include "render/frame.glsl"
#include "render/ground.glsl"
#include "render/grain.glsl"
layout(local_size_x = 8, local_size_y = 8) in;
layout(push_constant, scalar) uniform Push { Frame frame; uint color; uint normal; uint motion; uint glow; } push;

void main() {
    Frame f = push.frame;
    ivec2 pixel = ivec2(gl_GlobalInvocationID.xy);
    if (any(greaterThanEqual(pixel, ivec2(f.size)))) return;
    uvec2 owner = texelFetch(texture_ids[f.visible], pixel, 0).xy;
    vec2 ndc = (vec2(pixel) + 0.5) / f.size * 2.0 - 1.0;
    if (owner.x == 0u) {
        // The sky moves only when the camera turns.
        vec4 far = f.inverse_matrix * vec4(ndc, 1e-6, 1);
        vec3 way = normalize(far.xyz / far.w - f.eye);
        vec4 now = f.steady * vec4(f.eye + way * 1e5, 1), before = f.steady_before * vec4(f.eye + way * 1e5, 1);
        vec2 motion = f.flat_height > 0.0 ? vec2(0) : (now.xy / now.w - before.xy / before.w) * 0.5;
        imageStore(images[push.motion], pixel, vec4(motion, 0, 0));
        imageStore(images[push.color], pixel, vec4(0));
        imageStore(images[push.normal], pixel, vec4(0));
        imageStore(images[push.glow], pixel, vec4(0));
        return;
    }
    Instance instance = f.instances.at[owner.x - 1u];
    Mesh mesh = f.meshes.at[instance.mesh];
    Cluster cluster = mesh.clusters.at[owner.y >> 7];
    uint three = mesh.triangles.at[cluster.first_triangle + (owner.y & 127u)];
    Vertex v[3];
    uint corner[3];
    vec3 world[3];
    vec4 clip[3], tone[3];
    for (int i = 0; i < 3; i++) {
        corner[i] = mesh.corners.at[cluster.first_vertex + ((three >> (8 * i)) & 255u)];
        v[i] = mesh.vertices.at[corner[i]];
        world[i] = without_head(f, instance, mesh, corner[i], in_wind(f, instance, place(instance.rows, v[i].position), v[i].uv, f.leaf_time));
        clip[i] = f.matrix * vec4(world[i], 1);
    }
    // How much each corner counts here, with perspective, and how that changes to the next pixel. Seen from this pixel, and
    // without dividing by how far a corner is: one may be right beside the eye.
    vec3 w = vec3(clip[0].w, clip[1].w, clip[2].w);
    vec2 a = clip[0].xy - ndc * w.x, b = clip[1].xy - ndc * w.y, c = clip[2].xy - ndc * w.z;
    vec3 part = vec3(b.x * c.y - b.y * c.x, c.x * a.y - c.y * a.x, a.x * b.y - a.y * b.x);
    vec3 dx = vec3(b.y * w.z - c.y * w.y, c.y * w.x - a.y * w.z, a.y * w.y - b.y * w.x) * (2.0 / f.size.x);
    vec3 dy = vec3(c.x * w.y - b.x * w.z, a.x * w.z - c.x * w.x, b.x * w.x - a.x * w.y) * (2.0 / f.size.y);
    float over = part.x + part.y + part.z, sum_x = dx.x + dx.y + dx.z, sum_y = dy.x + dy.y + dy.z;
    vec3 share = part / over;
    vec3 share_x = (part + dx) / (over + sum_x) - share, share_y = (part + dy) / (over + sum_y) - share;

    vec2 uv = share.x * v[0].uv + share.y * v[1].uv + share.z * v[2].uv;
    vec2 uv_x = share_x.x * v[0].uv + share_x.y * v[1].uv + share_x.z * v[2].uv;
    vec2 uv_y = share_y.x * v[0].uv + share_y.y * v[1].uv + share_y.z * v[2].uv;
    vec3 normal = share.x * unfold(v[0].normal) + share.y * unfold(v[1].normal) + share.z * unfold(v[2].normal);
    // Right for any scale: normals turn with the cofactors of the matrix.
    vec3 r0 = instance.rows[0].xyz, r1 = instance.rows[1].xyz, r2 = instance.rows[2].xyz;
    normal = normalize(vec3(dot(cross(r1, r2), normal), dot(cross(r2, r0), normal), dot(cross(r0, r1), normal)));
    vec3 position = share.x * world[0] + share.y * world[1] + share.z * world[2];
    vec3 to_eye = f.eye - position;
    if (f.flat_height > 0.0) {
        // Everything is seen from the same direction.
        vec4 front = f.inverse_matrix * vec4(0, 0, 0.9, 1), back = f.inverse_matrix * vec4(0, 0, 0.1, 1);
        to_eye = front.xyz / front.w - back.xyz / back.w;
    }
    vec3 face = cross(world[1] - world[0], world[2] - world[0]);
    if (dot(face, to_eye) < 0.0 && dot(normal, to_eye) < 0.0) normal = -normal;

    Material m = f.materials.at[instance.material];
    vec4 color = m.color, raw = vec4(0);
    uint stuff = 0u;
    bool is_ground = (m.flags & GROUND) != 0u, is_box = mesh.is_sided == 1u, is_broken = (m.flags & RAW) != 0u, is_metric = (m.flags & METRIC) != 0u;
    if (uint64_t(mesh.colors) != 0 && !is_ground) {
        for (int i = 0; i < 3; i++) tone[i] = unpackUnorm4x8(mesh.colors.at[corner[i]]);
        vec4 mixed = share.x * tone[0] + share.y * tone[1] + share.z * tone[2];
        if (is_broken) {
            // The last part is 1 where the wall's own look goes on. Near 0 it says what a face is made of, and the rest is its
            // whole colour. A bit below 1 it says what a wall without a picture is made of.
            is_box = mixed.a > 0.05;
            if (!is_box) {
                stuff = uint(mixed.a * 255.0 + 0.5);
                raw = vec4(mixed.rgb, 1.0);
            } else if (m.image == 0u) {
                stuff = uint((1.0 - mixed.a) * 255.0 + 0.5);
                is_metric = is_metric || stuff != 0u;
            }
            mixed.a = 1.0;
        }
        color *= mixed;
    }
    if (is_metric && is_box) {
        // Bricks stay as large as bricks on a wall of any size.
        vec2 u1 = v[1].uv - v[0].uv, u2 = v[2].uv - v[0].uv;
        vec3 e1 = world[1] - world[0], e2 = world[2] - world[0];
        if (is_broken) {
            // Pieces aren't flat, but their picture is: seen straight from the side of the wall that it was on.
            e1 = v[1].position - v[0].position;
            e2 = v[2].position - v[0].position;
            vec3 way = abs(cross(e1, e2));
            vec3 flat_way = way.x > max(way.y, way.z) ? vec3(0, 1, 1) : way.y > way.z ? vec3(1, 0, 1) : vec3(1, 1, 0);
            e1 *= flat_way;
            e2 *= flat_way;
        }
        vec2 metres = vec2(length(e1 * u2.y - e2 * u1.y), length(e2 * u1.x - e1 * u2.x)) / max(abs(u1.x * u2.y - u2.x * u1.y), 1e-6);
        uv *= metres;
        uv_x *= metres;
        uv_y *= metres;
    }
    uint fb_cands[4];
    uint fb_count = 0u;
    uint fb_entry = 0u;
    if (m.image != 0u) {
        uint rel;
        color *= sample_streamed(f, m.image, uv * m.repeat, uv_x * m.repeat, uv_y * m.repeat, rel);
        fb_cands[fb_count++] = (m.image << 8u) | rel;
    }
    color.rgb = mix(color.rgb, raw.rgb, raw.a);
    if ((m.flags & GRID) != 0u) {
        // A quiet grid of metres, for floors that have no material yet. Lines get thinner with distance, not jagged.
        vec3 side = abs(normal);
        vec2 at = side.y > 0.6 ? position.xz : side.x > side.z ? position.zy : position.xy;
        vec3 px = share_x.x * world[0] + share_x.y * world[1] + share_x.z * world[2];
        vec3 py = share_y.x * world[0] + share_y.y * world[1] + share_y.z * world[2];
        float wide = max(length(px), length(py));
        for (int i = 0; i < 2; i++) {
            float cell = i == 0 ? 1.0 : 5.0;
            vec2 off = abs(fract(at / cell - 0.5) - 0.5) * cell;
            float width = (i == 0 ? 0.01 : 0.02);
            float line = 1.0 - smoothstep(width, width + max(wide, 0.002) * 1.5, min(off.x, off.y));
            float seen = clamp(width * 6.0 / max(wide, 1e-4), 0.0, 1.0);
            color.rgb *= 1.0 - 0.28 * line * seen;
        }
    }
    vec3 before = vec3(0);
    for (int i = 0; i < 3; i++) before += share[i] * without_head(f, instance, mesh, corner[i], in_wind(f, instance, place(instance.before, mesh.before.at[corner[i]].position), v[i].uv, f.leaf_time_before));
    vec4 now_clip = f.steady * vec4(position, 1), before_clip = f.steady_before * vec4(before, 1);
    vec2 motion = (now_clip.xy / now_clip.w - before_clip.xy / before_clip.w) * 0.5;

    // Rays start where the round thing would be that these flat triangles stand for, or it would put shadows on itself.
    // They also hit other triangles than the ones that are drawn, by as much as either is wrong.
    float lift = 0.0;
    for (int i = 0; i < 3; i++) lift += share[i] * max(dot(world[i] - position, normalize(turn(instance.rows, unfold(v[i].normal)))), 0.0);
    lift += 0.002 + 0.0004 * (f.flat_height > 0.0 ? f.flat_height : length(to_eye)) + (cluster.own_error * mesh.unit + mesh.ray_error) * instance.size;

    // Rough enough that the change of the normal within a pixel doesn't sparkle.
    vec3 bend = share_x.x * unfold(v[0].normal) + share_x.y * unfold(v[1].normal) + share_x.z * unfold(v[2].normal);
    float rough = m.roughness, metal = m.metal, open = 1.0;
    if (m.surface != 0u && stuff == 0u) {
        uint rel;
        vec3 s = sample_streamed(f, m.surface, uv * m.repeat, uv_x * m.repeat, uv_y * m.repeat, rel).rgb;
        open = s.r;
        rough *= s.g;
        metal *= s.b;
        fb_cands[fb_count++] = (m.surface << 8u) | rel;
    }
    if (is_ground) {
        vec4 looks[2] = vec4[2](vec4(0), vec4(0));
        for (int i = 0; i < 3; i++) {
            looks[0] += share[i] * unpackUnorm4x8(mesh.colors.at[corner[i] * 2u]);
            looks[1] += share[i] * unpackUnorm4x8(mesh.colors.at[corner[i] * 2u + 1u]);
        }
        vec3 px = share_x.x * world[0] + share_x.y * world[1] + share_x.z * world[2];
        vec3 py = share_y.x * world[0] + share_y.y * world[1] + share_y.z * world[2];
        Ground g = ground_near(f, m.first_look, looks[0], looks[1], position, normal, px, py, fb_entry);
        color.rgb = g.color;
        rough = g.rough;
        open = g.open;
        normal = g.normal;
    }
    if (stuff != 0u) {
        Grain g = grain_of(stuff, color.rgb, rough, metal, uv, max(length(uv_x), length(uv_y)));
        color.rgb = g.color;
        rough = g.rough;
        metal = g.metal;
        open = g.open;
        // Worn outside, and fresh where it broke.
        g.slope *= is_box ? 0.4 : 1.0;
        // The way up the bumps, from how they rise from one pixel to the next.
        vec3 e1 = share_x.x * world[0] + share_x.y * world[1] + share_x.z * world[2];
        vec3 e2 = share_y.x * world[0] + share_y.y * world[1] + share_y.z * world[2], up = cross(e1, e2);
        vec3 bumped = normal - (cross(e2, up) * dot(uv_x, g.slope) + cross(up, e1) * dot(uv_y, g.slope)) / max(dot(up, up), 1e-20);
        float away = min(dot(bumped, normalize(to_eye)), 0.0);
        normal = normalize(bumped - normalize(to_eye) * away * 1.01);
    }
    rough = clamp(sqrt(rough * rough + min(2.0 * dot(bend, bend), 0.18)), 0.045, 1.0);
    if (m.bumps != 0u && stuff == 0u) {
        // The directions on the surface in which the image goes right and up.
        vec3 e1 = world[1] - world[0], e2 = world[2] - world[0];
        vec2 u1 = v[1].uv - v[0].uv, u2 = v[2].uv - v[0].uv;
        float side = sign(u1.x * u2.y - u2.x * u1.y);
        vec3 right = (e1 * u2.y - e2 * u1.y) * side, up = (e1 * u2.x - e2 * u1.x) * side;
        right -= normal * dot(normal, right);
        up -= normal * dot(normal, up);
        float a = dot(right, right), b = dot(up, up);
        if (a > 0.0 && b > 0.0) {
            uint rel;
            vec2 lean = sample_streamed(f, m.bumps, uv * m.repeat, uv_x * m.repeat, uv_y * m.repeat, rel).rg * 2.0 - 1.0;
            fb_cands[fb_count++] = (m.bumps << 8u) | rel;
            vec3 bumped = right * (lean.x * inversesqrt(a)) + up * (lean.y * inversesqrt(b)) + normal * sqrt(max(1.0 - dot(lean, lean), 0.0));
            // Never away from the eye: such a point would be hidden by the bump itself.
            float away = min(dot(bumped, normalize(to_eye)), 0.0);
            normal = normalize(bumped - normalize(to_eye) * away * 1.01);
        }
    }
    vec3 glow = m.glow * color.rgb + m.shine;
    // What lets light through sends none of it back.
    color.rgb *= 1.0 - m.clear * (1.0 - metal);
    if (m.shine_image != 0u) {
        uint rel;
        glow = m.glow * color.rgb + m.shine * sample_streamed(f, m.shine_image, uv * m.repeat, uv_x * m.repeat, uv_y * m.repeat, rel).rgb;
        fb_cands[fb_count++] = (m.shine_image << 8u) | rel;
    }
    if (!is_ground && fb_count > 0u) {
        fb_entry = fb_cands[f.number % fb_count];
    }
    imageStore(images[push.color], pixel, vec4(sqrt(color.rgb), metal)); // roots: eight bits are few for dark colours
    imageStore(images[push.normal], pixel, vec4(normal, rough));
    imageStore(images[push.motion], pixel, vec4(motion, lift, 0));
    imageStore(images[push.glow], pixel, vec4(glow, open));
    write_feedback(f, pixel, fb_entry);
}
