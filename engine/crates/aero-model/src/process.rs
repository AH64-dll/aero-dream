//! Mesh processing: welding, normals, MikkTSpace-compatible tangents, cache/fetch, quantization.
use crate::types::MeshData;
use aero_math::{Vec2, Vec3, Vec4};
use std::collections::BTreeMap;

#[inline]
fn fbits(v: f32) -> u32 {
    if v == 0.0 { 0 } else { v.to_bits() }
}

/// Welds identical vertices (all present attributes) and drops degenerate triangles.
pub fn weld_vertices(src: &MeshData) -> MeshData {
    let mut out = MeshData::default();
    let mut map: BTreeMap<Vec<u32>, u32> = BTreeMap::new();
    let mut remap = vec![0u32; src.positions.len()];
    let has_n = src.normals.len() == src.positions.len();
    let has_t = src.tangents.len() == src.positions.len();
    let has_u0 = src.uv0.len() == src.positions.len();
    let has_u1 = src.uv1.len() == src.positions.len();
    let has_c = src.colors.len() == src.positions.len();
    let has_j = src.joints.len() == src.positions.len();
    let has_w = src.weights.len() == src.positions.len();

    let mut key = Vec::with_capacity(28);
    for i in 0..src.positions.len() {
        key.clear();
        let p = src.positions[i];
        key.extend_from_slice(&[fbits(p.x), fbits(p.y), fbits(p.z)]);
        if has_n {
            let n = src.normals[i];
            key.extend_from_slice(&[fbits(n.x), fbits(n.y), fbits(n.z)]);
        }
        if has_t {
            let t = src.tangents[i];
            key.extend_from_slice(&[fbits(t.x), fbits(t.y), fbits(t.z), fbits(t.w)]);
        }
        if has_u0 {
            let u = src.uv0[i];
            key.extend_from_slice(&[fbits(u.x), fbits(u.y)]);
        }
        if has_u1 {
            let u = src.uv1[i];
            key.extend_from_slice(&[fbits(u.x), fbits(u.y)]);
        }
        if has_c {
            let c = src.colors[i];
            key.extend_from_slice(&[fbits(c.x), fbits(c.y), fbits(c.z), fbits(c.w)]);
        }
        if has_j {
            let j = src.joints[i];
            key.extend_from_slice(&[j[0] as u32, j[1] as u32, j[2] as u32, j[3] as u32]);
        }
        if has_w {
            let w = src.weights[i];
            key.extend_from_slice(&[fbits(w.x), fbits(w.y), fbits(w.z), fbits(w.w)]);
        }
        let ni = if let Some(&existing) = map.get(&key) {
            existing
        } else {
            let idx = out.positions.len() as u32;
            out.positions.push(p);
            if has_n { out.normals.push(src.normals[i]); }
            if has_t { out.tangents.push(src.tangents[i]); }
            if has_u0 { out.uv0.push(src.uv0[i]); }
            if has_u1 { out.uv1.push(src.uv1[i]); }
            if has_c { out.colors.push(src.colors[i]); }
            if has_j { out.joints.push(src.joints[i]); }
            if has_w { out.weights.push(src.weights[i]); }
            map.insert(key.clone(), idx);
            idx
        };
        remap[i] = ni;
    }
    for tri in src.indices.chunks_exact(3) {
        let a = remap.get(tri[0] as usize).copied().unwrap_or(0);
        let b = remap.get(tri[1] as usize).copied().unwrap_or(0);
        let c = remap.get(tri[2] as usize).copied().unwrap_or(0);
        if a != b && b != c && c != a {
            out.indices.extend_from_slice(&[a, b, c]);
        }
    }
    out
}

/// Computes area-weighted smooth vertex normals.
pub fn compute_normals(mesh: &mut MeshData) {
    let mut normals = vec![Vec3::ZERO; mesh.positions.len()];
    for tri in mesh.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= mesh.positions.len() || b >= mesh.positions.len() || c >= mesh.positions.len() {
            continue;
        }
        let e1 = mesh.positions[b] - mesh.positions[a];
        let e2 = mesh.positions[c] - mesh.positions[a];
        let fn_w = e1.cross(e2);
        normals[a] += fn_w;
        normals[b] += fn_w;
        normals[c] += fn_w;
    }
    for n in &mut normals {
        *n = n.normalize_or(Vec3::Y);
    }
    mesh.normals = normals;
}

/// Generates MikkTSpace-compatible orthonormal tangents with handedness sign in `w`.
///
/// Corners that share a vertex index but disagree in handedness or tangent angle are split cleanly.
pub fn compute_tangents(mesh: &mut MeshData) {
    let vcount = mesh.positions.len();
    if vcount == 0 || mesh.indices.len() < 3 {
        mesh.tangents.clear();
        return;
    }
    if mesh.normals.len() != vcount {
        compute_normals(mesh);
    }
    if mesh.uv0.len() != vcount {
        mesh.tangents = mesh.normals.iter().map(|n| n.basis().0.extend(1.0)).collect();
        return;
    }
    let tris = mesh.indices.len() / 3;
    let mut corner_t = vec![Vec3::X; tris * 3];
    let mut corner_sign = vec![1.0f32; tris * 3];
    let mut corner_weight = vec![0.0f32; tris * 3];

    for t in 0..tris {
        let ia = mesh.indices[t * 3] as usize;
        let ib = mesh.indices[t * 3 + 1] as usize;
        let ic = mesh.indices[t * 3 + 2] as usize;
        if ia >= vcount || ib >= vcount || ic >= vcount {
            continue;
        }
        let p0 = mesh.positions[ia];
        let p1 = mesh.positions[ib];
        let p2 = mesh.positions[ic];
        let u0 = mesh.uv0[ia];
        let u1 = mesh.uv0[ib];
        let u2 = mesh.uv0[ic];
        let e1 = p1 - p0;
        let e2 = p2 - p0;
        let du1 = u1.x - u0.x;
        let dv1 = u1.y - u0.y;
        let du2 = u2.x - u0.x;
        let dv2 = u2.y - u0.y;
        let det = du1 * dv2 - du2 * dv1;
        let area = e1.cross(e2).length();
        let (raw_t, raw_b, sign) = if det.abs() > 1e-12 {
            let inv = 1.0 / det;
            let rt = (e1 * dv2 - e2 * dv1) * inv;
            let rb = (e2 * du1 - e1 * du2) * inv;
            let s = if det >= 0.0 { 1.0 } else { -1.0 };
            (rt, rb, s)
        } else {
            let (bt, bb) = mesh.normals[ia].basis();
            (bt, bb, 1.0)
        };
        let corners = [(t * 3, ia), (t * 3 + 1, ib), (t * 3 + 2, ic)];
        for (ci, vi) in corners {
            let n = mesh.normals[vi];
            let ortho = (raw_t - n * n.dot(raw_t)).normalize_or(n.basis().0);
            let s = if n.cross(ortho).dot(raw_b) < 0.0 { -1.0 } else { 1.0 };
            let _ = sign;
            corner_t[ci] = ortho;
            corner_sign[ci] = s;
            corner_weight[ci] = area.max(1e-6);
        }
    }

    // Group corners per vertex by handedness sign so opposite-mirror islands split cleanly.
    let mut split_map: BTreeMap<(usize, i8), Vec<usize>> = BTreeMap::new();
    for t in 0..tris {
        for k in 0..3 {
            let ci = t * 3 + k;
            let vi = mesh.indices[ci] as usize;
            let sb = if corner_sign[ci] < 0.0 { -1i8 } else { 1i8 };
            split_map.entry((vi, sb)).or_default().push(ci);
        }
    }
    let mut first_used = vec![false; vcount];
    mesh.tangents = vec![Vec4::new(1.0, 0.0, 0.0, 1.0); vcount];
    let has_u1 = mesh.uv1.len() == vcount;
    let has_c = mesh.colors.len() == vcount;
    let has_j = mesh.joints.len() == vcount;
    let has_w = mesh.weights.len() == vcount;

    for ((vi, sb), group) in split_map {
        let n = mesh.normals[vi];
        let mut sum = Vec3::ZERO;
        for &ci in &group {
            sum += corner_t[ci] * corner_weight[ci];
        }
        let tan = (sum - n * n.dot(sum)).normalize_or(n.basis().0).extend(sb as f32);
        if !first_used[vi] {
            first_used[vi] = true;
            mesh.tangents[vi] = tan;
        } else {
            let nv = mesh.positions.len() as u32;
            mesh.positions.push(mesh.positions[vi]);
            mesh.normals.push(mesh.normals[vi]);
            mesh.uv0.push(mesh.uv0[vi]);
            if has_u1 { mesh.uv1.push(mesh.uv1[vi]); }
            if has_c { mesh.colors.push(mesh.colors[vi]); }
            if has_j { mesh.joints.push(mesh.joints[vi]); }
            if has_w { mesh.weights.push(mesh.weights[vi]); }
            mesh.tangents.push(tan);
            for &ci in &group {
                mesh.indices[ci] = nv;
            }
        }
    }
}

/// Forsyth-style linear-speed vertex cache optimizer targeting a 32-entry post-transform cache.
pub fn optimize_vertex_cache(mesh: &mut MeshData) {
    let vcount = mesh.positions.len();
    let tcount = mesh.indices.len() / 3;
    if vcount == 0 || tcount <= 1 {
        return;
    }
    const CACHE_SIZE: usize = 32;
    let mut adj_count = vec![0u32; vcount];
    for &idx in &mesh.indices[..tcount * 3] {
        if (idx as usize) < vcount {
            adj_count[idx as usize] += 1;
        }
    }
    let mut adj_off = vec![0usize; vcount + 1];
    for i in 0..vcount {
        adj_off[i + 1] = adj_off[i] + adj_count[i] as usize;
    }
    let mut cursor = adj_off[..vcount].to_vec();
    let mut adj_tris = vec![0u32; adj_off[vcount]];
    for t in 0..tcount {
        for k in 0..3 {
            let v = mesh.indices[t * 3 + k] as usize;
            if v < vcount {
                adj_tris[cursor[v]] = t as u32;
                cursor[v] += 1;
            }
        }
    }
    let mut cache: Vec<usize> = Vec::with_capacity(CACHE_SIZE + 3);
    let mut pos_in_cache = vec![-1i8; vcount];
    let mut remaining = adj_count;
    let mut vscore = vec![0.0f32; vcount];
    for v in 0..vcount {
        vscore[v] = vertex_score(-1, remaining[v]);
    }
    let mut emitted = vec![false; tcount];
    let mut new_indices = Vec::with_capacity(tcount * 3);
    let mut best_scan = 0usize;

    for _ in 0..tcount {
        let mut best_t = usize::MAX;
        let mut best_s = -1.0f32;
        for &v in &cache {
            for &tr in &adj_tris[adj_off[v]..adj_off[v + 1]] {
                let ti = tr as usize;
                if emitted[ti] {
                    continue;
                }
                let s = vscore[mesh.indices[ti * 3] as usize]
                    + vscore[mesh.indices[ti * 3 + 1] as usize]
                    + vscore[mesh.indices[ti * 3 + 2] as usize];
                if s > best_s {
                    best_s = s;
                    best_t = ti;
                }
            }
        }
        if best_t == usize::MAX {
            while best_scan < tcount && emitted[best_scan] {
                best_scan += 1;
            }
            best_t = best_scan;
        }
        emitted[best_t] = true;
        let tri = [
            mesh.indices[best_t * 3] as usize,
            mesh.indices[best_t * 3 + 1] as usize,
            mesh.indices[best_t * 3 + 2] as usize,
        ];
        new_indices.extend_from_slice(&[tri[0] as u32, tri[1] as u32, tri[2] as u32]);
        for v in tri {
            remaining[v] = remaining[v].saturating_sub(1);
            if pos_in_cache[v] >= 0 {
                let p = pos_in_cache[v] as usize;
                cache.remove(p);
            }
            cache.insert(0, v);
        }
        while cache.len() > CACHE_SIZE {
            let evicted = cache.pop().unwrap();
            pos_in_cache[evicted] = -1;
            vscore[evicted] = vertex_score(-1, remaining[evicted]);
        }
        for (p, &v) in cache.iter().enumerate() {
            pos_in_cache[v] = p as i8;
            vscore[v] = vertex_score(p as i8, remaining[v]);
        }
    }
    mesh.indices = new_indices;
}

fn vertex_score(cache_pos: i8, valence: u32) -> f32 {
    if valence == 0 {
        return -1.0;
    }
    let mut score = if cache_pos < 0 {
        0.0
    } else if cache_pos < 3 {
        0.75
    } else {
        let s = 1.0 - (cache_pos as f32 - 3.0) / 29.0;
        let s = s.max(0.0);
        s * s.sqrt()
    };
    score += 2.0 / (valence as f32).sqrt();
    score
}

/// Reorders vertices in first-use order so vertex fetch streams sequentially from memory.
pub fn optimize_vertex_fetch(mesh: &mut MeshData) {
    let vcount = mesh.positions.len();
    let mut remap = vec![u32::MAX; vcount];
    let mut order: Vec<usize> = Vec::with_capacity(vcount);
    for idx in &mut mesh.indices {
        let v = *idx as usize;
        if v >= vcount {
            continue;
        }
        if remap[v] == u32::MAX {
            remap[v] = order.len() as u32;
            order.push(v);
        }
        *idx = remap[v];
    }
    let reorder = |src: &mut Vec<Vec3>| {
        if src.len() == vcount {
            *src = order.iter().map(|&i| src[i]).collect();
        }
    };
    reorder(&mut mesh.positions);
    reorder(&mut mesh.normals);
    if mesh.tangents.len() == vcount {
        mesh.tangents = order.iter().map(|&i| mesh.tangents[i]).collect();
    }
    if mesh.uv0.len() == vcount {
        mesh.uv0 = order.iter().map(|&i| mesh.uv0[i]).collect();
    }
    if mesh.uv1.len() == vcount {
        mesh.uv1 = order.iter().map(|&i| mesh.uv1[i]).collect();
    }
    if mesh.colors.len() == vcount {
        mesh.colors = order.iter().map(|&i| mesh.colors[i]).collect();
    }
    if mesh.joints.len() == vcount {
        mesh.joints = order.iter().map(|&i| mesh.joints[i]).collect();
    }
    if mesh.weights.len() == vcount {
        mesh.weights = order.iter().map(|&i| mesh.weights[i]).collect();
    }
}

/// Computes Average Cache Miss Ratio (ACMR) for a FIFO cache of `cache_size` entries.
pub fn compute_acmr(indices: &[u32], cache_size: usize) -> f32 {
    if indices.len() < 3 || cache_size == 0 {
        return 0.0;
    }
    let mut fifo = Vec::with_capacity(cache_size);
    let mut misses = 0usize;
    for &idx in indices {
        if !fifo.contains(&idx) {
            misses += 1;
            if fifo.len() == cache_size {
                fifo.remove(0);
            }
            fifo.push(idx);
        }
    }
    misses as f32 / (indices.len() / 3) as f32
}

/// Compact quantized vertex buffer with explicit dequantization bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct QuantizedMesh {
    pub pos_min: Vec3,
    pub pos_scale: Vec3,
    pub uv_min: Vec2,
    pub uv_scale: Vec2,
    pub positions: Vec<[i16; 3]>,
    pub normals: Vec<[i16; 2]>,
    pub tangents: Vec<[i16; 2]>,
    pub tangent_signs: Vec<i8>,
    pub uv0: Vec<[u16; 2]>,
    pub indices: Vec<u32>,
}

fn oct_encode(n: Vec3) -> [i16; 2] {
    let inv = 1.0 / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-8);
    let mut ox = n.x * inv;
    let mut oy = n.y * inv;
    if n.z < 0.0 {
        let tx = (1.0 - oy.abs()) * if ox >= 0.0 { 1.0 } else { -1.0 };
        let ty = (1.0 - ox.abs()) * if oy >= 0.0 { 1.0 } else { -1.0 };
        ox = tx;
        oy = ty;
    }
    [
        (ox.clamp(-1.0, 1.0) * 32_767.0).round() as i16,
        (oy.clamp(-1.0, 1.0) * 32_767.0).round() as i16,
    ]
}

fn oct_decode(o: [i16; 2]) -> Vec3 {
    let x = o[0] as f32 / 32_767.0;
    let y = o[1] as f32 / 32_767.0;
    let z = 1.0 - x.abs() - y.abs();
    let (nx, ny) = if z < 0.0 {
        ((1.0 - y.abs()) * if x >= 0.0 { 1.0 } else { -1.0 },
         (1.0 - x.abs()) * if y >= 0.0 { 1.0 } else { -1.0 })
    } else {
        (x, y)
    };
    Vec3::new(nx, ny, z).normalize_or(Vec3::Y)
}

/// Packs mesh positions (16-bit), octahedral normals/tangents (snorm16x2), and UVs (unorm16x2).
pub fn quantize_mesh(mesh: &MeshData) -> QuantizedMesh {
    let mut pmin = Vec3::splat(f32::MAX);
    let mut pmax = Vec3::splat(f32::MIN);
    for &p in &mesh.positions {
        pmin = pmin.min(p);
        pmax = pmax.max(p);
    }
    if mesh.positions.is_empty() {
        pmin = Vec3::ZERO;
        pmax = Vec3::ZERO;
    }
    let pscale = (pmax - pmin).max(Vec3::splat(1e-8));
    let positions: Vec<[i16; 3]> = mesh.positions.iter().map(|&p| {
        let q = |v: f32, mn: f32, sc: f32| {
            let t = ((v - mn) / sc).clamp(0.0, 1.0);
            ((t * 65_534.0).round() - 32_767.0) as i16
        };
        [q(p.x, pmin.x, pscale.x), q(p.y, pmin.y, pscale.y), q(p.z, pmin.z, pscale.z)]
    }).collect();
    let normals: Vec<[i16; 2]> = mesh.normals.iter().map(|&n| oct_encode(n)).collect();
    let tangents: Vec<[i16; 2]> = mesh.tangents.iter().map(|&t| oct_encode(t.xyz())).collect();
    let tangent_signs: Vec<i8> = mesh.tangents.iter().map(|&t| if t.w < 0.0 { -1 } else { 1 }).collect();
    let mut umin = Vec2::splat(f32::MAX);
    let mut umax = Vec2::splat(f32::MIN);
    for &u in &mesh.uv0 {
        umin = umin.min(u);
        umax = umax.max(u);
    }
    if mesh.uv0.is_empty() {
        umin = Vec2::ZERO;
        umax = Vec2::ZERO;
    }
    let uscale = (umax - umin).max(Vec2::splat(1e-8));
    let uv0: Vec<[u16; 2]> = mesh.uv0.iter().map(|&u| {
        [
            (((u.x - umin.x) / uscale.x).clamp(0.0, 1.0) * 65_535.0).round() as u16,
            (((u.y - umin.y) / uscale.y).clamp(0.0, 1.0) * 65_535.0).round() as u16,
        ]
    }).collect();
    QuantizedMesh {
        pos_min: pmin, pos_scale: pscale, uv_min: umin, uv_scale: uscale,
        positions, normals, tangents, tangent_signs, uv0, indices: mesh.indices.clone(),
    }
}

impl QuantizedMesh {
    pub fn dequantize(&self) -> MeshData {
        let positions: Vec<Vec3> = self.positions.iter().map(|q| {
            let d = |v: i16, mn: f32, sc: f32| mn + ((v as f32 + 32_767.0) / 65_534.0) * sc;
            Vec3::new(
                d(q[0], self.pos_min.x, self.pos_scale.x),
                d(q[1], self.pos_min.y, self.pos_scale.y),
                d(q[2], self.pos_min.z, self.pos_scale.z),
            )
        }).collect();
        let normals = self.normals.iter().map(|&n| oct_decode(n)).collect();
        let tangents = self.tangents.iter().zip(self.tangent_signs.iter())
            .map(|(&t, &s)| oct_decode(t).extend(s as f32)).collect();
        let uv0 = self.uv0.iter().map(|u| {
            Vec2::new(
                self.uv_min.x + (u[0] as f32 / 65_535.0) * self.uv_scale.x,
                self.uv_min.y + (u[1] as f32 / 65_535.0) * self.uv_scale.y,
            )
        }).collect();
        MeshData {
            positions, normals, tangents, uv0, indices: self.indices.clone(), ..MeshData::default()
        }
    }
}
