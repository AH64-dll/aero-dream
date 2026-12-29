//! The eyes acquire a target before the head catches up. Keep this in simulation
//! time so drawing extra views, replaying and restoring a game give the same pose.
use aero_anim::{solve_look_at, Pose, Skeleton, H_EYE_L, H_EYE_R, H_HEAD, H_NECK, H_TORSO};
use aero_math::{atan2, exp, Affine, Quat, Vec3};

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gaze {
    // Horizontal and vertical angles in the body's frame, and how strongly to aim.
    pub eyes: Vec3,
    pub head: Vec3,
}

impl Gaze {
    pub fn step(&mut self, target: Option<Vec3>, origin: Vec3, dt: f32) {
        let ray = target.map(|p| p - origin).filter(|v| v.is_finite() && v.length() > 0.05);
        let goal = if let Some(v) = ray {
            let flat = (v.x * v.x + v.z * v.z).sqrt();
            // Ease out when the target passes behind us, before yaw wraps through pi.
            let yaw = atan2(-v.x, -v.z);
            let weight = ((2.1 - yaw.abs()) / 0.6).clamp(0.0, 1.0);
            Vec3::new(yaw.clamp(-1.12, 1.12), atan2(v.y, flat).clamp(-0.65, 0.65), weight)
        } else {
            Vec3::ZERO
        };
        let follow = |have: &mut Vec3, to: Vec3, rate: f32| {
            // Don't drag the head back through centre before releasing the pose.
            let to = if to.z < 0.001 { Vec3::new(have.x, have.y, 0.0) } else { to };
            *have += (to - *have) * (1.0 - exp(-rate * dt));
            if have.z < 0.0001 { *have = Vec3::ZERO; }
        };
        follow(&mut self.eyes, goal, 29.0);
        follow(&mut self.head, self.eyes, 10.0);
    }

    pub fn apply(&self, skel: &Skeleton, pose: &mut Pose, model: &mut [Affine], near: bool) {
        if self.head.z < 0.001 && self.eyes.z < 0.001 {
            return;
        }
        let origin = (skel.bind_model[H_EYE_L].position + skel.bind_model[H_EYE_R].position) * 0.5;
        let direction = |a: Vec3| Quat::from_euler(a.x, a.y, 0.0) * -Vec3::Z;
        let at = origin + direction(self.head) * 2.0;
        for (joint, yaw, pitch, weight) in [
            (H_TORSO, 0.38, 0.18, 0.30),
            (H_NECK, 0.52, 0.28, 0.40),
            (H_HEAD, 0.65, 0.40, 0.72),
        ] {
            solve_look_at(skel, pose, joint, -Vec3::Z, at, yaw, pitch, self.head.z * weight, model);
        }
        if !near { return; }
        // The eyes are children of the head. Only give them the angle left over
        // after the neck, head and the recorded pose have all turned.
        let v = model[H_HEAD].rotation.conjugate() * direction(self.eyes);
        let yaw = atan2(-v.x, -v.z).clamp(-0.43, 0.43);
        let pitch = atan2(v.y, (v.x * v.x + v.z * v.z).sqrt()).clamp(-0.28, 0.28);
        for eye in [H_EYE_L, H_EYE_R] {
            let mut joint = pose.joint(eye);
            joint.rotation = joint.rotation.slerp(Quat::from_euler(yaw, pitch, 0.0), self.eyes.z);
            pose.set_joint(eye, joint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eyes_lead_the_head_and_end_on_the_target() {
        let (skel, _) = aero_anim::humanoid_skeleton();
        let mut model = vec![Affine::IDENTITY; skel.joint_count()];
        let origin = (skel.bind_model[H_EYE_L].position + skel.bind_model[H_EYE_R].position) * 0.5;
        let mut gaze = Gaze::default();
        let mut previous = -Vec3::Z;
        for tick in 0..190 {
            let to = Vec3::new(if tick < 60 { 1.5 } else { -1.5 }, 0.3, -2.0);
            gaze.step((tick < 120).then_some(origin + to), origin, 1.0 / 60.0);
            let mut pose = skel.rest_soa.clone();
            gaze.apply(&skel, &mut pose, &mut model, true);
            skel.compute_model(&pose, &mut model);
            let head = model[H_HEAD].rotation * -Vec3::Z;
            let eyes = model[H_EYE_L].rotation * -Vec3::Z;
            assert!((head - previous).length() < 0.17, "snap at tick {tick}");
            previous = head;
            if tick == 3 { assert!(eyes.x > head.x + 0.1); }
            if tick == 59 || tick == 119 {
                assert!((eyes - to.normalize()).length() < 0.01, "eyes overshot: {eyes:?}");
            }
        }
        assert_eq!(gaze, Gaze::default());
        assert!((previous + Vec3::Z).length() < 0.001);
    }
}
