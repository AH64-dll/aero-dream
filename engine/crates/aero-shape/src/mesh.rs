//! Procedural geometry mesh container, topology checks (Euler, manifold, volume), normals/tangents/UVs.
use aero_math::{Affine, Vec2, Vec3, Vec4};
use std::collections::BTreeMap;

/// Indexed triangle mesh carrying positions, normals, tangents (`w` = handedness), and UVs.
#[derive(Clone, Debug, Default)]
pub struct ShapeMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub tangents: Vec<Vec4>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    /// How bright each corner is, or nothing where all are 1.
    pub shades: Vec<f32>,
}

/// To which flat side each triangle belongs, and how large that is.
fn flat_faces(corners: &[u32], normals: &[Vec3]) -> (Vec<usize>, Vec<f32>) {
    let mut whole: Vec<usize> = (0..normals.len()).collect();
    fn first(whole: &mut [usize], mut t: usize) -> usize {
        while whole[t] != t {
            whole[t] = whole[whole[t]];
            t = whole[t];
        }
        t
    }
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in 0..normals.len() {
        for k in 0..3 {
            let (a, b) = (corners[t * 3 + k], corners[t * 3 + (k + 1) % 3]);
            let Some(other) = edges.insert((a.min(b), a.max(b)), t) else { continue };
            if normals[t].normalize_or(Vec3::Y).dot(normals[other].normalize_or(Vec3::Y)) > 0.99999 {
                let (x, y) = (first(&mut whole, t), first(&mut whole, other));
                whole[x.max(y)] = x.min(y);
            }
        }
    }
    let mut area = vec![0.0; normals.len()];
    for t in 0..normals.len() {
        whole[t] = first(&mut whole, t);
        area[whole[t]] += normals[t].length();
    }
    (whole, area)
}

impl ShapeMesh {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Appends `other` into `self`, offsetting indices.
    pub fn merge(&mut self, other: &ShapeMesh) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.tangents.extend_from_slice(&other.tangents);
        self.uvs.extend_from_slice(&other.uvs);
        if !self.shades.is_empty() || !other.shades.is_empty() {
            self.shades.resize(base as usize, 1.0);
            self.shades.extend_from_slice(&other.shades);
            self.shades.resize(self.positions.len(), 1.0);
        }
        for &i in &other.indices {
            self.indices.push(base + i);
        }
    }

    /// Adds only some triangles of another one, with only the corners that they need.
    pub fn add_triangles(&mut self, other: &ShapeMesh, triangles: std::ops::Range<usize>) {
        let mut new = vec![u32::MAX; other.positions.len()];
        for &i in &other.indices[triangles.start * 3..triangles.end * 3] {
            let at = i as usize;
            if new[at] == u32::MAX {
                new[at] = self.positions.len() as u32;
                self.positions.push(other.positions[at]);
                self.normals.push(other.normals[at]);
                self.tangents.push(other.tangents[at]);
                self.uvs.push(other.uvs[at]);
                if let Some(shade) = other.shades.get(at) {
                    self.shades.resize(self.positions.len() - 1, 1.0);
                    self.shades.push(*shade);
                }
            }
            self.indices.push(new[at]);
        }
    }

    pub fn transform(&mut self, aff: &Affine) {
        for p in &mut self.positions {
            *p = aff.point(*p);
        }
        self.recompute_normals();
        self.recompute_tangents();
    }

    /// Signed volume via tetrahedron summation (`> 0` for outward CCW winding).
    pub fn signed_volume(&self) -> f64 {
        let mut vol = 0.0f64;
        let tris = self.indices.len() / 3;
        for t in 0..tris {
            let p0 = self.positions[self.indices[t * 3] as usize];
            let p1 = self.positions[self.indices[t * 3 + 1] as usize];
            let p2 = self.positions[self.indices[t * 3 + 2] as usize];
            let (ax, ay, az) = (p0.x as f64, p0.y as f64, p0.z as f64);
            let (bx, by, bz) = (p1.x as f64, p1.y as f64, p1.z as f64);
            let (cx, cy, cz) = (p2.x as f64, p2.y as f64, p2.z as f64);
            vol += (ax * (by * cz - bz * cy) + ay * (bz * cx - bx * cz) + az * (bx * cy - by * cx)) / 6.0;
        }
        vol
    }

    /// Quantized vertex map ignoring UV/normal seams for exact topological checks.
    fn welded_indices(&self, eps: f32) -> (usize, Vec<u32>) {
        let inv = 1.0 / eps.max(1e-6);
        let mut map: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
        let mut remap = Vec::with_capacity(self.positions.len());
        let mut next = 0u32;
        for &p in &self.positions {
            let key = (
                (p.x * inv).round() as i64,
                (p.y * inv).round() as i64,
                (p.z * inv).round() as i64,
            );
            let id = *map.entry(key).or_insert_with(|| {
                let c = next;
                next += 1;
                c
            });
            remap.push(id);
        }
        let idx = self.indices.iter().map(|&i| remap[i as usize]).collect();
        (next as usize, idx)
    }

    /// Computes Euler characteristic `V - E + F` on position-welded closed topology.
    pub fn euler_characteristic(&self) -> i32 {
        let (v_count, idx) = self.welded_indices(1e-4);
        let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let f_count = idx.len() / 3;
        for t in 0..f_count {
            let tri = [idx[t * 3], idx[t * 3 + 1], idx[t * 3 + 2]];
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                let key = if a < b { (a, b) } else { (b, a) };
                *edges.entry(key).or_insert(0) += 1;
            }
        }
        v_count as i32 - edges.len() as i32 + f_count as i32
    }

    /// Returns true iff every undirected edge is shared by exactly 2 oppositely oriented triangles.
    pub fn is_closed_manifold(&self) -> bool {
        if self.indices.is_empty() || self.indices.len() % 3 != 0 { return false; }
        let (_, idx) = self.welded_indices(1e-4);
        let mut directed: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let tris = idx.len() / 3;
        for t in 0..tris {
            let tri = [idx[t * 3], idx[t * 3 + 1], idx[t * 3 + 2]];
            if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] { return false; }
            for k in 0..3 {
                let e = (tri[k], tri[(k + 1) % 3]);
                *directed.entry(e).or_insert(0) += 1;
            }
        }
        for (&(a, b), &count) in &directed {
            if count != 1 { return false; }
            if directed.get(&(b, a)).copied() != Some(1) { return false; }
        }
        true
    }

    /// Diagnoses topology defects (`degenerate`, `duplicate`, `boundary/unpaired` edge counts).
    pub fn manifold_report(&self) -> String {
        if self.indices.is_empty() || self.indices.len() % 3 != 0 {
            return format!("bad index len {}", self.indices.len());
        }
        let (_, idx) = self.welded_indices(1e-4);
        let mut directed: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut degen = 0usize;
        for t in 0..idx.len() / 3 {
            let tri = [idx[t * 3], idx[t * 3 + 1], idx[t * 3 + 2]];
            if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
                degen += 1;
                continue;
            }
            for k in 0..3 {
                *directed.entry((tri[k], tri[(k + 1) % 3])).or_insert(0) += 1;
            }
        }
        let mut dup = 0usize;
        let mut unpaired = 0usize;
        for (&(a, b), &count) in &directed {
            if count != 1 { dup += 1; }
            if directed.get(&(b, a)).copied() != Some(1) { unpaired += 1; }
        }
        format!("tris={}, degen={degen}, dup={dup}, unpaired={unpaired}", idx.len() / 3)
    }

    /// Recomputes area-weighted vertex normals.
    pub fn recompute_normals(&mut self) {
        self.normals.clear();
        self.normals.resize(self.positions.len(), Vec3::ZERO);
        let tris = self.indices.len() / 3;
        for t in 0..tris {
            let (i0, i1, i2) = (
                self.indices[t * 3] as usize,
                self.indices[t * 3 + 1] as usize,
                self.indices[t * 3 + 2] as usize,
            );
            let n = (self.positions[i1] - self.positions[i0]).cross(self.positions[i2] - self.positions[i0]);
            self.normals[i0] += n;
            self.normals[i1] += n;
            self.normals[i2] += n;
        }
        for n in &mut self.normals {
            *n = n.normalize_or(Vec3::Y);
        }
    }

    /// Recomputes normals smoothing adjacent faces only where their angle is within `crease_angle_rad`.
    /// Vertices straddling a sharp crease are split so normals stay crisp while welded topology is intact.
    pub fn recompute_normals_crease(&mut self, crease_angle_rad: f32) {
        let tris = self.indices.len() / 3;
        if tris == 0 {
            self.normals.clear();
            return;
        }
        let cos_thresh = aero_math::cos(crease_angle_rad.clamp(0.0, aero_math::PI));
        let mut face_n = Vec::with_capacity(tris);
        for t in 0..tris {
            let (i0, i1, i2) = (
                self.indices[t * 3] as usize,
                self.indices[t * 3 + 1] as usize,
                self.indices[t * 3 + 2] as usize,
            );
            face_n.push(
                (self.positions[i1] - self.positions[i0]).cross(self.positions[i2] - self.positions[i0]),
            );
        }
        // Build position-welded incident face lists so UV seams don't introduce unwanted hard edges.
        let (v_count, w_idx) = self.welded_indices(1e-4);
        let (whole, area) = flat_faces(&w_idx, &face_n);
        let mut incident: Vec<Vec<usize>> = vec![Vec::new(); v_count];
        for t in 0..tris {
            for k in 0..3 {
                incident[w_idx[t * 3 + k] as usize].push(t);
            }
        }
        let has_uvs = self.uvs.len() == self.positions.len();
        let mut out_pos = Vec::with_capacity(tris * 3);
        let mut out_nrm = Vec::with_capacity(tris * 3);
        let mut out_uv = Vec::with_capacity(tris * 3);
        let mut out_idx = Vec::with_capacity(tris * 3);
        for t in 0..tris {
            let fn_u = face_n[t].normalize_or(Vec3::Y);
            for k in 0..3 {
                let vi = self.indices[t * 3 + k] as usize;
                let wi = w_idx[t * 3 + k] as usize;
                let mut acc = Vec3::ZERO;
                for (nth, &ot) in incident[wi].iter().enumerate() {
                    // A flat side counts once and with all of it, into however many triangles it was cut: so it stays flat
                    // and only the narrow faces beside it bend the light.
                    if incident[wi][..nth].iter().any(|o| whole[*o] == whole[ot]) {
                        continue;
                    }
                    let on_u = face_n[ot].normalize_or(Vec3::Y);
                    if fn_u.dot(on_u) >= cos_thresh - 1e-5 {
                        acc += on_u * area[whole[ot]];
                    }
                }
                let id = out_pos.len() as u32;
                out_pos.push(self.positions[vi]);
                out_nrm.push(acc.normalize_or(fn_u));
                if has_uvs {
                    out_uv.push(self.uvs[vi]);
                } else {
                    out_uv.push(Vec2::ZERO);
                }
                out_idx.push(id);
            }
        }
        self.positions = out_pos;
        self.normals = out_nrm;
        self.uvs = out_uv;
        self.indices = out_idx;
        if !has_uvs {
            self.apply_box_uvs(1.0);
        }
        self.recompute_tangents();
    }

    /// Assigns real-world box-projected UVs (`uv_scale` metres per repeat).
    pub fn apply_box_uvs(&mut self, metres_per_tile: f32) {
        let inv = 1.0 / metres_per_tile.max(0.01);
        self.uvs.clear();
        self.uvs.resize(self.positions.len(), Vec2::ZERO);
        let tris = self.indices.len() / 3;
        for t in 0..tris {
            let (i0, i1, i2) = (
                self.indices[t * 3] as usize,
                self.indices[t * 3 + 1] as usize,
                self.indices[t * 3 + 2] as usize,
            );
            let fn_v = (self.positions[i1] - self.positions[i0])
                .cross(self.positions[i2] - self.positions[i0])
                .abs();
            for i in [i0, i1, i2] {
                let p = self.positions[i];
                self.uvs[i] = if fn_v.x >= fn_v.y && fn_v.x >= fn_v.z {
                    Vec2::new(p.z * inv, p.y * inv)
                } else if fn_v.y >= fn_v.z {
                    Vec2::new(p.x * inv, p.z * inv)
                } else {
                    Vec2::new(p.x * inv, p.y * inv)
                };
            }
        }
    }

    /// Computes Gram-Schmidt orthogonalized vertex tangents with bitangent handedness in `w`.
    pub fn recompute_tangents(&mut self) {
        let n = self.positions.len();
        if self.uvs.len() != n { self.apply_box_uvs(1.0); }
        if self.normals.len() != n { self.recompute_normals(); }
        let mut tan1 = vec![Vec3::ZERO; n];
        let mut tan2 = vec![Vec3::ZERO; n];
        let tris = self.indices.len() / 3;
        for t in 0..tris {
            let (i0, i1, i2) = (
                self.indices[t * 3] as usize,
                self.indices[t * 3 + 1] as usize,
                self.indices[t * 3 + 2] as usize,
            );
            let (v0, v1, v2) = (self.positions[i0], self.positions[i1], self.positions[i2]);
            let (w0, w1, w2) = (self.uvs[i0], self.uvs[i1], self.uvs[i2]);
            let (e1, e2) = (v1 - v0, v2 - v0);
            let (du1, dv1) = (w1.x - w0.x, w1.y - w0.y);
            let (du2, dv2) = (w2.x - w0.x, w2.y - w0.y);
            let denom = du1 * dv2 - du2 * dv1;
            if denom.abs() < 1e-8 { continue; }
            let r = 1.0 / denom;
            let sdir = (e1 * dv2 - e2 * dv1) * r;
            let tdir = (e2 * du1 - e1 * du2) * r;
            for i in [i0, i1, i2] {
                tan1[i] += sdir;
                tan2[i] += tdir;
            }
        }
        self.tangents.clear();
        self.tangents.reserve(n);
        for i in 0..n {
            let nm = self.normals[i].normalize_or(Vec3::Y);
            let t = (tan1[i] - nm * nm.dot(tan1[i])).normalize_or(nm.basis().0);
            let w = if nm.cross(t).dot(tan2[i]) < 0.0 { -1.0 } else { 1.0 };
            self.tangents.push(t.extend(w));
        }
    }

    /// Welds duplicate vertices within `eps` and drops degenerate triangles.
    pub fn weld(&self, eps: f32) -> ShapeMesh {
        let inv = 1.0 / eps.max(1e-6);
        let mut map: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
        let mut pos = Vec::new();
        let mut remap = Vec::with_capacity(self.positions.len());
        for &p in &self.positions {
            let key = ((p.x * inv).round() as i64, (p.y * inv).round() as i64, (p.z * inv).round() as i64);
            let id = *map.entry(key).or_insert_with(|| {
                let c = pos.len() as u32;
                pos.push(p);
                c
            });
            remap.push(id);
        }
        let mut indices = Vec::with_capacity(self.indices.len());
        let tris = self.indices.len() / 3;
        for t in 0..tris {
            let (a, b, c) = (
                remap[self.indices[t * 3] as usize],
                remap[self.indices[t * 3 + 1] as usize],
                remap[self.indices[t * 3 + 2] as usize],
            );
            if a != b && b != c && c != a {
                indices.extend_from_slice(&[a, b, c]);
            }
        }
        let mut m = ShapeMesh {
            positions: pos, normals: Vec::new(), tangents: Vec::new(), uvs: Vec::new(), indices, shades: Vec::new(),
        };
        m.recompute_normals();
        m.apply_box_uvs(1.0);
        m.recompute_tangents();
        m
    }
}
