//! Distance-to-bone skin weighting with surface Laplacian smoothing and part tagging.
use crate::mesh::ShapeMesh;
use aero_math::{Vec2, Vec3, Vec4};

/// Bone segment `(bone_id, a, b, falloff_scale)` used for automatic distance-based skinning.
#[derive(Clone, Copy, Debug)]
pub struct BoneSeg {
    pub bone: u16,
    pub a: Vec3,
    pub b: Vec3,
    /// Smaller values tighten influence around this bone.
    pub scale: f32,
}

/// Complete procedural skinned body ready to convert into `aero_cluster::Shape`.
#[derive(Clone, Debug)]
pub struct SkinnedBody {
    pub mesh: ShapeMesh,
    /// Linear RGBA per vertex (vertex albedo + baked crease AO).
    pub colors: Vec<Vec4>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<Vec4>,
    pub bone_count: u16,
    /// Material region tag per vertex for fast color re-tinting across crowd variants.
    pub region_tags: Vec<u8>,
    /// Baked AO factor per vertex (`0.55..=1.0`).
    pub ao: Vec<f32>,
    /// Per-triangle material part id (`PMAT_*`) for multi-material textured rendering. Empty => single material 0.
    pub part_ids: Vec<u32>,
}

/// Distance from `p` to segment `[a, b]`.
#[inline]
pub fn dist_to_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ba = b - a;
    let denom = ba.dot(ba);
    let t = if denom > 1e-10 { ((p - a).dot(ba) / denom).clamp(0.0, 1.0) } else { 0.0 };
    (p - (a + ba * t)).length()
}

/// Assigns up to 4 strongest bone weights per vertex using inverse power distance to bone segments.
pub fn compute_bone_weights(
    positions: &[Vec3],
    segs: &[BoneSeg],
    sharpness: f32,
    out_joints: &mut Vec<[u16; 4]>,
    out_weights: &mut Vec<Vec4>,
) {
    let n = positions.len();
    out_joints.clear();
    out_weights.clear();
    out_joints.reserve(n);
    out_weights.reserve(n);
    for &p in positions {
        let mut best_j = [0u16; 4];
        let mut best_w = [0.0f32; 4];
        for seg in segs {
            let d = dist_to_segment(p, seg.a, seg.b) / seg.scale.max(0.05) + 0.015;
            let mut w = 1.0 / (d * d);
            if sharpness > 2.5 {
                w = w * w;
            } else if sharpness > 1.5 {
                w *= 1.0 / d;
            }
            if w > best_w[3] {
                let mut pos = 3;
                while pos > 0 && w > best_w[pos - 1] {
                    best_w[pos] = best_w[pos - 1];
                    best_j[pos] = best_j[pos - 1];
                    pos -= 1;
                }
                best_w[pos] = w;
                best_j[pos] = seg.bone;
            }
        }
        let sum = best_w[0] + best_w[1] + best_w[2] + best_w[3];
        if sum > 1e-8 {
            let inv = 1.0 / sum;
            out_weights.push(Vec4::new(best_w[0] * inv, best_w[1] * inv, best_w[2] * inv, best_w[3] * inv));
        } else {
            out_weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
        }
        out_joints.push(best_j);
    }
}

/// Smooths skin weights over surface triangle edges while leaving `locked[i] == true` vertices fixed.
pub fn smooth_weights_surface(
    indices: &[u32],
    joints: &mut [[u16; 4]],
    weights: &mut [Vec4],
    locked: &[bool],
    bone_count: usize,
    iters: usize,
    factor: f32,
) {
    let n = joints.len();
    if n == 0 || iters == 0 || bone_count == 0 {
        return;
    }
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
    for t in 0..(indices.len() / 3) {
        let tri = [indices[t * 3], indices[t * 3 + 1], indices[t * 3 + 2]];
        for k in 0..3 {
            let (a, b) = (tri[k] as usize, tri[(k + 1) % 3]);
            adj[a].push(b);
            adj[b as usize].push(tri[k]);
        }
    }
    let mut dense = vec![0.0f32; bone_count];
    let mut cur_j = joints.to_vec();
    let mut cur_w = weights.to_vec();
    let alpha = factor.clamp(0.0, 0.8);
    let keep = 1.0 - alpha;

    for _ in 0..iters {
        for i in 0..n {
            if locked.get(i).map(|x| *x).unwrap_or(false) {
                cur_j[i] = joints[i];
                cur_w[i] = weights[i];
                continue;
            }
            let list = &adj[i];
            if list.is_empty() {
                cur_j[i] = joints[i];
                cur_w[i] = weights[i];
                continue;
            }
            for v in &mut dense {
                *v = 0.0;
            }
            let self_j = joints[i];
            let self_w = weights[i];
            let sw = [self_w.x, self_w.y, self_w.z, self_w.w];
            for k in 0..4 {
                let bi = self_j[k] as usize;
                if bi < bone_count {
                    dense[bi] += sw[k] * keep;
                }
            }
            let nb_scale = alpha / list.len() as f32;
            for &nb in list {
                let nj = joints[nb as usize];
                let nw = weights[nb as usize];
                let arr = [nw.x, nw.y, nw.z, nw.w];
                for k in 0..4 {
                    let bi = nj[k] as usize;
                    if bi < bone_count {
                        dense[bi] += arr[k] * nb_scale;
                    }
                }
            }
            let mut bj = [0u16; 4];
            let mut bw = [0.0f32; 4];
            for (bi, &val) in dense.iter().enumerate() {
                if val > bw[3] {
                    let mut p = 3;
                    while p > 0 && val > bw[p - 1] {
                        bw[p] = bw[p - 1];
                        bj[p] = bj[p - 1];
                        p -= 1;
                    }
                    bw[p] = val;
                    bj[p] = bi as u16;
                }
            }
            let sum = bw[0] + bw[1] + bw[2] + bw[3];
            cur_j[i] = bj;
            cur_w[i] = if sum > 1e-8 {
                let inv = 1.0 / sum;
                Vec4::new(bw[0] * inv, bw[1] * inv, bw[2] * inv, bw[3] * inv)
            } else {
                self_w
            };
        }
        joints.copy_from_slice(&cur_j);
        weights.copy_from_slice(&cur_w);
    }
}

/// Appends a rigid bone-attached sphere or capsule sub-part (used for eyes, eyelids, fingers, shoes).
pub fn append_rigid_part(
    body: &mut SkinnedBody,
    mut mesh: ShapeMesh,
    bone: u16,
    region: u8,
    color: Vec3,
    ao_val: f32,
) {
    let base_v = body.mesh.positions.len();
    if mesh.uvs.len() != mesh.positions.len() {
        mesh.uvs.resize(mesh.positions.len(), Vec2::ZERO);
    }
    if mesh.tangents.len() != mesh.positions.len() {
        mesh.tangents.resize(mesh.positions.len(), Vec4::new(1.0, 0.0, 0.0, 1.0));
    }
    body.mesh.merge(&mesh);
    let added = body.mesh.positions.len() - base_v;
    let c = Vec4::new(color.x * ao_val, color.y * ao_val, color.z * ao_val, 1.0);
    body.colors.resize(base_v + added, c);
    body.joints.resize(base_v + added, [bone, 0, 0, 0]);
    body.weights.resize(base_v + added, Vec4::new(1.0, 0.0, 0.0, 0.0));
    body.region_tags.resize(base_v + added, region);
    body.ao.resize(base_v + added, ao_val);
    if !body.part_ids.is_empty() || region == crate::people::human_details::PMAT_EYE || region == crate::people::human_details::PMAT_HEAD {
        let added_tris = mesh.indices.len() / 3;
        body.part_ids.resize(body.part_ids.len() + added_tris, region as u32);
    }
}
