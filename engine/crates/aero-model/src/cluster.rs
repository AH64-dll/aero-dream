//! Meshlet clustering (<= 64 verts, <= 124 tris) and Nanite-style crack-free DAG hierarchy.
use crate::simplify::simplify_mesh;
use crate::types::MeshData;
use aero_math::{Aabb, Sphere, Vec3};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_CLUSTER_VERTS: usize = 64;
pub const MAX_CLUSTER_TRIS: usize = 124;

/// A bounded triangle cluster with sphere, AABB, normal cone, and hierarchy error bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct Cluster {
    pub vertices: Vec<u32>,
    pub local_indices: Vec<u8>,
    pub sphere: Sphere,
    pub aabb: Aabb,
    pub cone_axis: Vec3,
    pub cone_cutoff: f32,
    pub lod_level: u32,
    pub group_id: u32,
    pub error: f32,
    pub parent_error: f32,
}

/// Complete multi-LOD cluster hierarchy with shared vertex storage.
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterHierarchy {
    pub mesh: MeshData,
    pub clusters: Vec<Cluster>,
    pub levels: u32,
}

impl ClusterHierarchy {
    /// Selects the crack-free cluster cut for `error_threshold` (render iff `error <= t < parent_error`).
    pub fn select_cut(&self, error_threshold: f32) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, c) in self.clusters.iter().enumerate() {
            if c.error <= error_threshold && error_threshold < c.parent_error {
                out.push(i);
            }
        }
        out
    }

    /// Counts non-boundary open edges in the selected cut (0 means watertight with no cracks).
    pub fn count_open_edges(&self, cut: &[usize]) -> usize {
        let fkey = |p: Vec3| -> [u32; 3] {
            [
                if p.x == 0.0 { 0 } else { p.x.to_bits() },
                if p.y == 0.0 { 0 } else { p.y.to_bits() },
                if p.z == 0.0 { 0 } else { p.z.to_bits() },
            ]
        };
        let mut edges: BTreeMap<([u32; 3], [u32; 3]), u32> = BTreeMap::new();
        for &ci in cut {
            let c = &self.clusters[ci];
            for tri in c.local_indices.chunks_exact(3) {
                let pa = fkey(self.mesh.positions[c.vertices[tri[0] as usize] as usize]);
                let pb = fkey(self.mesh.positions[c.vertices[tri[1] as usize] as usize]);
                let pc = fkey(self.mesh.positions[c.vertices[tri[2] as usize] as usize]);
                for &(x, y) in &[(pa, pb), (pb, pc), (pc, pa)] {
                    let e = if x < y { (x, y) } else { (y, x) };
                    *edges.entry(e).or_insert(0) += 1;
                }
            }
        }
        edges.values().filter(|&&cnt| cnt != 2).count()
    }
}

/// Splits `mesh` into compact spatial clusters of at most 64 vertices and 124 triangles.
pub fn build_clusters(mesh: &MeshData) -> Vec<Cluster> {
    let tcount = mesh.indices.len() / 3;
    if tcount == 0 {
        return Vec::new();
    }
    let mut centroids = Vec::with_capacity(tcount);
    for t in 0..tcount {
        let pa = mesh.positions[mesh.indices[t * 3] as usize];
        let pb = mesh.positions[mesh.indices[t * 3 + 1] as usize];
        let pc = mesh.positions[mesh.indices[t * 3 + 2] as usize];
        centroids.push((pa + pb + pc) * (1.0 / 3.0));
    }
    // Sort triangles along Z-order-like quantized grid axis for deterministic spatial locality.
    let bounds = Aabb::of(&mesh.positions);
    let extent = (bounds.max - bounds.min).max(Vec3::splat(1e-6));
    let mut order: Vec<usize> = (0..tcount).collect();
    order.sort_by_key(|&t| {
        let d = centroids[t] - bounds.min;
        morton_3d(Vec3::new(d.x / extent.x, d.y / extent.y, d.z / extent.z))
    });

    let mut used = vec![false; tcount];
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); mesh.positions.len()];
    for t in 0..tcount {
        for k in 0..3 {
            v_tris[mesh.indices[t * 3 + k] as usize].push(t);
        }
    }

    let mut clusters = Vec::new();
    for &seed in &order {
        if used[seed] {
            continue;
        }
        let mut verts: Vec<u32> = Vec::with_capacity(MAX_CLUSTER_VERTS);
        let mut vmap: BTreeMap<u32, u8> = BTreeMap::new();
        let mut local_idx: Vec<u8> = Vec::with_capacity(MAX_CLUSTER_TRIS * 3);
        let mut frontier: Vec<usize> = vec![seed];
        let mut center = centroids[seed];
        let mut tri_in_cluster = 0usize;

        while tri_in_cluster < MAX_CLUSTER_TRIS {
            // Pick closest frontier triangle that fits the vertex budget.
            let mut best_pos = None;
            let mut best_d = f32::MAX;
            for (fi, &ti) in frontier.iter().enumerate() {
                if used[ti] {
                    continue;
                }
                let tri = [mesh.indices[ti * 3], mesh.indices[ti * 3 + 1], mesh.indices[ti * 3 + 2]];
                let mut extra = 0usize;
                for &v in &tri {
                    if !vmap.contains_key(&v) {
                        extra += 1;
                    }
                }
                if verts.len() + extra > MAX_CLUSTER_VERTS {
                    continue;
                }
                let d = centroids[ti].distance(center);
                if d < best_d {
                    best_d = d;
                    best_pos = Some(fi);
                }
            }
            let Some(fi) = best_pos else { break };
            let ti = frontier.swap_remove(fi);
            used[ti] = true;
            let tri = [mesh.indices[ti * 3], mesh.indices[ti * 3 + 1], mesh.indices[ti * 3 + 2]];
            for &v in &tri {
                let li = if let Some(&e) = vmap.get(&v) {
                    e
                } else {
                    let e = verts.len() as u8;
                    verts.push(v);
                    vmap.insert(v, e);
                    e
                };
                local_idx.push(li);
                for &nb in &v_tris[v as usize] {
                    if !used[nb] && !frontier.contains(&nb) && frontier.len() < 256 {
                        frontier.push(nb);
                    }
                }
            }
            tri_in_cluster += 1;
            center = center.lerp(centroids[ti], 1.0 / tri_in_cluster as f32);
        }
        clusters.push(make_cluster(&mesh.positions, verts, local_idx, 0, clusters.len() as u32, 0.0));
    }
    clusters
}

/// Builds a Nanite-style hierarchy of cluster groups with monotonically increasing error.
///
/// Every level locks exact group boundary positions before simplifying, guaranteeing crack-free cuts.
pub fn build_cluster_hierarchy(source: &MeshData) -> ClusterHierarchy {
    let mut all_mesh = source.clone();
    let mut clusters = build_clusters(&all_mesh);
    if clusters.is_empty() {
        return ClusterHierarchy { mesh: all_mesh, clusters, levels: 0 };
    }
    let mut active: Vec<usize> = (0..clusters.len()).collect();
    let mut level = 0u32;
    let mut next_group_id = 0u32;

    let fkey = |p: Vec3| -> [u32; 3] {
        [
            if p.x == 0.0 { 0 } else { p.x.to_bits() },
            if p.y == 0.0 { 0 } else { p.y.to_bits() },
            if p.z == 0.0 { 0 } else { p.z.to_bits() },
        ]
    };

    while active.len() > 1 && level < 16 {
        // Group adjacent active clusters (up to 4 per group).
        let groups = group_clusters(&active, &clusters, &all_mesh.positions, &fkey);
        let mut next_active = Vec::new();
        let mut any_reduced = false;

        // Precompute position -> set of active cluster ids sharing that exact position.
        let mut pos_clusters: BTreeMap<[u32; 3], BTreeSet<usize>> = BTreeMap::new();
        for &ci in &active {
            for &vi in &clusters[ci].vertices {
                pos_clusters.entry(fkey(all_mesh.positions[vi as usize])).or_default().insert(ci);
            }
        }

        for grp in groups {
            let gid = next_group_id;
            next_group_id += 1;
            let grp_set: BTreeSet<usize> = grp.iter().copied().collect();
            let prev_err = grp.iter().map(|&ci| clusters[ci].error).fold(0.0f32, f32::max);

            // Build combined local mesh for this group, welding coincident vertex positions so
            // seams between grouped clusters cannot tear apart during simplification.
            let mut sub = MeshData::default();
            let mut pos_to_sub: BTreeMap<[u32; 3], u32> = BTreeMap::new();
            let mut locked: Vec<bool> = Vec::new();
            let mut grp_tris = 0usize;

            for &ci in &grp {
                let c = &clusters[ci];
                grp_tris += c.local_indices.len() / 3;
                for &lv in &c.local_indices {
                    let gv = c.vertices[lv as usize];
                    let p = all_mesh.positions[gv as usize];
                    let pk = fkey(p);
                    let sv = if let Some(&e) = pos_to_sub.get(&pk) {
                        e
                    } else {
                        let e = sub.positions.len() as u32;
                        sub.positions.push(p);
                        if all_mesh.normals.len() == all_mesh.positions.len() {
                            sub.normals.push(all_mesh.normals[gv as usize]);
                        }
                        if all_mesh.uv0.len() == all_mesh.positions.len() {
                            sub.uv0.push(all_mesh.uv0[gv as usize]);
                        }
                        let is_border = pos_clusters
                            .get(&pk)
                            .is_some_and(|owners| owners.iter().any(|o| !grp_set.contains(o)));
                        locked.push(is_border);
                        pos_to_sub.insert(pk, e);
                        e
                    };
                    sub.indices.push(sv);
                }
            }

            let target = (grp_tris / 2).max(1);
            let simp = simplify_mesh(&sub, target, Some(&locked), false);
            let simp_tris = simp.mesh.indices.len() / 3;
            if grp.len() == 1 && simp_tris >= grp_tris {
                next_active.push(grp[0]);
                continue;
            }
            if simp_tris < grp_tris {
                any_reduced = true;
            }
            // Guarantee strictly increasing parent error so cuts partition cleanly.
            let grp_err = (prev_err + 1e-6).max(prev_err.max(simp.max_error));
            for &ci in &grp {
                clusters[ci].parent_error = grp_err;
                clusters[ci].group_id = gid;
            }

            // Append simplified vertices into shared mesh buffer and split into parent clusters.
            let vbase = all_mesh.positions.len() as u32;
            let orig_len = all_mesh.positions.len();
            all_mesh.positions.extend_from_slice(&simp.mesh.positions);
            if all_mesh.normals.len() == orig_len && simp.mesh.normals.len() == simp.mesh.positions.len() {
                all_mesh.normals.extend_from_slice(&simp.mesh.normals);
            } else if all_mesh.normals.len() == orig_len {
                all_mesh.normals.resize(all_mesh.positions.len(), Vec3::Y);
            }
            if all_mesh.uv0.len() == orig_len && simp.mesh.uv0.len() == simp.mesh.positions.len() {
                all_mesh.uv0.extend_from_slice(&simp.mesh.uv0);
            } else if all_mesh.uv0.len() == orig_len {
                all_mesh.uv0.resize(all_mesh.positions.len(), aero_math::Vec2::ZERO);
            }
            if all_mesh.tangents.len() == orig_len {
                all_mesh.tangents.resize(all_mesh.positions.len(), aero_math::Vec4::new(1.0, 0.0, 0.0, 1.0));
            }
            if all_mesh.uv1.len() == orig_len {
                all_mesh.uv1.resize(all_mesh.positions.len(), aero_math::Vec2::ZERO);
            }
            if all_mesh.colors.len() == orig_len {
                all_mesh.colors.resize(all_mesh.positions.len(), aero_math::Vec4::ONE);
            }
            if all_mesh.joints.len() == orig_len {
                all_mesh.joints.resize(all_mesh.positions.len(), [0; 4]);
            }
            if all_mesh.weights.len() == orig_len {
                all_mesh.weights.resize(all_mesh.positions.len(), aero_math::Vec4::ZERO);
            }

            let mut shifted = simp.mesh.clone();
            shifted.positions = all_mesh.positions.clone();
            for idx in &mut shifted.indices {
                *idx += vbase;
            }
            let parents = build_clusters(&shifted);
            for mut p in parents {
                p.lod_level = level + 1;
                p.error = grp_err;
                p.parent_error = f32::INFINITY;
                p.group_id = gid;
                next_active.push(clusters.len());
                clusters.push(p);
            }
        }
        level += 1;
        active = next_active;
        if !any_reduced {
            break;
        }
    }
    ClusterHierarchy { mesh: all_mesh, clusters, levels: level + 1 }
}

fn group_clusters(
    active: &[usize],
    clusters: &[Cluster],
    positions: &[Vec3],
    fkey: &dyn Fn(Vec3) -> [u32; 3],
) -> Vec<Vec<usize>> {
    let mut pos_to_c: BTreeMap<[u32; 3], Vec<usize>> = BTreeMap::new();
    for (ai, &ci) in active.iter().enumerate() {
        for &vi in &clusters[ci].vertices {
            pos_to_c.entry(fkey(positions[vi as usize])).or_default().push(ai);
        }
    }
    let mut assigned = vec![false; active.len()];
    let mut groups = Vec::new();
    for seed in 0..active.len() {
        if assigned[seed] {
            continue;
        }
        assigned[seed] = true;
        let mut grp = vec![active[seed]];
        while grp.len() < 4 {
            let mut scores: BTreeMap<usize, usize> = BTreeMap::new();
            for &ci in &grp {
                for &vi in &clusters[ci].vertices {
                    if let Some(owners) = pos_to_c.get(&fkey(positions[vi as usize])) {
                        for &oa in owners {
                            if !assigned[oa] {
                                *scores.entry(oa).or_insert(0) += 1;
                            }
                        }
                    }
                }
            }
            if let Some((&best, _)) = scores.iter().max_by_key(|&(&k, &v)| (v, std::cmp::Reverse(k))) {
                assigned[best] = true;
                grp.push(active[best]);
            } else {
                break;
            }
        }
        groups.push(grp);
    }
    groups
}

fn make_cluster(
    positions: &[Vec3],
    vertices: Vec<u32>,
    local_indices: Vec<u8>,
    lod_level: u32,
    group_id: u32,
    error: f32,
) -> Cluster {
    let pts: Vec<Vec3> = vertices.iter().map(|&v| positions[v as usize]).collect();
    let aabb = Aabb::of(&pts);
    let center = aabb.center();
    let radius = pts.iter().map(|&p| p.distance(center)).fold(0.0f32, f32::max);
    let mut normals = Vec::with_capacity(local_indices.len() / 3);
    let mut avg_n = Vec3::ZERO;
    for tri in local_indices.chunks_exact(3) {
        let pa = positions[vertices[tri[0] as usize] as usize];
        let pb = positions[vertices[tri[1] as usize] as usize];
        let pc = positions[vertices[tri[2] as usize] as usize];
        let n = (pb - pa).cross(pc - pa).normalize_or(Vec3::Y);
        normals.push(n);
        avg_n += n;
    }
    let cone_axis = avg_n.normalize_or(Vec3::Y);
    let mut min_dot = 1.0f32;
    for &n in &normals {
        min_dot = min_dot.min(n.dot(cone_axis));
    }
    // Cone cutoff stores sin(theta) so backface cull rejects when dot(dir, axis) >= cutoff.
    let cone_cutoff = if min_dot <= 0.0 {
        1.0
    } else {
        (1.0 - min_dot * min_dot).max(0.0).sqrt()
    };
    Cluster {
        vertices, local_indices, sphere: Sphere { center, radius }, aabb,
        cone_axis, cone_cutoff, lod_level, group_id, error, parent_error: f32::INFINITY,
    }
}

fn morton_3d(p: Vec3) -> u32 {
    let x = (p.x.clamp(0.0, 1.0) * 1023.0) as u32;
    let y = (p.y.clamp(0.0, 1.0) * 1023.0) as u32;
    let z = (p.z.clamp(0.0, 1.0) * 1023.0) as u32;
    (split_bits(x) << 2) | (split_bits(y) << 1) | split_bits(z)
}

fn split_bits(mut v: u32) -> u32 {
    v &= 0x3FF;
    v = (v | (v << 16)) & 0x0300_00FF;
    v = (v | (v << 8)) & 0x0300_F00F;
    v = (v | (v << 4)) & 0x030C_30C3;
    v = (v | (v << 2)) & 0x0924_9249;
    v
}
