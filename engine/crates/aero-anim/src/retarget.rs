//! Skeleton retargeting across different bone names and proportions using bind-pose deltas.
use crate::skeleton::{Pose, Skeleton, NO_PARENT};
use aero_math::{Affine, Quat};

/// Joint mapping entry pairing one source joint with one destination joint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JointPair {
    pub src: usize,
    pub dst: usize,
    /// When true, scales local translation by `height_scale` (used for pelvis/root motion).
    pub scale_translation: bool,
}

/// Precomputed retargeting map transferring poses from a source skeleton to a target skeleton.
#[derive(Clone, Debug)]
pub struct RetargetMap {
    pub pairs: Vec<JointPair>,
    pub height_scale: f32,
}

impl RetargetMap {
    /// Builds a map from explicit `(src_name, dst_name)` pairs plus pelvis root names.
    pub fn from_names(
        src: &Skeleton,
        dst: &Skeleton,
        name_map: &[(&str, &str)],
        src_root: &str,
        dst_root: &str,
    ) -> Self {
        let mut pairs = Vec::new();
        for &(sn, dn) in name_map {
            if let (Some(si), Some(di)) = (src.find_joint(sn), dst.find_joint(dn)) {
                pairs.push(JointPair {
                    src: si as usize,
                    dst: di as usize,
                    scale_translation: sn == src_root || dn == dst_root,
                });
            }
        }
        // Sort by destination index so parent transforms are ready before children.
        pairs.sort_by_key(|p| p.dst);
        let h_src = src.find_joint(src_root).map_or(1.0, |i| src.bind_model[i as usize].position.y.abs());
        let h_dst = dst.find_joint(dst_root).map_or(1.0, |i| dst.bind_model[i as usize].position.y.abs());
        let height_scale = if h_src > 1e-4 { (h_dst / h_src).clamp(0.05, 20.0) } else { 1.0 };
        Self { pairs, height_scale }
    }

    /// Automatically matches joints sharing identical names (case-sensitive).
    pub fn auto_match(src: &Skeleton, dst: &Skeleton) -> Self {
        let mut pairs = Vec::new();
        for (di, dname) in dst.names.iter().enumerate() {
            if let Some(si) = src.find_joint(dname) {
                pairs.push(JointPair {
                    src: si as usize,
                    dst: di,
                    scale_translation: dst.parents[di] == NO_PARENT,
                });
            }
        }
        pairs.sort_by_key(|p| p.dst);
        let h_src = src.bind_model.first().map_or(1.0, |b| b.position.y.abs());
        let h_dst = dst.bind_model.first().map_or(1.0, |b| b.position.y.abs());
        let height_scale = if h_src > 1e-4 && h_dst > 1e-4 { (h_dst / h_src).clamp(0.05, 20.0) } else { 1.0 };
        Self { pairs, height_scale }
    }

    /// Retargets `src_pose` onto `dst_pose`, preserving model-space rotation deltas relative to bind.
    pub fn retarget(
        &self,
        src: &Skeleton,
        dst: &Skeleton,
        src_pose: &Pose,
        dst_pose: &mut Pose,
        src_model_scratch: &mut [Affine],
        dst_model_scratch: &mut [Affine],
    ) {
        dst_pose.reset_from(&dst.rest_soa);
        src.compute_model(src_pose, src_model_scratch);
        dst.compute_model(dst_pose, dst_model_scratch);
        for pair in &self.pairs {
            let (si, di) = (pair.src, pair.dst);
            if si >= src.joint_count() || di >= dst.joint_count() { continue; }
            // Model-space delta rotation transfers cleanly even when local joint axes differ.
            let delta_m = (src_model_scratch[si].rotation * src.bind_model[si].rotation.conjugate()).normalize();
            let want_model_q = (delta_m * dst.bind_model[di].rotation).normalize();
            let parent = dst.parents[di];
            let local_q = if parent == NO_PARENT {
                want_model_q
            } else {
                (dst_model_scratch[parent as usize].rotation.conjugate() * want_model_q).normalize()
            };
            dst_pose.rx[di] = local_q.x;
            dst_pose.ry[di] = local_q.y;
            dst_pose.rz[di] = local_q.z;
            dst_pose.rw[di] = local_q.w;
            if pair.scale_translation {
                let s_disp = src_pose.joint(si).position - src.bind_local[si].position;
                let dp = dst.bind_local[di].position + s_disp * self.height_scale;
                dst_pose.px[di] = dp.x;
                dst_pose.py[di] = dp.y;
                dst_pose.pz[di] = dp.z;
            }
            dst.compute_model(dst_pose, dst_model_scratch);
        }
        // Keep unused import check clean when Quat is referenced via struct paths.
        let _ = Quat::IDENTITY;
    }
}
