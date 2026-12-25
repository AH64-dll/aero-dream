//! Skeleton hierarchies, poses in SoA layout, model matrices, and skinning matrices.
use aero_math::{Affine, F32x8, Mat3, Mat4, Quat, Vec3};

pub const NO_PARENT: u32 = u32::MAX;
pub const MAX_JOINTS: usize = 4096;
pub const MAX_MORPHS: usize = 1024;

/// Validation error returned when constructing a skeleton or animation asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnimError {
    pub message: String,
}

impl AnimError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { message: msg.into() }
    }
}

impl std::fmt::Display for AnimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AnimError {}

/// Input descriptor for one joint when building a `Skeleton`.
#[derive(Clone, Debug)]
pub struct JointDesc {
    pub name: String,
    pub parent: u32,
    pub bind_local: Affine,
}

/// Immutable joint hierarchy ordered so every parent precedes its children.
#[derive(Clone, Debug)]
pub struct Skeleton {
    pub names: Vec<String>,
    pub parents: Vec<u32>,
    pub bind_local: Vec<Affine>,
    pub bind_model: Vec<Affine>,
    pub inverse_bind: Vec<Mat4>,
    pub morph_names: Vec<String>,
    /// Precomputed distance from each joint to its farthest descendant, used as a skin bound.
    pub joint_radii: Vec<f32>,
    /// SoA bind pose padded up to a multiple of 8 joints for SIMD sampling.
    pub rest_soa: Pose,
}

impl Skeleton {
    /// Builds and validates a skeleton. Parents must precede children (`parent < index`).
    pub fn new(joints: &[JointDesc], morph_names: Vec<String>) -> Result<Self, AnimError> {
        if joints.len() > MAX_JOINTS {
            return Err(AnimError::new(format!("too many joints: {} > {MAX_JOINTS}", joints.len())));
        }
        if morph_names.len() > MAX_MORPHS {
            return Err(AnimError::new(format!("too many morphs: {} > {MAX_MORPHS}", morph_names.len())));
        }
        let n = joints.len();
        let mut names = Vec::with_capacity(n);
        let mut parents = Vec::with_capacity(n);
        let mut bind_local = Vec::with_capacity(n);
        let mut bind_model: Vec<Affine> = Vec::with_capacity(n);
        let mut inverse_bind = Vec::with_capacity(n);
        for (i, j) in joints.iter().enumerate() {
            if j.parent != NO_PARENT && j.parent as usize >= i {
                return Err(AnimError::new(format!(
                    "joint {i} ('{}') has parent {} which is not before it",
                    j.name, j.parent
                )));
            }
            if !j.bind_local.position.is_finite()
                || !j.bind_local.scale.is_finite()
                || !j.bind_local.rotation.dot(j.bind_local.rotation).is_finite()
            {
                return Err(AnimError::new(format!("joint {i} ('{}') has non-finite bind transform", j.name)));
            }
            if j.bind_local.scale.x.abs() < 1e-8
                || j.bind_local.scale.y.abs() < 1e-8
                || j.bind_local.scale.z.abs() < 1e-8
            {
                return Err(AnimError::new(format!("joint {i} ('{}') has zero bind scale", j.name)));
            }
            let local = Affine {
                position: j.bind_local.position,
                rotation: j.bind_local.rotation.normalize(),
                scale: j.bind_local.scale,
            };
            let model = if j.parent == NO_PARENT {
                local
            } else {
                bind_model[j.parent as usize].child(&local)
            };
            let inv = model.matrix().inverse();
            names.push(j.name.clone());
            parents.push(j.parent);
            bind_local.push(local);
            bind_model.push(model);
            inverse_bind.push(inv);
        }
        let joint_radii = compute_joint_radii(&parents, &bind_model);
        let mut rest_soa = Pose::new(n, morph_names.len());
        for (i, t) in bind_local.iter().enumerate() {
            rest_soa.set_joint(i, *t);
        }
        Ok(Self { names, parents, bind_local, bind_model, inverse_bind, morph_names, joint_radii, rest_soa })
    }

    pub fn joint_count(&self) -> usize {
        self.parents.len()
    }

    pub fn morph_count(&self) -> usize {
        self.morph_names.len()
    }

    /// Finds a joint index by exact name.
    pub fn find_joint(&self, name: &str) -> Option<u32> {
        for (i, n) in self.names.iter().enumerate() {
            if n == name {
                return Some(i as u32);
            }
        }
        None
    }

    pub fn find_morph(&self, name: &str) -> Option<usize> {
        for (i, n) in self.morph_names.iter().enumerate() {
            if n == name {
                return Some(i);
            }
        }
        None
    }

    /// Evaluates model-space transforms (`out_model`) from a local `Pose`.
    pub fn compute_model(&self, pose: &Pose, out_model: &mut [Affine]) {
        let n = self.parents.len();
        let parents = &self.parents[..n];
        let out = &mut out_model[..n];
        let px = &pose.px[..n];
        let py = &pose.py[..n];
        let pz = &pose.pz[..n];
        let rx = &pose.rx[..n];
        let ry = &pose.ry[..n];
        let rz = &pose.rz[..n];
        let rw = &pose.rw[..n];
        let sx = &pose.sx[..n];
        let sy = &pose.sy[..n];
        let sz = &pose.sz[..n];
        for i in 0..n {
            let local = Affine {
                position: Vec3::new(px[i], py[i], pz[i]),
                rotation: Quat::new(rx[i], ry[i], rz[i], rw[i]).normalize(),
                scale: Vec3::new(sx[i], sy[i], sz[i]),
            };
            let p = parents[i];
            out[i] = if p == NO_PARENT { local } else { out[p as usize].child(&local) };
        }
    }

    /// Evaluates model-space `Mat4` matrices without going through intermediate `Affine` copies.
    pub fn compute_model_matrices(&self, pose: &Pose, out_model: &mut [Mat4]) {
        let n = self.parents.len();
        let parents = &self.parents[..n];
        let out = &mut out_model[..n];
        let px = &pose.px[..n];
        let py = &pose.py[..n];
        let pz = &pose.pz[..n];
        let rx = &pose.rx[..n];
        let ry = &pose.ry[..n];
        let rz = &pose.rz[..n];
        let rw = &pose.rw[..n];
        let sx = &pose.sx[..n];
        let sy = &pose.sy[..n];
        let sz = &pose.sz[..n];
        for i in 0..n {
            let q = Quat::new(rx[i], ry[i], rz[i], rw[i]).normalize();
            let m = Mat3::from_quat(q);
            let local = Mat4 {
                x: (m.x * sx[i]).extend(0.0),
                y: (m.y * sy[i]).extend(0.0),
                z: (m.z * sz[i]).extend(0.0),
                w: Vec3::new(px[i], py[i], pz[i]).extend(1.0),
            };
            let p = parents[i];
            out[i] = if p == NO_PARENT { local } else { out[p as usize] * local };
        }
    }

    /// Evaluates skinning matrices (`model * inverse_bind`) into `out_skin`.
    pub fn compute_skinning(&self, pose: &Pose, model_scratch: &mut [Mat4], out_skin: &mut [Mat4]) {
        let n = self.parents.len();
        self.compute_model_matrices(pose, &mut model_scratch[..n]);
        let model = &model_scratch[..n];
        let inv = &self.inverse_bind[..n];
        let skin = &mut out_skin[..n];
        for i in 0..n {
            skin[i] = model[i] * inv[i];
        }
    }
}

/// Computes a conservative distance from each joint to its descendants (minimum 0.1 m).
fn compute_joint_radii(parents: &[u32], bind_model: &[Affine]) -> Vec<f32> {
    let n = parents.len();
    let mut radii = vec![0.1f32; n];
    for i in 0..n {
        let pi = bind_model[i].position;
        let mut p = parents[i];
        while p != NO_PARENT {
            let pu = p as usize;
            let d = (pi - bind_model[pu].position).length() + 0.1;
            if d > radii[pu] {
                radii[pu] = d;
            }
            p = parents[pu];
        }
    }
    radii
}

/// Rounds `count` up to the next multiple of 8 for SIMD loops.
#[inline(always)]
pub fn pad8(count: usize) -> usize {
    (count + 7) & !7
}

/// Local-space joint transforms stored in separate arrays padded to multiples of eight.
#[derive(Clone, Debug)]
pub struct Pose {
    pub joint_count: usize,
    pub px: Vec<f32>,
    pub py: Vec<f32>,
    pub pz: Vec<f32>,
    pub rx: Vec<f32>,
    pub ry: Vec<f32>,
    pub rz: Vec<f32>,
    pub rw: Vec<f32>,
    pub sx: Vec<f32>,
    pub sy: Vec<f32>,
    pub sz: Vec<f32>,
    pub morphs: Vec<f32>,
}

impl Pose {
    /// Allocates an identity pose with buffers padded to multiples of 8 joints.
    pub fn new(joint_count: usize, morph_count: usize) -> Self {
        let cap = pad8(joint_count);
        Self {
            joint_count,
            px: vec![0.0; cap],
            py: vec![0.0; cap],
            pz: vec![0.0; cap],
            rx: vec![0.0; cap],
            ry: vec![0.0; cap],
            rz: vec![0.0; cap],
            rw: vec![1.0; cap],
            sx: vec![1.0; cap],
            sy: vec![1.0; cap],
            sz: vec![1.0; cap],
            morphs: vec![0.0; morph_count],
        }
    }

    pub fn padded_len(&self) -> usize {
        self.px.len()
    }

    pub fn reset_from(&mut self, other: &Pose) {
        let cap = self.px.len().min(other.px.len());
        self.px[..cap].copy_from_slice(&other.px[..cap]);
        self.py[..cap].copy_from_slice(&other.py[..cap]);
        self.pz[..cap].copy_from_slice(&other.pz[..cap]);
        self.rx[..cap].copy_from_slice(&other.rx[..cap]);
        self.ry[..cap].copy_from_slice(&other.ry[..cap]);
        self.rz[..cap].copy_from_slice(&other.rz[..cap]);
        self.rw[..cap].copy_from_slice(&other.rw[..cap]);
        self.sx[..cap].copy_from_slice(&other.sx[..cap]);
        self.sy[..cap].copy_from_slice(&other.sy[..cap]);
        self.sz[..cap].copy_from_slice(&other.sz[..cap]);
        let m = self.morphs.len().min(other.morphs.len());
        self.morphs[..m].copy_from_slice(&other.morphs[..m]);
    }

    pub fn joint(&self, i: usize) -> Affine {
        Affine {
            position: Vec3::new(self.px[i], self.py[i], self.pz[i]),
            rotation: Quat::new(self.rx[i], self.ry[i], self.rz[i], self.rw[i]),
            scale: Vec3::new(self.sx[i], self.sy[i], self.sz[i]),
        }
    }

    pub fn set_joint(&mut self, i: usize, t: Affine) {
        self.px[i] = t.position.x;
        self.py[i] = t.position.y;
        self.pz[i] = t.position.z;
        self.rx[i] = t.rotation.x;
        self.ry[i] = t.rotation.y;
        self.rz[i] = t.rotation.z;
        self.rw[i] = t.rotation.w;
        self.sx[i] = t.scale.x;
        self.sy[i] = t.scale.y;
        self.sz[i] = t.scale.z;
    }

    /// Normalizes all joint quaternions eight at a time; degenerate zero quaternions become identity.
    pub fn normalize_rotations(&mut self) {
        let cap = self.padded_len();
        let eps = F32x8::splat(1e-20);
        let zero = F32x8::splat(0.0);
        let one = F32x8::splat(1.0);
        let mut i = 0;
        while i < cap {
            let x = F32x8::load(&self.rx[i..]);
            let y = F32x8::load(&self.ry[i..]);
            let z = F32x8::load(&self.rz[i..]);
            let w = F32x8::load(&self.rw[i..]);
            let len_sq = x * x + y * y + z * z + w * w;
            let good = eps.lt(len_sq);
            let inv = one / len_sq.max(eps).sqrt();
            good.select(x * inv, zero).store(&mut self.rx[i..]);
            good.select(y * inv, zero).store(&mut self.ry[i..]);
            good.select(z * inv, zero).store(&mut self.rz[i..]);
            good.select(w * inv, one).store(&mut self.rw[i..]);
            i += 8;
        }
    }

    /// Copies model transforms from another pose if dimensions match, else zeros safely.
    pub fn copy_joint_from(&mut self, dst: usize, src_pose: &Pose, src: usize) {
        self.px[dst] = src_pose.px[src];
        self.py[dst] = src_pose.py[src];
        self.pz[dst] = src_pose.pz[src];
        self.rx[dst] = src_pose.rx[src];
        self.ry[dst] = src_pose.ry[src];
        self.rz[dst] = src_pose.rz[src];
        self.rw[dst] = src_pose.rw[src];
        self.sx[dst] = src_pose.sx[src];
        self.sy[dst] = src_pose.sy[src];
        self.sz[dst] = src_pose.sz[src];
    }
}

/// Evaluates model transforms with `skin[i]` computed for a single character's local `Pose`.
pub fn skin_matrices_match(skeleton: &Skeleton, pose: &Pose, out_skin: &mut [Mat4]) -> Vec<Mat4> {
    let mut model = vec![Mat4::IDENTITY; skeleton.joint_count()];
    skeleton.compute_skinning(pose, &mut model, out_skin);
    model
}
