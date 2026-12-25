//! Mesh processing keeps every vertex channel aligned, including skin weights and UV seams.
use crate::MeshData;
use aero_math::{Vec2, Vec3};
use std::collections::BTreeMap;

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

/// Orthogonal tangent frame with the handedness of the texture mapping in W.
pub fn compute_tangents(m: &mut MeshData) {
    if !valid(m) {
        return;
    }
    if m.normals.is_empty() {
        compute_normals(m);
    }
    let mut sums = vec![(Vec3::ZERO, Vec3::ZERO); m.positions.len()];
    for tri in m.indices.chunks_exact(3) {
        let p = |i: usize| m.positions[tri[i] as usize];
        let uv = |i: usize| m.uv0.get(tri[i] as usize).copied().unwrap_or(Vec2::ZERO);
        let (a, b) = (uv(1) - uv(0), uv(2) - uv(0));
        let det = a.cross(b);
        if det.abs() < 1e-12 {
            continue;
        }
        let (u, v) = (p(1) - p(0), p(2) - p(0));
        for &i in tri {
            let s = &mut sums[i as usize];
            s.0 += (u * b.y - v * a.y) / det;
            s.1 += (v * a.x - u * b.x) / det;
        }
    }
    m.tangents = m
        .normals
        .iter()
        .zip(sums)
        .map(|(&n, (t, b))| {
            let axis = if n.x.abs() < 0.8 { Vec3::X } else { Vec3::Y };
            let fallback = n.cross(axis).normalize_or(Vec3::Z);
            let t = (t - n * n.dot(t)).normalize_or(fallback);
            t.extend(if n.cross(t).dot(b) < 0.0 { -1.0 } else { 1.0 })
        })
        .collect();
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

/// Reorder by first reference, removing unreferenced vertices.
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

/// Merge only exact matches in all channels.
pub fn weld_vertices(m: &MeshData) -> MeshData {
    if !valid(m) {
        return m.clone();
    }
    let mut unique = BTreeMap::new();
    let mut order = Vec::new();
    let mut lookup = Vec::new();
    for i in 0..m.positions.len() {
        let mut key = Vec::new();
        macro_rules! bits {
            ($v:ident, $($c:ident),+) => {
                if let Some(v) = m.$v.get(i) { $(key.push(v.$c.to_bits());)+ }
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

/// Average cache misses per triangle for a least-recently-used vertex cache.
pub fn compute_acmr(indices: &[u32], size: usize) -> f32 {
    if indices.is_empty() {
        return 0.0;
    }
    let mut cache = Vec::new();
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

/// Traverse neighbouring triangles, retaining the result only if it reduces cache misses.
pub fn optimize_vertex_cache(m: &mut MeshData) {
    if !valid(m) {
        return;
    }
    let mut incident = vec![Vec::new(); m.positions.len()];
    for (i, &v) in m.indices.iter().enumerate() {
        incident[v as usize].push(i / 3);
    }
    let mut used = vec![false; m.indices.len() / 3];
    let mut out = Vec::with_capacity(m.indices.len());
    let mut stack = Vec::new();
    for start in 0..used.len() {
        stack.push(start);
        while let Some(i) = stack.pop() {
            if used[i] {
                continue;
            }
            used[i] = true;
            let tri = &m.indices[i * 3..i * 3 + 3];
            out.extend_from_slice(tri);
            for &v in tri {
                stack.append(&mut incident[v as usize]);
            }
        }
    }
    if compute_acmr(&out, 32) < compute_acmr(&m.indices, 32) {
        m.indices = out;
    }
}

/// Positions use three unsigned 16-bit coordinates relative to the mesh bounds.
pub struct QuantizedMesh {
    origin: Vec3,
    step: Vec3,
    points: Vec<[u16; 3]>,
    channels: MeshData,
}

pub fn quantize_mesh(m: &MeshData) -> QuantizedMesh {
    let mut origin = m.positions.first().copied().unwrap_or(Vec3::ZERO);
    let mut end = origin;
    for &p in &m.positions {
        origin = origin.min(p);
        end = end.max(p);
    }
    let step = (end - origin) / 65535.0;
    let q = |x: f32, s: f32| if s > 0.0 { (x / s).round() as u16 } else { 0 };
    let points = m
        .positions
        .iter()
        .map(|&p| {
            let d = p - origin;
            [q(d.x, step.x), q(d.y, step.y), q(d.z, step.z)]
        })
        .collect();
    let mut channels = m.clone();
    channels.positions = Vec::new();
    QuantizedMesh {
        origin,
        step,
        points,
        channels,
    }
}

impl QuantizedMesh {
    pub fn dequantize(&self) -> MeshData {
        let mut m = self.channels.clone();
        m.positions = self
            .points
            .iter()
            .map(|p| self.origin + self.step * Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32))
            .collect();
        m
    }
}
