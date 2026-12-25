#version 460
// Works out the surface of each pixel from the triangle that owns it: colour, normal, roughness and movement.
#include "render/frame.glsl"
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
    vec3 world[3];
    vec4 clip[3];
    for (int i = 0; i < 3; i++) {
        v[i] = mesh.vertices.at[mesh.corners.at[cluster.first_vertex + ((three >> (8 * i)) & 255u)]];
        world[i] = place(instance.rows, v[i].position);
        clip[i] = f.matrix * vec4(world[i], 1);
    }
    // How much each corner counts here, with perspective, and how that changes to the next pixel.
    vec3 w = 1.0 / vec3(clip[0].w, clip[1].w, clip[2].w);
    vec2 a = clip[0].xy * w.x, b = clip[1].xy * w.y, c = clip[2].xy * w.z;
    float area = 1.0 / determinant(mat2(c - b, a - b));
    vec3 dx = vec3(b.y - c.y, c.y - a.y, a.y - b.y) * area * w;
    vec3 dy = vec3(c.x - b.x, a.x - c.x, b.x - a.x) * area * w;
    float sum_x = dx.x + dx.y + dx.z, sum_y = dy.x + dy.y + dy.z;
    vec2 from = ndc - a;
    float over = w.x + from.x * sum_x + from.y * sum_y;
    vec3 part = vec3(w.x, 0, 0) + from.x * dx + from.y * dy;
    vec3 share = part / over;
    dx *= 2.0 / f.size.x;
    dy *= 2.0 / f.size.y;
    sum_x *= 2.0 / f.size.x;
    sum_y *= 2.0 / f.size.y;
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
    vec4 color = m.color;
    if (m.image != 0u) {
        color *= textureGrad(sampler2D(textures[nonuniformEXT(m.image)], samplers[SMOOTH_REPEAT]), uv * m.repeat, uv_x * m.repeat, uv_y * m.repeat);
    }
    if (m.kind == 1u) {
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
    vec3 before = share.x * place(instance.before, v[0].position) + share.y * place(instance.before, v[1].position)
        + share.z * place(instance.before, v[2].position);
    vec4 now_clip = f.steady * vec4(position, 1), before_clip = f.steady_before * vec4(before, 1);
    vec2 motion = (now_clip.xy / now_clip.w - before_clip.xy / before_clip.w) * 0.5;

    // Rough enough that the change of the normal within a pixel doesn't sparkle.
    vec3 bend = share_x.x * unfold(v[0].normal) + share_x.y * unfold(v[1].normal) + share_x.z * unfold(v[2].normal);
    float rough = clamp(sqrt(m.roughness * m.roughness + min(2.0 * dot(bend, bend), 0.18)), 0.045, 1.0);
    imageStore(images[push.color], pixel, vec4(color.rgb, m.metal));
    imageStore(images[push.normal], pixel, vec4(normal, rough));
    imageStore(images[push.motion], pixel, vec4(motion, 0, 0));
    imageStore(images[push.glow], pixel, vec4(m.glow * color.rgb, float(m.clear)));
}
