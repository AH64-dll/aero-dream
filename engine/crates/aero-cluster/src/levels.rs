//! Parallel deterministic cluster-group simplification producing watertight LOD hierarchies.
use crate::cut::{cut_group_triangles, ChunkOut};
use crate::foliage::simplify_foliage_group;
use crate::simplify::simplify_group;
use crate::loose::snap_group;
use crate::simplify_math::{GroupAttrs, GroupNewVerts, Past, Pasts, SimplifyOut};
use crate::types::Cut;
use aero_jobs::Pool;
use aero_math::{Aabb, Vec2, Vec3, Vec4};

const GROUP_SIZE: usize = 8;
const MAX_VALENCE_PAIR: usize = 32;

pub(crate) struct WorkMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub colors: Vec<Vec4>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<Vec4>,
    pub places: Vec<u32>,
    pub is_seam: Vec<bool>,
    pub is_foliage: bool,
    pub cone_works: bool,
}

impl WorkMesh {
    /// Marks position places where distinct vertex indices exist (UV/normal/material seams).
    pub fn mark_seams(&mut self) {
        let n = self.places.len();
        let mut count = vec![0u16; n];
        for &p in &self.places {
            let slot = &mut count[p as usize];
            *slot = slot.saturating_add(1);
        }
        self.is_seam = count.into_iter().map(|c| c > 1).collect();
    }
}

struct GroupResult {
    kept: bool,
    group_clusters: Vec<usize>,
    around: Vec4,
    error: f32,
    new_verts: GroupNewVerts,
    chunk: ChunkOut,
    own_tris: Vec<Vec<[u32; 3]>>,
    pasts: Vec<(u32, Past)>,
    later: Option<Later>,
}

/// What is known of a group that waits, for when it may get more wrong.
struct Later {
    snapped: SimplifyOut,
    /// Whether the careful way has nothing more to offer.
    is_stuck: bool,
    is_enough: bool,
}

/// Builds coarser cluster levels until groups stop shrinking; returns total level count.
pub(crate) fn add_levels(work: &mut WorkMesh, cut: &mut Cut, pool: &Pool) -> u32 {
    let mut own: Vec<Vec<[u32; 3]>> = Vec::with_capacity(cut.clusters.len());
    for c in &cut.clusters {
        let mut tris = Vec::with_capacity(c.triangles as usize);
        for t in 0..c.triangles {
            tris.push(cut.triangle_vertices(c, t));
        }
        own.push(tris);
    }

    let mut active: Vec<usize> = (0..own.len()).collect();
    let mut levels = 1u32;
    let mut pasts = Pasts::default();
    let mut user: Vec<u32> = Vec::new();
    let mut stays: Vec<bool> = Vec::new();

    // How wrong a group may get, in lengths of its new edges. Where nearly everything is a border, a few corners would
    // have to go far, and all that is coarser would inherit that. Such groups wait for other neighbours instead.
    let mut patience = 0.5f32;

    let mut groups = Vec::new();
    // Of each group, where nothing merged and the groups are the same again.
    let mut known: Vec<Option<Later>> = Vec::new();
    while active.len() > 1 {
        if known.is_empty() {
            groups = build_groups(&active, &own, &work.places, &cut.cluster_materials);
        }
        let n_places = work.positions.len();
        user.clear();
        user.resize(n_places, u32::MAX);
        stays.clear();
        stays.resize(n_places, false);

        // Lock any vertex place shared by more than one group or more than one material.
        let mut mat_user = vec![u32::MAX; n_places];
        for (gi, grp) in groups.iter().enumerate() {
            let g_id = gi as u32;
            for &ci in grp {
                let mat = cut.cluster_materials[ci];
                for t in &own[ci] {
                    for &v in t {
                        let p = work.places[v as usize] as usize;
                        if user[p] != u32::MAX && user[p] != g_id {
                            stays[p] = true;
                        }
                        user[p] = g_id;
                        if mat_user[p] != u32::MAX && mat_user[p] != mat {
                            stays[p] = true;
                        }
                        mat_user[p] = mat;
                    }
                }
            }
        }

        let groups_ref = &groups;
        let own_ref = &own;
        let clusters_ref = &cut.clusters;
        let mats_ref = &cut.cluster_materials;
        let stays_ref = &stays;
        let work_ref = &*work;
        let pasts_ref = &pasts;
        let known_ref = &known;

        // Reserve deterministic placeholder base offsets inside each group using a high bit marker.
        const NEW_BASE: u32 = 0x8000_0000;

        let mut results: Vec<GroupResult> = (0..groups.len())
            .map(|_| GroupResult {
                kept: false,
                group_clusters: Vec::new(),
                around: Vec4::ZERO,
                error: 0.0,
                new_verts: GroupNewVerts::default(),
                chunk: ChunkOut {
                    clusters: Vec::new(),
                    corners: Vec::new(),
                    triangles: Vec::new(),
                    materials: Vec::new(),
                },
                own_tris: Vec::new(),
                pasts: Vec::new(),
                later: None,
            })
            .collect();

        pool.slices(&mut results, 1, |start, out_slice| {
            let gi = start;
            let grp = &groups_ref[gi];
            let res = &mut out_slice[0];
            res.group_clusters.clone_from(grp);
            let mat = mats_ref[grp[0]];
            let mut tris: Vec<[u32; 3]> = Vec::new();
            for &ci in grp {
                tris.extend_from_slice(&own_ref[ci]);
            }
            if tris.is_empty() {
                res.kept = true;
                return;
            }
            let attrs = GroupAttrs {
                positions: &work_ref.positions,
                normals: &work_ref.normals,
                uvs: &work_ref.uvs,
                colors: &work_ref.colors,
                joints: &work_ref.joints,
                weights: &work_ref.weights,
                is_seam: &work_ref.is_seam,
                places: &work_ref.places,
                pasts: pasts_ref,
            };
            let is_enough = |s: &SimplifyOut| s.triangles.len() * 10 <= tris.len() * 9;
            let half = tris.len() / 2;
            let at = |v: u32| work_ref.positions[v as usize];
            let area: f32 = tris.iter().map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).length() * 0.5).sum();
            let limit = patience * (area / half.max(1) as f32).sqrt();
            let old = known_ref.get(gi).and_then(|k| k.as_ref());
            let mut is_stuck = old.is_some_and(|k| k.is_stuck);
            let mut simp = match old {
                Some(k) if k.is_stuck => k.snapped.clone(),
                _ if work_ref.is_foliage => simplify_foliage_group(&tris, &attrs, NEW_BASE),
                _ => simplify_group(&tris, half, &attrs, stays_ref, NEW_BASE, limit),
            };
            if !is_stuck && !is_enough(&simp) {
                is_stuck = simp.is_stuck;
                if !work_ref.is_foliage {
                    simp = old.map_or_else(|| snap_group(&tris, half, &attrs, stays_ref), |k| k.snapped.clone());
                }
            }
            if !is_enough(&simp) || (!work_ref.is_foliage && simp.error > limit) {
                res.kept = true;
                res.later = Some(Later { is_enough: is_enough(&simp), snapped: simp, is_stuck });
                return;
            }
            let mut spheres: Vec<Vec4> = Vec::with_capacity(grp.len());
            let mut err = simp.error;
            for &ci in grp {
                let c = clusters_ref[ci];
                spheres.push(c.own);
                err = err.max(c.own_error);
            }
            let around = join_spheres(&spheres);
            let pos_slice: &[Vec3] = &simp.new_verts.positions;
            let mut local_tris = simp.triangles;
            if simp.new_verts.positions.is_empty() {
                cut_group_triangles(
                    &work_ref.positions,
                    &local_tris,
                    mat,
                    work_ref.cone_works,
                    around,
                    err,
                    &mut res.chunk,
                );
            } else {
                // Temporarily remap NEW_BASE+k to `work_len + k` only during group cut by
                // building a compact group-local vertex table.
                let mut used_v: Vec<u32> = Vec::with_capacity(local_tris.len() * 3);
                for t in &local_tris {
                    used_v.extend_from_slice(t);
                }
                used_v.sort_unstable();
                used_v.dedup();
                let mut local_pos = Vec::with_capacity(used_v.len());
                for &v in &used_v {
                    if v >= NEW_BASE {
                        local_pos.push(pos_slice[(v - NEW_BASE) as usize]);
                    } else {
                        local_pos.push(work_ref.positions[v as usize]);
                    }
                }
                for t in &mut local_tris {
                    for v in t.iter_mut() {
                        *v = used_v.binary_search(v).unwrap_or(0) as u32;
                    }
                }
                cut_group_triangles(
                    &local_pos,
                    &local_tris,
                    mat,
                    work_ref.cone_works,
                    around,
                    err,
                    &mut res.chunk,
                );
                // Restore original/NEW_BASE ids into `chunk.corners`.
                for v in &mut res.chunk.corners {
                    *v = used_v[*v as usize];
                }
            }
            for c in &res.chunk.clusters {
                let mut ct = Vec::with_capacity(c.triangles as usize);
                let base = c.first_vertex as usize;
                for t in 0..c.triangles {
                    let pk = res.chunk.triangles[(c.first_triangle + t) as usize];
                    ct.push([
                        res.chunk.corners[base + (pk & 255) as usize],
                        res.chunk.corners[base + ((pk >> 8) & 255) as usize],
                        res.chunk.corners[base + ((pk >> 16) & 255) as usize],
                    ]);
                }
                res.own_tris.push(ct);
            }
            res.around = around;
            res.error = err;
            res.new_verts = simp.new_verts;
            res.pasts = simp.pasts;
        });

        // Merge group results deterministically in index order.
        known.clear();
        active.clear();
        let any_merged = results.iter().any(|r| !r.kept);
        for res in results {
            if res.kept {
                if !any_merged {
                    known.push(res.later);
                }
                active.extend_from_slice(&res.group_clusters);
                continue;
            }
            for &ci in &res.group_clusters {
                cut.clusters[ci].above = res.around;
                cut.clusters[ci].above_error = res.error;
            }
            let v_base = cut.vertices.len() as u32;
            let has_new = !res.new_verts.vertices.is_empty();
            if has_new {
                cut.vertices.extend_from_slice(&res.new_verts.vertices);
                work.positions.extend_from_slice(&res.new_verts.positions);
                work.normals.extend_from_slice(&res.new_verts.normals);
                work.uvs.extend_from_slice(&res.new_verts.uvs);
                for &p in &res.new_verts.places {
                    work.places.push(if p >= NEW_BASE { v_base + (p - NEW_BASE) } else { p });
                }
                work.is_seam.extend_from_slice(&res.new_verts.is_seam);
                if !work.colors.is_empty() {
                    cut.colors.extend_from_slice(&res.new_verts.colors);
                    work.colors.extend_from_slice(&res.new_verts.colors);
                }
                if !work.joints.is_empty() {
                    cut.joints.extend_from_slice(&res.new_verts.joints);
                    cut.weights.extend_from_slice(&res.new_verts.weights);
                    work.joints.extend_from_slice(&res.new_verts.joints);
                    work.weights.extend_from_slice(&res.new_verts.weights);
                }
            }
            for (place, past) in &res.pasts {
                let place = if *place >= NEW_BASE { v_base + (*place - NEW_BASE) } else { *place };
                pasts.add(place, work.positions[place as usize], past);
            }
            let c_base = cut.corners.len() as u32;
            let t_base = cut.triangles.len() as u32;
            let cl_base = cut.clusters.len();
            for mut c in res.chunk.clusters {
                c.first_vertex += c_base;
                c.first_triangle += t_base;
                cut.clusters.push(c);
            }
            for v in res.chunk.corners {
                cut.corners.push(if v >= NEW_BASE { v_base + (v - NEW_BASE) } else { v });
            }
            cut.triangles.extend_from_slice(&res.chunk.triangles);
            cut.cluster_materials.extend_from_slice(&res.chunk.materials);
            for mut ct in res.own_tris {
                if has_new {
                    for t in &mut ct {
                        for v in t.iter_mut() {
                            if *v >= NEW_BASE {
                                *v = v_base + (*v - NEW_BASE);
                            }
                        }
                    }
                }
                own.push(ct);
            }
            for i in cl_base..cut.clusters.len() {
                active.push(i);
            }
        }
        if any_merged {
            levels += 1;
        }
        // Whatever merged has a tenth fewer triangles, so this ends even if the number of clusters stays for a while.
        if !any_merged {
            if patience > 1e6 || known.iter().flatten().all(|k| k.is_stuck && !k.is_enough) {
                break;
            }
            patience *= 4.0;
        }
    }
    levels
}

/// Groups touching clusters with the same material id using flat CSR lists (no BTreeMap).
fn build_groups(
    active: &[usize],
    own: &[Vec<[u32; 3]>],
    places: &[u32],
    cluster_mats: &[u32],
) -> Vec<Vec<usize>> {
    // Partition active cluster indices by material id deterministically.
    let mut by_mat: Vec<(u32, usize)> = active.iter().map(|&ci| (cluster_mats[ci], ci)).collect();
    by_mat.sort_unstable();
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < by_mat.len() {
        let mat = by_mat[start].0;
        let mut end = start + 1;
        while end < by_mat.len() && by_mat[end].0 == mat {
            end += 1;
        }
        let sub: Vec<usize> = by_mat[start..end].iter().map(|&(_, ci)| ci).collect();
        group_same_material(&sub, own, places, &mut out);
        start = end;
    }
    out
}

fn group_same_material(
    active: &[usize],
    own: &[Vec<[u32; 3]>],
    places: &[u32],
    out: &mut Vec<Vec<usize>>,
) {
    let m = active.len();
    if m == 0 {
        return;
    }
    if m <= GROUP_SIZE {
        out.push(active.to_vec());
        return;
    }
    // Build `(place, local_cluster)` pairs and sort to discover adjacency.
    let mut users: Vec<(u32, u32)> = Vec::with_capacity(m * 32);
    for (li, &ci) in active.iter().enumerate() {
        let lu = li as u32;
        for t in &own[ci] {
            users.push((places[t[0] as usize], lu));
            users.push((places[t[1] as usize], lu));
            users.push((places[t[2] as usize], lu));
        }
    }
    users.sort_unstable();
    users.dedup();

    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let mut i = 0usize;
    while i < users.len() {
        let p = users[i].0;
        let mut j = i + 1;
        while j < users.len() && users[j].0 == p {
            j += 1;
        }
        let span = j - i;
        if span > 1 && span <= MAX_VALENCE_PAIR {
            for a in i..j {
                for b in i..j {
                    if a != b {
                        pairs.push((users[a].1, users[b].1));
                    }
                }
            }
        }
        i = j;
    }
    pairs.sort_unstable();
    // Compress pairs into flat CSR adjacency `(other, weight)`.
    let mut head = vec![0usize; m + 1];
    let mut adj: Vec<(u32, u32)> = Vec::with_capacity(pairs.len());
    let mut k = 0usize;
    while k < pairs.len() {
        let (u, v) = pairs[k];
        let mut e = k + 1;
        while e < pairs.len() && pairs[e].0 == u && pairs[e].1 == v {
            e += 1;
        }
        adj.push((v, (e - k) as u32));
        head[u as usize + 1] += 1;
        k = e;
    }
    for r in 0..m {
        head[r + 1] += head[r];
    }

    let mut is_free = vec![true; m];
    let mut touch_score = vec![0u32; m];
    let mut touch_stamp = vec![0u32; m];
    let mut touched: Vec<u32> = Vec::with_capacity(64);
    let mut gen = 1u32;

    for seed in 0..m {
        if !is_free[seed] {
            continue;
        }
        let mut group = Vec::with_capacity(GROUP_SIZE);
        group.push(seed as u32);
        is_free[seed] = false;
        gen = gen.wrapping_add(1);
        if gen == 0 {
            touch_stamp.fill(0);
            gen = 1;
        }
        touched.clear();
        while group.len() < GROUP_SIZE {
            let last = *group.last().unwrap() as usize;
            for &(other, w) in &adj[head[last]..head[last + 1]] {
                if !is_free[other as usize] {
                    continue;
                }
                if touch_stamp[other as usize] != gen {
                    touch_stamp[other as usize] = gen;
                    touch_score[other as usize] = w;
                    touched.push(other);
                } else {
                    touch_score[other as usize] += w;
                }
            }
            let mut best: Option<(u32, u32)> = None;
            for &cand in &touched {
                if !is_free[cand as usize] {
                    continue;
                }
                let sc = touch_score[cand as usize];
                let better = match best {
                    None => true,
                    Some((bsc, bc)) => sc > bsc || (sc == bsc && cand < bc),
                };
                if better {
                    best = Some((sc, cand));
                }
            }
            let next = match best {
                Some((_, c)) => c,
                None => match (seed..m).find(|&idx| is_free[idx]) {
                    Some(idx) => idx as u32,
                    None => break,
                },
            };
            is_free[next as usize] = false;
            group.push(next);
        }
        out.push(group.into_iter().map(|li| active[li as usize]).collect());
    }
}

fn join_spheres(all: &[Vec4]) -> Vec4 {
    let mut bb = Aabb::EMPTY;
    for s in all {
        let p = s.xyz();
        bb.min = bb.min.min(p);
        bb.max = bb.max.max(p);
    }
    let center = bb.center();
    let mut radius = 0.0f32;
    for s in all {
        radius = radius.max(s.xyz().distance(center) + s.w);
    }
    center.extend(radius * 1.00001)
}
