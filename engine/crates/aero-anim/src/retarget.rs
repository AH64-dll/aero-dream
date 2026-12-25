//! Transfer model-space rotation deltas while retaining the destination bone lengths.
use crate::{Pose, Skeleton};
use aero_math::Affine;

#[derive(Clone, Copy, Debug)]
pub struct JointPair {
    pub source: usize,
    pub target: usize,
}
pub struct RetargetMap {
    pub height_scale: f32,
    pairs: Vec<JointPair>,
    hips: Option<JointPair>,
}
impl RetargetMap {
    /// Resolve names once. An unmapped joint retains its local bind transform.
    pub fn from_names(src: &Skeleton, dst: &Skeleton, names: &[(&str, &str)], a: &str, b: &str) -> Self {
        let pair = |a: &str, b: &str| {
            Some(JointPair {
                source: src.names.iter().position(|s| s == a)?,
                target: dst.names.iter().position(|s| s == b)?,
            })
        };
        let hips = pair(a, b);
        let height_scale = hips.map_or(1., |p| {
            let h = src.bind_model[p.source].position.y;
            if h.abs() < 1e-6 {
                1.
            } else {
                (dst.bind_model[p.target].position.y / h).abs()
            }
        });
        let mut pairs: Vec<_> = names.iter().filter_map(|&(a, b)| pair(a, b)).collect();
        if let Some(p) = hips {
            pairs.insert(0, p);
        }
        pairs.sort_by_key(|p| p.target);
        pairs.dedup_by_key(|p| p.target);
        Self {
            height_scale,
            pairs,
            hips,
        }
    }
    pub fn retarget(
        &self,
        src: &Skeleton,
        dst: &Skeleton,
        input: &Pose,
        out: &mut Pose,
        sm: &mut [Affine],
        dm: &mut [Affine],
    ) {
        if sm.len() < src.joint_count()
            || dm.len() < dst.joint_count()
            || input.joint_count < src.joint_count()
            || out.joint_count < dst.joint_count()
        {
            return;
        }
        src.compute_model(input, sm);
        out.reset_from(&dst.rest_soa);
        let mut pairs = self.pairs.iter().peekable();
        for i in 0..dst.joint_count() {
            let parent = dst.parents[i] as usize;
            let base = if parent < i { dm[parent] } else { Affine::IDENTITY };
            let mut local = dst.bind_local[i];
            if let Some(p) = pairs.next_if(|p| p.target == i) {
                let j = p.source;
                if j >= src.joint_count() {
                    return;
                }
                let delta = sm[j].rotation * src.bind_model[j].rotation.conjugate();
                local.rotation = (base.rotation.conjugate() * delta * dst.bind_model[i].rotation).normalize();
                if matches!(self.hips, Some(h) if h.target == i) {
                    let shift = (sm[j].position - src.bind_model[j].position) * self.height_scale;
                    local.position = base.inverse_point(dst.bind_model[i].position + shift);
                }
            }
            out.set_joint(i, local);
            dm[i] = base.child(&local);
        }
    }
}
