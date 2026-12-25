//! Mesh processing: normals, seam-splitting tangents, welding, Forsyth cache, fetch, and quantization.
use crate::MeshData;
use aero_math::{Vec2, Vec3, Vec4};
use std::collections::BTreeMap;

const CACHE_SIZE: usize = 32;

fn valid(m: &MeshData) -> bool {
    let n = m.positions.len();
    [
        m.uv0.len(),
        m.uv1.len(),
        m.normals.len(),
        m.tangents.len(),
        m.colors.len(),
        m.joints.len(),
        m.weights.len(),
    ]
    .iter()
    .all(|&k| k == 0 || k == n)
        && m.indices.iter().all(|&i| (i as usize) < n)
        && m.indices.len() % 3 == 0
}

#[inline]
fn norm_bits(v: f32) -> u32 {
    if v == 0.0 { 0.0f32.to_bits() } else { v.to_bits() }
}

/// Area-weighted smooth normals, with a finite fallback for isolated vertices.
pub fn compute_normals(m: &mut MeshData) {
    m.normals = vec![Vec3::ZERO; m.positions.len()];
    if !valid(m) {
        return;
    }
    for tri in m.indices.chunks_exact(3) {
        let p = |i: usize| m.positions[tri[i] as usize];
        let n = (p(1) - p(0)).cross(p(2) - p(0));
        for &i in tri {
            m.normals[i as usize] += n;
        }
    }
    for n in &mut m.normals {
        *n = n.normalize_or(Vec3::Y);
    }
}

fn fallback_tangent(n: Vec3) -> Vec3 {
    let axis = if n.x.abs() < 0.8 { Vec3::X } else { Vec3::Y };
    n.cross(axis).normalize_or(Vec3::Z)
}

/// Orthogonal tangent frame with handedness in W; splits vertices where corners disagree on sign.
pub fn compute_tangents(m: &mut MeshData) {
    if !valid(m) {
        return;
    }
    if m.normals.is_empty() {
        compute_normals(m);
    }
    let vcount = m.positions.len();
    let mut pos_sum = vec![(Vec3::ZERO, Vec3::ZERO); vcount];
    let mut neg_sum = vec![(Vec3::ZERO, Vec3::ZERO); vcount];
    let mut has_pos = vec![false; vcount];
    let mut has_neg = vec![false; vcount];
    let mut tri_signs = vec![1i8; m.indices.len() / 3];

    for (ti, tri) in m.indices.chunks_exact(3).enumerate() {
        let p = |i: usize| m.positions[tri[i] as usize];
        let uv = |i: usize| m.uv0.get(tri[i] as usize).copied().unwrap_or(Vec2::ZERO);
        let (a, b) = (uv(1) - uv(0), uv(2) - uv(0));
        let det = a.cross(b);
        if det.abs() < 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let (u, v) = (p(1) - p(0), p(2) - p(0));
        let tan = (u * b.y - v * a.y) * inv;
        let bit = (v * a.x - u * b.x) * inv;
        let n0 = m.normals[tri[0] as usize];
        let sign = if n0.cross(tan).dot(bit) < 0.0 { -1i8 } else { 1i8 };
        tri_signs[ti] = sign;
        for &idx in tri {
            let vi = idx as usize;
            if sign >= 0 {
                has_pos[vi] = true;
                pos_sum[vi].0 += tan;
                pos_sum[vi].1 += bit;
            } else {
                has_neg[vi] = true;
                neg_sum[vi].0 += tan;
                neg_sum[vi].1 += bit;
            }
        }
    }

    let make_tan = |n: Vec3, (t, b): (Vec3, Vec3), sign: f32| -> Vec4 {
        let ortho = (t - n * n.dot(t)).normalize_or(fallback_tangent(n));
        let w = if t.length_squared() > 1e-12 {
            if n.cross(ortho).dot(b) < 0.0 { -1.0 } else { 1.0 }
        } else {
            sign
        };
        ortho.extend(w)
    };

    let mut split_map = vec![u32::MAX; vcount];
    let mut new_tangents = vec![Vec4::new(1.0, 0.0, 0.0, 1.0); vcount];
    for vi in 0..vcount {
        let n = m.normals[vi];
        new_tangents[vi] = if has_pos[vi] {
            make_tan(n, pos_sum[vi], 1.0)
        } else if has_neg[vi] {
            make_tan(n, neg_sum[vi], -1.0)
        } else {
            fallback_tangent(n).extend(1.0)
        };
    }

    // Only clone vertices when both positive and negative handedness triangles share a vertex.
    let mut extras = Vec::new();
    for (ti, tri) in m.indices.chunks_exact_mut(3).enumerate() {
        if tri_signs[ti] >= 0 {
            continue;
        }
        for idx in tri.iter_mut() {
            let vi = *idx as usize;
            if !has_pos[vi] {
                continue;
            }
            if split_map[vi] == u32::MAX {
                let new_idx = (vcount + extras.len()) as u32;
                split_map[vi] = new_idx;
                let t = make_tan(m.normals[vi], neg_sum[vi], -1.0);
                extras.push((vi, t));
            }
            *idx = split_map[vi];
        }
    }

    m.tangents = new_tangents;
    for (src, tan) in extras {
        m.positions.push(m.positions[src]);
        m.normals.push(m.normals[src]);
        m.tangents.push(tan);
        if !m.uv0.is_empty() { m.uv0.push(m.uv0[src]); }
        if !m.uv1.is_empty() { m.uv1.push(m.uv1[src]); }
        if !m.colors.is_empty() { m.colors.push(m.colors[src]); }
        if !m.joints.is_empty() { m.joints.push(m.joints[src]); }
        if !m.weights.is_empty() { m.weights.push(m.weights[src]); }
    }
}

fn remap(m: &MeshData, order: &[usize], indices: Vec<u32>) -> MeshData {
    macro_rules! channel {
        ($v:ident) => {
            if m.$v.is_empty() {
                Vec::new()
            } else {
                order.iter().map(|&i| m.$v[i]).collect()
            }
        };
    }
    MeshData {
        positions: channel!(positions),
        normals: channel!(normals),
        tangents: channel!(tangents),
        uv0: channel!(uv0),
        uv1: channel!(uv1),
        colors: channel!(colors),
        joints: channel!(joints),
        weights: channel!(weights),
        indices,
    }
}

/// Reorder vertices by first reference, removing unreferenced vertices.
pub fn optimize_vertex_fetch(m: &mut MeshData) {
    if !valid(m) || m.indices.is_empty() {
        return;
    }
    let mut order = Vec::new();
    let mut used = vec![u32::MAX; m.positions.len()];
    let indices = m
        .indices
        .iter()
        .map(|&i| {
            let slot = &mut used[i as usize];
            if *slot == u32::MAX {
                *slot = order.len() as u32;
                order.push(i as usize);
            }
            *slot
        })
        .collect();
    *m = remap(m, &order, indices);
}

/// Merge only exact matches across all channels, treating `-0.0` and `+0.0` as equal.
pub fn weld_vertices(m: &MeshData) -> MeshData {
    if !valid(m) {
        return m.clone();
    }
    let mut unique = BTreeMap::new();
    let mut order = Vec::new();
    let mut lookup = Vec::with_capacity(m.positions.len());
    for i in 0..m.positions.len() {
        let mut key = Vec::with_capacity(24);
        macro_rules! bits {
            ($v:ident, $($c:ident),+) => {
                if let Some(v) = m.$v.get(i) { $(key.push(norm_bits(v.$c));)+ }
            }
        }
        bits!(positions, x, y, z);
        bits!(normals, x, y, z);
        bits!(tangents, x, y, z, w);
        bits!(uv0, x, y);
        bits!(uv1, x, y);
        bits!(colors, x, y, z, w);
        bits!(weights, x, y, z, w);
        if let Some(j) = m.joints.get(i) {
            key.extend(j.iter().map(|&v| v as u32));
        }
        lookup.push(*unique.entry(key).or_insert_with(|| {
            order.push(i);
            order.len() as u32 - 1
        }));
    }
    remap(m, &order, m.indices.iter().map(|&i| lookup[i as usize]).collect())
}

/// Average cache misses per triangle for an LRU vertex cache of `size` entries.
pub fn compute_acmr(indices: &[u32], size: usize) -> f32 {
    if indices.is_empty() {
        return 0.0;
    }
    let mut cache = Vec::with_capacity(size);
    let mut misses = 0;
    for &i in indices {
        if let Some(at) = cache.iter().position(|&v| v == i) {
            cache.remove(at);
        } else {
            misses += 1;
        }
        if size > 0 {
            if cache.len() == size {
                cache.remove(0);
            }
            cache.push(i);
        }
    }
    misses as f32 * 3.0 / indices.len() as f32
}

fn forsyth_vertex_score(cache_pos: i32, active_tris: u32) -> f32 {
    if active_tris == 0 {
        return -1.0;
    }
    let mut score = if cache_pos < 0 {
        0.0
    } else if cache_pos < 3 {
        0.75
    } else {
        let scaler = 1.0 / (CACHE_SIZE as f32 - 3.0);
        (1.0 - (cache_pos as f32 - 3.0) * scaler).max(0.0).powf(1.5)
    };
    score += 2.0 * (active_tris as f32).powf(-0.5);
    score
}

/// Forsyth linear-speed 32-entry vertex cache optimizer (retains output only when ACMR improves).
pub fn optimize_vertex_cache(m: &mut MeshData) {
    let tcount = m.indices.len() / 3;
    if !valid(m) || tcount <= 1 {
        return;
    }
    let vcount = m.positions.len();
    let mut valence = vec![0u32; vcount];
    for &v in &m.indices {
        valence[v as usize] += 1;
    }
    let mut offsets = vec![0usize; vcount + 1];
    for i in 0..vcount {
        offsets[i + 1] = offsets[i] + valence[i] as usize;
    }
    let mut adj = vec![0u32; m.indices.len()];
    let mut fill = offsets[..vcount].to_vec();
    for ti in 0..tcount {
        for k in 0..3 {
            let v = m.indices[ti * 3 + k] as usize;
            adj[fill[v]] = ti as u32;
            fill[v] += 1;
        }
    }
    let mut cache_pos = vec![-1i32; vcount];
    let mut vscore: Vec<f32> = valence.iter().map(|&c| forsyth_vertex_score(-1, c)).collect();
    let mut added = vec![false; tcount];
    let mut tscore = vec![0.0f32; tcount];
    for ti in 0..tcount {
        let a = m.indices[ti * 3] as usize;
        let b = m.indices[ti * 3 + 1] as usize;
        let c = m.indices[ti * 3 + 2] as usize;
        tscore[ti] = vscore[a] + vscore[b] + vscore[c];
    }

    let mut cache: Vec<u32> = Vec::with_capacity(CACHE_SIZE + 3);
    let mut out = Vec::with_capacity(m.indices.len());
    let mut scan = 0usize;
    let mut best_tri = 0usize;
    let mut best_score = -1.0f32;

    for _ in 0..tcount {
        if best_score < 0.0 {
            while scan < tcount && added[scan] {
                scan += 1;
            }
            if scan >= tcount {
                break;
            }
            best_tri = scan;
        }
        added[best_tri] = true;
        let tri = [
            m.indices[best_tri * 3],
            m.indices[best_tri * 3 + 1],
            m.indices[best_tri * 3 + 2],
        ];
        out.extend_from_slice(&tri);
        for &v in &tri {
            let vi = v as usize;
            valence[vi] = valence[vi].saturating_sub(1);
            if let Some(p) = cache.iter().position(|&x| x == v) {
                cache.remove(p);
            }
            cache.insert(0, v);
        }
        while cache.len() > CACHE_SIZE + 3 {
            let evicted = cache.pop().unwrap() as usize;
            cache_pos[evicted] = -1;
            vscore[evicted] = forsyth_vertex_score(-1, valence[evicted]);
        }
        for (idx, &v) in cache.iter().enumerate() {
            let vi = v as usize;
            let cp = if idx < CACHE_SIZE { idx as i32 } else { -1 };
            cache_pos[vi] = cp;
            vscore[vi] = forsyth_vertex_score(cp, valence[vi]);
        }
        best_score = -1.0;
        for &v in &cache {
            let vi = v as usize;
            for &ti in &adj[offsets[vi]..offsets[vi + 1]] {
                let tu = ti as usize;
                if added[tu] {
                    continue;
                }
                let s = vscore[m.indices[tu * 3] as usize]
                    + vscore[m.indices[tu * 3 + 1] as usize]
                    + vscore[m.indices[tu * 3 + 2] as usize];
                tscore[tu] = s;
                if s > best_score {
                    best_score = s;
                    best_tri = tu;
                }
            }
        }
        while cache.len() > CACHE_SIZE {
            let evicted = cache.pop().unwrap() as usize;
            cache_pos[evicted] = -1;
            vscore[evicted] = forsyth_vertex_score(-1, valence[evicted]);
        }
    }
    if compute_acmr(&out, CACHE_SIZE) <= compute_acmr(&m.indices, CACHE_SIZE) {
        m.indices = out;
    }
}

pub use crate::quantize::{quantize_mesh, QuantizedMesh};
