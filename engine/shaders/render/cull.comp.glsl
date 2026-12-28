#version 460
// Decides which clusters are drawn. First those that weren't hidden in the last frame, then, with their depth,
// the rest. So nothing that can be seen is ever missing, and little that can't is drawn.
#include "render/frame.glsl"
layout(local_size_x = 64) in;

struct Drawn { uint instance; uint cluster; };
layout(buffer_reference, scalar) buffer List {
    uvec3 groups;   // for the indirect mesh draw
    uint count;
    // The same for clusters with holes. They fill the list from its end.
    uvec3 holed_groups;
    uint holed;
    // Indirect vertex draw commands (fallback when mesh shaders are absent).
    uvec4 draw;
    uvec4 holed_draw;
    Drawn at[];
};
layout(buffer_reference, scalar) buffer Later {
    uvec3 groups;   // for the indirect dispatch of the second pass
    uint count;
    Drawn at[];
};
// The parts of large things that are looked at cluster by cluster.
layout(buffer_reference, scalar) buffer Large { uvec3 groups; uint count; uint at[]; };
layout(push_constant, scalar) uniform Push {
    Frame frame;
    List list;
    Later later;
    Large large;
    uint view;
    // 0 looks at each thing: most have one cluster and are done with that, or can't be seen at all. 2 looks at the
    // clusters of the others, and 1 at what these two found hidden behind the last frame.
    uint pass;
} push;

// Whether the depth of an earlier picture covers a sphere completely.
bool hidden(vec3 center, float radius, mat4 matrix) {
    Frame f = push.frame;
    // The box around the sphere, on the screen.
    vec2 least = vec2(1e9), most = vec2(-1e9);
    float nearest = 0.0;
    for (int i = 0; i < 8; i++) {
        vec3 corner = center + radius * vec3((i & 1) != 0 ? 1.0 : -1.0, (i & 2) != 0 ? 1.0 : -1.0, (i & 4) != 0 ? 1.0 : -1.0);
        vec4 c = matrix * vec4(corner, 1);
        if (c.w < f.near) return false;
        vec3 p = c.xyz / c.w;
        least = min(least, p.xy);
        most = max(most, p.xy);
        nearest = max(nearest, p.z);
    }
    if (any(greaterThan(least, vec2(1))) || any(lessThan(most, vec2(-1)))) return false;
    vec2 a = clamp(least * 0.5 + 0.5, 0.0, 1.0), b = clamp(most * 0.5 + 0.5, 0.0, 1.0);
    vec2 size = vec2(textureSize(textures[f.pyramid], 0));
    vec2 pixels = (b - a) * size;
    float level = clamp(ceil(log2(max(max(pixels.x, pixels.y), 1.0))), 0.0, float(f.pyramid_mips - 1));
    ivec2 end = textureSize(textures[f.pyramid], int(level)) - 1;
    ivec2 from = clamp(ivec2(a * vec2(end + 1)), ivec2(0), end), to = clamp(ivec2(b * vec2(end + 1)), ivec2(0), end);
    float farthest = 1.0;
    // At this level the box touches at most three texels each way.
    for (int y = from.y; y <= min(to.y, from.y + 2); y++) {
        for (int x = from.x; x <= min(to.x, from.x + 2); x++) {
            farthest = min(farthest, texelFetch(textures[f.pyramid], ivec2(x, y), int(level)).r);
        }
    }
    return nearest < farthest;
}

// How many mistakes that are just too small to be seen go into one pixel.
const float FINE = 3.0;

// In shadows a mistake may be as large as a texel, since their borders are soft.
float fine() { return push.view == 0u ? FINE : 1.0; }

// Whether a mistake of this many metres, somewhere in the sphere, is too small to be seen.
bool is_fine(View view, Instance instance, vec4 sphere, float error) {
    float pixels = error * view.detail * fine();
    if (view.is_flat != 0) return pixels <= 1.0;
    float near = length(place(instance.rows, sphere.xyz) - view.eye) - sphere.w * instance.size;
    return pixels <= max(near, push.frame.near);
}

void main() {
    Frame f = push.frame;
    uint instance_number, cluster_number;
    if (push.pass == 0) {
        uint number = gl_GlobalInvocationID.x;
        if (number >= f.chunk_count) return;
        Chunk chunk = f.chunks.at[number];
        if (chunk.count == 0u) return;
        instance_number = chunk.instance;
        cluster_number = chunk.first;
        Instance one = f.instances.at[chunk.instance];
        Mesh its = f.meshes.at[one.mesh];
        View view = f.views.at[push.view];
        if (its.whole.w > 0.0) {
            vec3 center = place(one.rows, its.whole.xyz);
            float radius = its.whole.w * one.size * (uint64_t(its.spheres) != 0 ? 1.3 : 1.0) + sway_reach(f, one), far = view.is_flat != 0u ? 1.0 : max(distance(center, view.eye), f.near);
            for (int i = 0; i < 5; i++) {
                if (dot(view.planes[i].xyz, center) + view.planes[i].w < -radius) return;
            }
            // Far less than a pixel only flickers. What bends may reach a little further than its bones say.
            if (radius * view.detail < 0.2 * far) return;
        }
        // Far things are their coarsest cluster, whatever the others are.
        bool is_top = its.top != 0xffffffffu;
        if (is_top && its.top > 0u) {
            Cluster top = its.clusters.at[its.top];
            is_top = is_fine(view, one, uint64_t(its.spheres) != 0 ? its.whole : top.own, top.own_error * one.size * its.unit);
        }
        if (is_top) {
            if (chunk.first != 0u) return;
            cluster_number = its.top;
        } else if (chunk.count > 1u) {
            if (uint64_t(its.blocks) != 0) {
                // Of most, all are finer or coarser than this distance needs.
                Block block = its.blocks.at[chunk.first / 64u];
                bool bends = uint64_t(its.spheres) != 0;
                vec4 wide = bends ? its.whole : block.wide;
                float unit = one.size * its.unit;
                if (is_fine(view, one, wide, block.most_above * unit)) return;
                float away = distance(place(one.rows, wide.xyz), view.eye) + wide.w * one.size;
                if (block.least_own * unit * view.detail * fine() > (view.is_flat != 0u ? 1.0 : max(away, f.near))) return;
                if (!bends) {
                    vec3 center = place(one.rows, block.sphere.xyz);
                    float radius = block.sphere.w * one.size + sway_reach(f, one);
                    for (int i = 0; i < 5; i++) {
                        if (dot(view.planes[i].xyz, center) + view.planes[i].w < -radius) return;
                    }
                }
            }
            uint i = atomicAdd(push.large.count, 1);
            push.large.at[i] = number;
            atomicMax(push.large.groups.x, min(i + 1u, 32768u));
            atomicMax(push.large.groups.y, i / 32768u + 1u);
            return;
        }
    } else if (push.pass == 2) {
        uint i = gl_WorkGroupID.x + gl_WorkGroupID.y * 32768u;
        if (i >= push.large.count) return;
        Chunk chunk = f.chunks.at[push.large.at[i]];
        if (gl_LocalInvocationIndex >= chunk.count) return;
        instance_number = chunk.instance;
        cluster_number = chunk.first + gl_LocalInvocationIndex;
    } else {
        uint i = gl_GlobalInvocationID.x;
        if (i >= min(push.later.count, f.most_clusters)) return;
        instance_number = push.later.at[i].instance;
        cluster_number = push.later.at[i].cluster;
    }
    Instance instance = f.instances.at[instance_number];
    Cluster cluster = f.meshes.at[instance.mesh].clusters.at[cluster_number];
    View view = f.views.at[push.view];
    Mesh mesh = f.meshes.at[instance.mesh];
    bool bends = uint64_t(mesh.spheres) != 0;
    bool is_first = push.pass != 1;
    if (is_first) {
        // Seams stay closed only if neighbours agree. What bends has no fixed places that they could agree on, so all
        // of it takes the same step at once.
        float unit = instance.size * mesh.unit;
        if (!is_fine(view, instance, bends ? mesh.whole : cluster.own, cluster.own_error * unit)) return;
        if (is_fine(view, instance, bends ? mesh.whole : cluster.above, cluster.above_error * unit)) return;
    }
    if (bends) {
        cluster.sphere = mesh.spheres.at[cluster_number];
        cluster.cone.w = 1.0;
    }
    vec3 center = place(instance.rows, cluster.sphere.xyz);
    float radius = cluster.sphere.w * instance.size + sway_reach(f, instance);

    // Shadows smaller than a texel only cost time.
    if (push.view != 0 && radius * view.detail < 0.5) return;
    if (is_first) {
        for (int i = 0; i < 5; i++) {
            if (dot(view.planes[i].xyz, center) + view.planes[i].w < -radius) return;
        }
        if (view.hides != 0 && cluster.cone.w < 1.0) {
            vec3 axis = normalize(turn(instance.rows, cluster.cone.xyz));
            vec3 to = center - view.eye;
            if (dot(to, axis) >= cluster.cone.w * length(to) + radius) return;
        }
    }
    if (view.hides != 0) {
        bool is_hidden = is_first
            ? (f.flags & FIRST_FRAME) == 0 && hidden(place(instance.before, cluster.sphere.xyz), radius, view.before)
            : hidden(center, radius, view.matrix);
        if (is_hidden) {
            if (is_first) {
                uint i = atomicAdd(push.later.count, 1);
                if (i < f.most_clusters) {
                    push.later.at[i].instance = instance_number;
                    push.later.at[i].cluster = cluster_number;
                    atomicMax(push.later.groups.x, i / 64 + 1);
                }
            }
            return;
        }
    }
    Material material = f.materials.at[instance.material];
    if ((material.flags & (HOLES | THIN)) != 0 || is_sieve(f, material)) {
        uint i = atomicAdd(push.list.holed, 1);
        if (i < f.most_clusters) {
            push.list.at[f.most_clusters - 1 - i].instance = instance_number;
            push.list.at[f.most_clusters - 1 - i].cluster = cluster_number;
            atomicMax(push.list.holed_groups.y, i / 256 + 1);
            atomicMax(push.list.holed_draw.y, i + 1);
        }
        return;
    }
    uint i = atomicAdd(push.list.count, 1);
    if (i < f.most_clusters) {
        push.list.at[i].instance = instance_number;
        push.list.at[i].cluster = cluster_number;
        atomicMax(push.list.groups.y, i / 256 + 1);
        atomicMax(push.list.draw.y, i + 1);
    }
}
