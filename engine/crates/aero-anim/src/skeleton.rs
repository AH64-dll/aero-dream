//! Parent-first skeleton and reusable poses. The padded lanes always start at identity.
use aero_math::{Affine, Mat4, Quat, Vec3};
use std::collections::BTreeSet;

pub const MAX_JOINTS: usize = 4096;
pub const MAX_MORPHS: usize = 4096;
pub const NO_PARENT: u32 = u32::MAX;
pub const fn pad8(n: usize) -> usize {
    (n / 8 + if n % 8 == 0 { 0 } else { 1 }) * 8
}

#[derive(Clone, Debug)]
pub struct AnimError {
    pub message: String,
}
impl AnimError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}
impl std::fmt::Display for AnimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for AnimError {}

#[derive(Clone, Debug)]
pub struct JointDesc {
    pub name: String,
    pub parent: u32,
    pub bind_local: Affine,
}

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
    /// Allocate once for a validated skeleton, then reuse with reset_from.
    pub fn new(joint_count: usize, morphs: usize) -> Self {
        let n = pad8(joint_count);
        let zero = || vec![0.; n];
        let one = || vec![1.; n];
        Self {
            joint_count,
            px: zero(),
            py: zero(),
            pz: zero(),
            rx: zero(),
            ry: zero(),
            rz: zero(),
            rw: one(),
            sx: one(),
            sy: one(),
            sz: one(),
            morphs: vec![0.; morphs],
        }
    }
    pub fn padded_len(&self) -> usize {
        self.px.len()
    }
    pub fn joint(&self, i: usize) -> Affine {
        Affine {
            position: Vec3::new(self.px[i], self.py[i], self.pz[i]),
            rotation: Quat::new(self.rx[i], self.ry[i], self.rz[i], self.rw[i]),
            scale: Vec3::new(self.sx[i], self.sy[i], self.sz[i]),
        }
    }
    pub fn set_joint(&mut self, i: usize, a: Affine) {
        (self.px[i], self.py[i], self.pz[i]) = (a.position.x, a.position.y, a.position.z);
        (self.rx[i], self.ry[i], self.rz[i], self.rw[i]) =
            (a.rotation.x, a.rotation.y, a.rotation.z, a.rotation.w);
        (self.sx[i], self.sy[i], self.sz[i]) = (a.scale.x, a.scale.y, a.scale.z);
    }
    pub fn copy_joint_from(&mut self, i: usize, other: &Self, j: usize) {
        self.set_joint(i, other.joint(j));
    }
    /// Copy only the shared range when sampling into a smaller result.
    pub fn reset_from(&mut self, other: &Self) {
        let n = self.padded_len().min(other.padded_len());
        macro_rules! copy {
            ($($field:ident),*) => {
                $(self.$field[..n].copy_from_slice(&other.$field[..n]);)*
            };
        }
        copy!(px, py, pz, rx, ry, rz, rw, sx, sy, sz);
        let m = self.morphs.len().min(other.morphs.len());
        self.morphs[..m].copy_from_slice(&other.morphs[..m]);
    }
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    pub names: Vec<String>,
    pub parents: Vec<u32>,
    pub bind_local: Vec<Affine>,
    pub bind_model: Vec<Affine>,
    pub inverse_bind: Vec<Mat4>,
    pub rest_soa: Pose,
    pub joint_radii: Vec<f32>,
    pub morph_names: Vec<String>,
}
impl Skeleton {
    /// Reject cyclic, ambiguous and singular bind poses before computing inverse matrices.
    pub fn new(joints: &[JointDesc], morph_names: Vec<String>) -> Result<Self, AnimError> {
        let n = joints.len();
        if n == 0 || n > MAX_JOINTS || morph_names.len() > MAX_MORPHS {
            return Err(AnimError::new("bad rig size"));
        }
        let mut used = BTreeSet::new();
        if morph_names
            .iter()
            .any(|s| s.is_empty() || !used.insert(s.as_str()))
        {
            return Err(AnimError::new("empty or duplicate morph name"));
        }
        used.clear();
        let mut rest_soa = Pose::new(n, morph_names.len());
        let mut bind_model: Vec<Affine> = Vec::with_capacity(n);
        let mut matrices: Vec<Mat4> = Vec::with_capacity(n);
        let mut inverse_bind = Vec::with_capacity(n);
        for (i, j) in joints.iter().enumerate() {
            let mut a = j.bind_local;
            let q = a.rotation.dot(a.rotation);
            if (j.parent != NO_PARENT && j.parent as usize >= i)
                || j.name.is_empty()
                || !used.insert(&j.name)
                || !a.position.is_finite()
                || !a.scale.is_finite()
                || a.scale.to_array().contains(&0.)
                || !q.is_finite()
                || q < 1e-12
            {
                return Err(AnimError::new(format!("invalid joint {i}: {}", j.name)));
            }
            a.rotation = a.rotation.normalize();
            rest_soa.set_joint(i, a);
            let (global, matrix) = if j.parent == NO_PARENT {
                (a, a.matrix())
            } else {
                let p = j.parent as usize;
                (bind_model[p].child(&a), matrices[p] * a.matrix())
            };
            let inv = matrix.inverse();
            if !inv.to_array().iter().all(|v| v.is_finite()) || inv.w.w == 0.0 {
                return Err(AnimError::new(format!("singular bind at joint {i}")));
            }
            inverse_bind.push(inv);
            matrices.push(matrix);
            bind_model.push(global);
        }
        // Conservative lever arm for rotational compression, including the skin probes.
        let mut joint_radii = vec![0.1f32; n];
        for i in (0..n).rev() {
            let p = joints[i].parent as usize;
            if p < n {
                let length = bind_model[i].position.distance(bind_model[p].position);
                joint_radii[p] = joint_radii[p].max(joint_radii[i] + length);
            }
        }
        Ok(Self {
            names: joints.iter().map(|j| j.name.clone()).collect(),
            parents: joints.iter().map(|j| j.parent).collect(),
            bind_local: (0..n).map(|i| rest_soa.joint(i)).collect(),
            rest_soa,
            bind_model,
            inverse_bind,
            joint_radii,
            morph_names,
        })
    }
    pub fn joint_count(&self) -> usize {
        self.parents.len()
    }
    pub fn morph_count(&self) -> usize {
        self.morph_names.len()
    }
    /// Model transforms for procedural solvers, without shear.
    pub fn compute_model(&self, pose: &Pose, model: &mut [Affine]) {
        for i in 0..self.joint_count().min(pose.joint_count).min(model.len()) {
            let p = self.parents[i];
            let a = pose.joint(i);
            model[i] = if p == NO_PARENT {
                a
            } else {
                model[p as usize].child(&a)
            };
        }
    }
    /// Multiply the full matrices to preserve shear under nonuniform ancestor scales.
    pub fn compute_skinning(&self, pose: &Pose, model: &mut [Mat4], skin: &mut [Mat4]) {
        for i in 0..self
            .joint_count()
            .min(pose.joint_count)
            .min(model.len())
            .min(skin.len())
        {
            let p = self.parents[i];
            let a = pose.joint(i).matrix();
            model[i] = if p == NO_PARENT { a } else { model[p as usize] * a };
            skin[i] = model[i] * self.inverse_bind[i];
        }
    }
}
