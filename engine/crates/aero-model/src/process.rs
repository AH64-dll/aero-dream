//! Smooth normals, and tangents that split the corners on a mirrored seam.
use crate::MeshData;
use aero_math::{Vec2, Vec3, Vec4};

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
