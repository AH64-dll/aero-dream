//! Garland-Heckbert quadric error metric edge-collapse simplifier.
//!
//! Preserves boundary edges, UV seams, and explicit locked vertices (for crack-free cluster groups),
//! rejects normal flips, and blends/renormalizes skin weights sensibly.
use crate::types::MeshData;
use aero_math::{Vec2, Vec3, Vec4};
use std::collections::{BTreeMap, BinaryHeap};
use std::cmp::Ordering;

/// Symmetric 4x4 quadric stored as 10 f64s: a00 a01 a02 a03 a11 a12 a13 a22 a23 a33.
#[derive(Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn from_plane(nx: f64, ny: f64, nz: f64, d: f64, w: f64) -> Self {
        Self([
            nx * nx * w, nx * ny * w, nx * nz * w, nx * d * w,
            ny * ny * w, ny * nz * w, ny * d * w,
            nz * nz * w, nz * d * w, d * d * w,
        ])
    }
    fn add(self, o: Self) -> Self {
        let mut r = [0.0; 10];
        for i in 0..10 {
            r[i] = self.0[i] + o.0[i];
        }
        Self(r)
    }
    fn eval(&self, p: Vec3) -> f64 {
        let (x, y, z) = (p.x as f64, p.y as f64, p.z as f64);
        let q = &self.0;
        let v = q[0] * x * x + 2.0 * q[1] * x * y + 2.0 * q[2] * x * z + 2.0 * q[3] * x
            + q[4] * y * y + 2.0 * q[5] * y * z + 2.0 * q[6] * y
            + q[7] * z * z + 2.0 * q[8] * z + q[9];
        if v < 0.0 { 0.0 } else { v }
    }
}

#[derive(Clone, Copy)]
struct HeapEdge {
    cost: f64,
    u: u32,
    v: u32,
    gen_u: u32,
    gen_v: u32,
}

impl PartialEq for HeapEdge {
    fn eq(&self, o: &Self) -> bool {
        self.cost == o.cost && self.u == o.u && self.v == o.v
    }
}
impl Eq for HeapEdge {}
impl PartialOrd for HeapEdge {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for HeapEdge {
    fn cmp(&self, o: &Self) -> Ordering {
        // Min-heap by cost, deterministic tie-break by (u, v).
        o.cost.total_cmp(&self.cost).then_with(|| o.u.cmp(&self.u)).then_with(|| o.v.cmp(&self.v))
    }
}

/// Output of mesh simplification with the maximum geometric error (in metres) reached.
pub struct SimplifyResult {
    pub mesh: MeshData,
    pub max_error: f32,
}

/// Simplifies `mesh` down toward `target_tris` triangles while respecting `locked` vertices.
///
/// Seam vertices (different UVs at same position) and border edges are preserved when `lock_borders`.
pub fn simplify_mesh(
    mesh: &MeshData,
    target_tris: usize,
    locked: Option<&[bool]>,
    lock_borders: bool,
) -> SimplifyResult {
    let vcount = mesh.positions.len();
    let tcount = mesh.indices.len() / 3;
    if vcount == 0 || tcount <= target_tris {
        return SimplifyResult { mesh: mesh.clone(), max_error: 0.0 };
    }
    let has_n = mesh.normals.len() == vcount;
    let has_u0 = mesh.uv0.len() == vcount;
    let has_j = mesh.joints.len() == vcount;
    let has_w = mesh.weights.len() == vcount;

    let mut pos = mesh.positions.clone();
    let mut norm = mesh.normals.clone();
    let mut uv0 = mesh.uv0.clone();
    let mut joints = mesh.joints.clone();
    let mut weights = mesh.weights.clone();

    let mut tris: Vec<[u32; 3]> = mesh.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let mut tri_alive = vec![true; tris.len()];
    let mut v_tris: Vec<Vec<usize>> = vec![Vec::new(); vcount];
    let mut edge_counts: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut pos_map: BTreeMap<[u32; 3], u32> = BTreeMap::new();
    let mut is_seam = vec![false; vcount];

    let fkey = |p: Vec3| -> [u32; 3] {
        [
            if p.x == 0.0 { 0 } else { p.x.to_bits() },
            if p.y == 0.0 { 0 } else { p.y.to_bits() },
            if p.z == 0.0 { 0 } else { p.z.to_bits() },
        ]
    };
    for (vi, &p) in pos.iter().enumerate() {
        let k = fkey(p);
        if let Some(&first) = pos_map.get(&k) {
            is_seam[first as usize] = true;
            is_seam[vi] = true;
        } else {
            pos_map.insert(k, vi as u32);
        }
    }

    let mut quadrics = vec![Quadric::default(); vcount];
    for (ti, tri) in tris.iter().enumerate() {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        v_tris[a].push(ti);
        v_tris[b].push(ti);
        v_tris[c].push(ti);
        for &(x, y) in &[(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let e = if x < y { (x, y) } else { (y, x) };
            *edge_counts.entry(e).or_insert(0) += 1;
        }
        let pa = pos[a];
        let e1 = pos[b] - pa;
        let e2 = pos[c] - pa;
        let cross = e1.cross(e2);
        let area2 = cross.length();
        if area2 > 1e-12 {
            let n = cross / area2;
            let d = -n.dot(pa);
            let q = Quadric::from_plane(n.x as f64, n.y as f64, n.z as f64, d as f64, area2 as f64 * 0.5);
            quadrics[a] = quadrics[a].add(q);
            quadrics[b] = quadrics[b].add(q);
            quadrics[c] = quadrics[c].add(q);
        }
    }

    let mut v_locked = vec![false; vcount];
    if let Some(mask) = locked {
        for (i, &l) in mask.iter().enumerate().take(vcount) {
            v_locked[i] = l;
        }
    }
    if lock_borders {
        for (&(a, b), &cnt) in &edge_counts {
            if cnt == 1 {
                v_locked[a as usize] = true;
                v_locked[b as usize] = true;
            }
        }
        for (i, &s) in is_seam.iter().enumerate() {
            if s {
                v_locked[i] = true;
            }
        }
    } else {
        // Softly penalize border edges so silhouettes survive simplification.
        for (&(a, b), &cnt) in &edge_counts {
            if cnt == 1 {
                let pa = pos[a as usize];
                let pb = pos[b as usize];
                let dir = pb - pa;
                let len = dir.length();
                if len > 1e-8 && !v_tris[a as usize].is_empty() {
                    let ti = v_tris[a as usize][0];
                    let t = tris[ti];
                    let fnrm = (pos[t[1] as usize] - pos[t[0] as usize])
                        .cross(pos[t[2] as usize] - pos[t[0] as usize])
                        .normalize_or(Vec3::Y);
                    let bn = dir.cross(fnrm).normalize_or(Vec3::Y);
                    let q = Quadric::from_plane(
                        bn.x as f64, bn.y as f64, bn.z as f64, -bn.dot(pa) as f64, len as f64 * 100.0,
                    );
                    quadrics[a as usize] = quadrics[a as usize].add(q);
                    quadrics[b as usize] = quadrics[b as usize].add(q);
                }
            }
        }
    }

    let mut v_alive = vec![true; vcount];
    let mut v_gen = vec![0u32; vcount];
    let mut heap = BinaryHeap::new();
    let eval_edge = |u: u32, v: u32, q: &[Quadric], p: &[Vec3], lk: &[bool]| -> Option<(f64, Vec3, bool)> {
        if lk[u as usize] && lk[v as usize] {
            return None;
        }
        let qs = q[u as usize].add(q[v as usize]);
        let (target, move_u) = if lk[u as usize] {
            (p[u as usize], false)
        } else if lk[v as usize] {
            (p[v as usize], true)
        } else {
            let mid = (p[u as usize] + p[v as usize]) * 0.5;
            let cu = qs.eval(p[u as usize]);
            let cv = qs.eval(p[v as usize]);
            let cm = qs.eval(mid);
            if cm <= cu && cm <= cv {
                (mid, false)
            } else if cu <= cv {
                (p[u as usize], false)
            } else {
                (p[v as usize], true)
            }
        };
        let cost = qs.eval(target);
        Some((cost, target, move_u))
    };

    for &(u, v) in edge_counts.keys() {
        if let Some((cost, _, _)) = eval_edge(u, v, &quadrics, &pos, &v_locked) {
            heap.push(HeapEdge { cost, u, v, gen_u: 0, gen_v: 0 });
        }
    }

    let mut alive_tris = tcount;
    let mut max_err_sq = 0.0f64;

    while alive_tris > target_tris {
        let Some(e) = heap.pop() else { break };
        let (u0, v0) = (e.u as usize, e.v as usize);
        if !v_alive[u0] || !v_alive[v0] || e.gen_u != v_gen[u0] || e.gen_v != v_gen[v0] {
            continue;
        }
        if v_locked[u0] && v_locked[v0] {
            continue;
        }
        let Some((cost, target, swap_keep)) = eval_edge(e.u, e.v, &quadrics, &pos, &v_locked) else {
            continue;
        };
        let (keep, drop_v) = if swap_keep { (v0, u0) } else { (u0, v0) };
        if v_locked[drop_v] {
            continue;
        }
        // Check that no surviving triangle flips its normal or collapses weirdly.
        if would_flip(keep, drop_v, target, &tris, &tri_alive, &v_tris, &pos) {
            continue;
        }
        // Perform collapse: drop_v -> keep.
        let t_blend = if (pos[keep] - pos[drop_v]).length() > 1e-8 {
            ((target - pos[keep]).length() / (pos[drop_v] - pos[keep]).length()).clamp(0.0, 1.0)
        } else {
            0.5
        };
        pos[keep] = target;
        if has_n {
            norm[keep] = norm[keep].lerp(norm[drop_v], t_blend).normalize_or(norm[keep]);
        }
        if has_u0 {
            uv0[keep] = Vec2::new(
                uv0[keep].x + (uv0[drop_v].x - uv0[keep].x) * t_blend,
                uv0[keep].y + (uv0[drop_v].y - uv0[keep].y) * t_blend,
            );
        }
        if has_j && has_w {
            let (nj, nw) = blend_skin(joints[keep], weights[keep], joints[drop_v], weights[drop_v], t_blend);
            joints[keep] = nj;
            weights[keep] = nw;
        }
        quadrics[keep] = quadrics[keep].add(quadrics[drop_v]);
        v_alive[drop_v] = false;
        v_gen[keep] = v_gen[keep].wrapping_add(1);
        max_err_sq = max_err_sq.max(cost);

        let moved_tris = std::mem::take(&mut v_tris[drop_v]);
        for ti in moved_tris {
            if !tri_alive[ti] {
                continue;
            }
            let tri = &mut tris[ti];
            for v in tri.iter_mut() {
                if *v == drop_v as u32 {
                    *v = keep as u32;
                }
            }
            if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
                tri_alive[ti] = false;
                alive_tris -= 1;
            } else {
                v_tris[keep].push(ti);
            }
        }
        v_tris[keep].retain(|&ti| tri_alive[ti]);
        v_tris[keep].sort_unstable();
        v_tris[keep].dedup();

        // Re-score adjacent edges around `keep`.
        let mut neighbors = Vec::new();
        for &ti in &v_tris[keep] {
            for &nv in &tris[ti] {
                if nv as usize != keep && v_alive[nv as usize] {
                    neighbors.push(nv);
                }
            }
        }
        neighbors.sort_unstable();
        neighbors.dedup();
        for nv in neighbors {
            let (a, b) = if (keep as u32) < nv { (keep as u32, nv) } else { (nv, keep as u32) };
            if let Some((c, _, _)) = eval_edge(a, b, &quadrics, &pos, &v_locked) {
                heap.push(HeapEdge {
                    cost: c, u: a, v: b, gen_u: v_gen[a as usize], gen_v: v_gen[b as usize],
                });
            }
        }
    }

    // Compact surviving vertices and triangles.
    let mut out = MeshData::default();
    let mut remap = vec![u32::MAX; vcount];
    for (ti, tri) in tris.iter().enumerate() {
        if !tri_alive[ti] {
            continue;
        }
        let mut out_tri = [0u32; 3];
        for (k, &vi) in tri.iter().enumerate() {
            let v = vi as usize;
            if remap[v] == u32::MAX {
                remap[v] = out.positions.len() as u32;
                out.positions.push(pos[v]);
                if has_n { out.normals.push(norm[v]); }
                if has_u0 { out.uv0.push(uv0[v]); }
                if has_j { out.joints.push(joints[v]); }
                if has_w { out.weights.push(weights[v]); }
            }
            out_tri[k] = remap[v];
        }
        out.indices.extend_from_slice(&out_tri);
    }
    SimplifyResult { mesh: out, max_error: max_err_sq.sqrt() as f32 }
}

fn would_flip(
    keep: usize,
    drop_v: usize,
    target: Vec3,
    tris: &[[u32; 3]],
    alive: &[bool],
    v_tris: &[Vec<usize>],
    pos: &[Vec3],
) -> bool {
    for &ti in v_tris[keep].iter().chain(v_tris[drop_v].iter()) {
        if !alive[ti] {
            continue;
        }
        let t = tris[ti];
        let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
        let has_k = a == keep || b == keep || c == keep;
        let has_d = a == drop_v || b == drop_v || c == drop_v;
        if has_k && has_d {
            continue;
        }
        let old_n = (pos[b] - pos[a]).cross(pos[c] - pos[a]);
        let pa = if a == keep || a == drop_v { target } else { pos[a] };
        let pb = if b == keep || b == drop_v { target } else { pos[b] };
        let pc = if c == keep || c == drop_v { target } else { pos[c] };
        let new_n = (pb - pa).cross(pc - pa);
        if old_n.length_squared() > 1e-16 && new_n.length_squared() > 1e-16 && old_n.dot(new_n) <= 0.0 {
            return true;
        }
    }
    false
}

fn blend_skin(j0: [u16; 4], w0: Vec4, j1: [u16; 4], w1: Vec4, t: f32) -> ([u16; 4], Vec4) {
    let mut acc: Vec<(u16, f32)> = Vec::with_capacity(8);
    let add = |list: &mut Vec<(u16, f32)>, j: u16, w: f32| {
        if w <= 1e-6 {
            return;
        }
        if let Some(item) = list.iter_mut().find(|x| x.0 == j) {
            item.1 += w;
        } else {
            list.push((j, w));
        }
    };
    let s = 1.0 - t;
    let wa = w0.to_array();
    let wb = w1.to_array();
    for k in 0..4 {
        add(&mut acc, j0[k], wa[k] * s);
        add(&mut acc, j1[k], wb[k] * t);
    }
    acc.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    acc.truncate(4);
    let sum: f32 = acc.iter().map(|x| x.1).sum();
    let inv = if sum > 1e-8 { 1.0 / sum } else { 0.0 };
    let mut jo = [0u16; 4];
    let mut wo = [0.0f32; 4];
    for (k, &(j, w)) in acc.iter().enumerate() {
        jo[k] = j;
        wo[k] = w * inv;
    }
    (jo, Vec4::from_array(wo))
}
