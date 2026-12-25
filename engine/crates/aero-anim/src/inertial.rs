//! Decay the outgoing pose's local offsets while the new clip keeps moving.
use crate::Pose;
use aero_math::{exp2, Quat};
#[derive(Clone, Debug)]
pub struct InertialBlender {
    pub half_life: f32,
    offset: Pose,
    remaining: f32,
}
impl InertialBlender {
    pub fn new(joints: usize, morphs: usize, half_life: f32) -> Self {
        Self {
            half_life,
            offset: Pose::new(joints, morphs),
            remaining: 0.0,
        }
    }
    pub fn transition(&mut self, from: &Pose, to: &Pose) {
        self.remaining = 0.;
        if from.joint_count != to.joint_count || self.offset.joint_count != to.joint_count {
            return;
        }
        for i in 0..from.joint_count {
            let (mut a, b) = (from.joint(i), to.joint(i));
            a.position -= b.position;
            a.scale -= b.scale;
            a.rotation = (a.rotation * b.rotation.conjugate()).normalize();
            self.offset.set_joint(i, a);
        }
        self.offset.morphs.fill(0.);
        for ((o, a), b) in self.offset.morphs.iter_mut().zip(&from.morphs).zip(&to.morphs) {
            *o = a - b;
        }
        self.remaining = 1.;
    }
    pub(crate) fn clear(&mut self) {
        self.remaining = 0.;
    }
    /// Supply a fresh sample of the target each tick. A zero step preserves continuity.
    pub fn update_and_apply(&mut self, dt: f32, pose: &mut Pose) {
        if self.remaining < 1e-6 {
            return;
        }
        self.remaining *= exp2(-dt.max(0.) / self.half_life.max(1e-6));
        let w = self.remaining;
        for i in 0..pose.joint_count.min(self.offset.joint_count) {
            let (mut a, d) = (pose.joint(i), self.offset.joint(i));
            a.position += d.position * w;
            a.scale += d.scale * w;
            a.rotation = (Quat::IDENTITY.slerp(d.rotation, w) * a.rotation).normalize();
            pose.set_joint(i, a);
        }
        for (v, d) in pose.morphs.iter_mut().zip(&self.offset.morphs) {
            *v += d * w;
        }
    }
}
