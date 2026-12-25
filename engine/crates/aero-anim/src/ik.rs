//! Procedural animation: two-bone IK, FABRIK, CCD, foot placement, look-at, spring bones, ragdoll PD.
use crate::skeleton::{Pose, Skeleton};
use aero_math::{acos, atan2, cos, damp, sin, Affine, Quat, Vec3};

/// Solves analytic two-bone IK in world/model space using the law of cosines and a pole vector.
/// Updates `pose` local rotations for `root` and `mid` joints.
pub fn solve_two_bone_ik(
    skeleton: &Skeleton,
    pose: &mut Pose,
    root: usize,
    mid: usize,
    tip: usize,
    target: Vec3,
    pole: Vec3,
    model_scratch: &mut [Affine],
) {
    let n = skeleton.joint_count();
    if root >= n || mid >= n || tip >= n { return; }
    skeleton.compute_model(pose, model_scratch);
    let p0 = model_scratch[root].position;
    let p1 = model_scratch[mid].position;
    let p2 = model_scratch[tip].position;
    let l1 = (p1 - p0).length();
    let l2 = (p2 - p1).length();
    if l1 < 1e-5 || l2 < 1e-5 { return; }

    let to_target = target - p0;
    let max_reach = (l1 + l2) * 0.999;
    let min_reach = (l1 - l2).abs() + 1e-4;
    let dist = to_target.length().clamp(min_reach, max_reach);
    let dir = to_target.normalize_or(Vec3::Y);

    let cos_a = ((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist)).clamp(-1.0, 1.0);
    let angle_a = acos(cos_a);
    let bend_ref = (pole - p0) - dir * (pole - p0).dot(dir);
    let bend_axis = dir.cross(bend_ref.normalize_or(dir.basis().0)).normalize_or(Vec3::Z);
    let rot_a = Quat::from_axis_angle(bend_axis, angle_a);
    let new_dir1 = (rot_a * dir).normalize();
    let desired_mid = p0 + new_dir1 * l1;

    // Rotate root joint toward `desired_mid`.
    let d1_old = (p1 - p0).normalize_or(Vec3::Y);
    let delta_root = Quat::from_to(d1_old, new_dir1);
    let root_model_q = (delta_root * model_scratch[root].rotation).normalize();
    set_model_rotation(skeleton, pose, root, root_model_q, model_scratch);
    skeleton.compute_model(pose, model_scratch);

    // Rotate mid joint so tip faces `target`.
    let pm = model_scratch[mid].position;
    let pt = model_scratch[tip].position;
    let d2_old = (pt - pm).normalize_or(Vec3::Y);
    let d2_new = (target - desired_mid).normalize_or(d2_old);
    let delta_mid = Quat::from_to(d2_old, d2_new);
    let mid_model_q = (delta_mid * model_scratch[mid].rotation).normalize();
    set_model_rotation(skeleton, pose, mid, mid_model_q, model_scratch);
}

fn set_model_rotation(skel: &Skeleton, pose: &mut Pose, joint: usize, model_q: Quat, model: &[Affine]) {
    let parent = skel.parents[joint];
    let local_q = if parent == crate::skeleton::NO_PARENT {
        model_q
    } else {
        (model[parent as usize].rotation.conjugate() * model_q).normalize()
    };
    (pose.rx[joint], pose.ry[joint], pose.rz[joint], pose.rw[joint]) =
        (local_q.x, local_q.y, local_q.z, local_q.w);
}

/// Solves an arbitrary-length chain using Forward And Backward Reaching IK (FABRIK).
pub fn solve_fabrik(
    skeleton: &Skeleton,
    pose: &mut Pose,
    chain: &[usize],
    target: Vec3,
    tolerance: f32,
    max_iters: usize,
    model_scratch: &mut [Affine],
) {
    if chain.len() < 2 { return; }
    skeleton.compute_model(pose, model_scratch);
    let m = chain.len();
    let mut pts: Vec<Vec3> = chain.iter().map(|&j| model_scratch[j].position).collect();
    let mut lens = vec![0.0f32; m - 1];
    let mut total = 0.0f32;
    for i in 0..(m - 1) {
        lens[i] = (pts[i + 1] - pts[i]).length().max(1e-5);
        total += lens[i];
    }
    let root_pos = pts[0];
    if (target - root_pos).length() >= total {
        let dir = (target - root_pos).normalize_or(Vec3::Y);
        for i in 0..(m - 1) { pts[i + 1] = pts[i] + dir * lens[i]; }
    } else {
        for _ in 0..max_iters.max(1) {
            if (pts[m - 1] - target).length() <= tolerance { break; }
            pts[m - 1] = target;
            for i in (0..(m - 1)).rev() {
                let d = (pts[i] - pts[i + 1]).normalize_or(Vec3::Y);
                pts[i] = pts[i + 1] + d * lens[i];
            }
            pts[0] = root_pos;
            for i in 0..(m - 1) {
                let d = (pts[i + 1] - pts[i]).normalize_or(Vec3::Y);
                pts[i + 1] = pts[i] + d * lens[i];
            }
        }
    }
    for i in 0..(m - 1) {
        let j = chain[i];
        let j_next = chain[i + 1];
        skeleton.compute_model(pose, model_scratch);
        let old_d = (model_scratch[j_next].position - model_scratch[j].position).normalize_or(Vec3::Y);
        let new_d = (pts[i + 1] - pts[i]).normalize_or(old_d);
        let q = (Quat::from_to(old_d, new_d) * model_scratch[j].rotation).normalize();
        set_model_rotation(skeleton, pose, j, q, model_scratch);
    }
}

/// Solves a joint chain with Cyclic Coordinate Descent (CCD) and a per-joint swing angle limit.
pub fn solve_ccd(
    skeleton: &Skeleton,
    pose: &mut Pose,
    chain: &[usize],
    target: Vec3,
    max_step_rad: f32,
    tolerance: f32,
    max_iters: usize,
    model_scratch: &mut [Affine],
) {
    if chain.len() < 2 { return; }
    let tip = chain[chain.len() - 1];
    let limit = max_step_rad.clamp(0.01, aero_math::PI);
    for _ in 0..max_iters.max(1) {
        skeleton.compute_model(pose, model_scratch);
        if (model_scratch[tip].position - target).length() <= tolerance { break; }
        for &j in chain[..chain.len() - 1].iter().rev() {
            let pj = model_scratch[j].position;
            let cur = (model_scratch[tip].position - pj).normalize_or(Vec3::Y);
            let want = (target - pj).normalize_or(cur);
            let dot = cur.dot(want).clamp(-1.0, 1.0);
            let angle = acos(dot).min(limit);
            if angle < 1e-5 { continue; }
            let axis = cur.cross(want).normalize_or(cur.basis().0);
            let delta = Quat::from_axis_angle(axis, angle);
            let q = (delta * model_scratch[j].rotation).normalize();
            set_model_rotation(skeleton, pose, j, q, model_scratch);
            skeleton.compute_model(pose, model_scratch);
        }
    }
}

/// Hand target IK combining two-bone arm IK and wrist orientation matching.
pub fn solve_hand_target(
    skeleton: &Skeleton,
    pose: &mut Pose,
    shoulder: usize,
    elbow: usize,
    hand: usize,
    target_pos: Vec3,
    target_rot: Quat,
    pole: Vec3,
    model_scratch: &mut [Affine],
) {
    solve_two_bone_ik(skeleton, pose, shoulder, elbow, hand, target_pos, pole, model_scratch);
    skeleton.compute_model(pose, model_scratch);
    set_model_rotation(skeleton, pose, hand, target_rot.normalize(), model_scratch);
}

/// Foot placement configuration using a caller-provided ground query callback.
#[derive(Clone, Copy, Debug)]
pub struct LegChain {
    pub hip: usize,
    pub knee: usize,
    pub ankle: usize,
    pub pole_offset: Vec3,
    pub foot_height: f32,
}

/// Adjusts pelvis height and solves both legs onto ground returned by `probe(pos, ray_len)`.
pub fn place_feet(
    skeleton: &Skeleton,
    pose: &mut Pose,
    pelvis: usize,
    left: LegChain,
    right: LegChain,
    probe_dist: f32,
    probe: impl Fn(Vec3, f32) -> Option<(Vec3, Vec3)>,
    model_scratch: &mut [Affine],
) {
    skeleton.compute_model(pose, model_scratch);
    let mut min_drop = 0.0f32;
    let mut targets = [(Vec3::ZERO, Vec3::Y, false); 2];
    for (idx, leg) in [left, right].iter().enumerate() {
        let ankle_p = model_scratch[leg.ankle].position;
        if let Some((hit, normal)) = probe(ankle_p + Vec3::Y * 0.5, probe_dist) {
            let tgt = hit + normal.normalize_or(Vec3::Y) * leg.foot_height;
            targets[idx] = (tgt, normal.normalize_or(Vec3::Y), true);
            let drop = tgt.y - ankle_p.y;
            if drop < min_drop { min_drop = drop; }
        }
    }
    if pelvis < skeleton.joint_count() {
        pose.py[pelvis] += min_drop;
    }
    for (idx, leg) in [left, right].iter().enumerate() {
        if !targets[idx].2 { continue; }
        let pole = model_scratch[leg.knee].position + leg.pole_offset;
        solve_two_bone_ik(skeleton, pose, leg.hip, leg.knee, leg.ankle, targets[idx].0, pole, model_scratch);
        skeleton.compute_model(pose, model_scratch);
        let tilt = Quat::from_to(Vec3::Y, targets[idx].1);
        let aligned = (tilt * model_scratch[leg.ankle].rotation).normalize();
        set_model_rotation(skeleton, pose, leg.ankle, aligned, model_scratch);
    }
}

/// Rotates `head` toward `target` within horizontal `max_yaw` and vertical `max_pitch` limits.
pub fn solve_look_at(
    skeleton: &Skeleton,
    pose: &mut Pose,
    head: usize,
    forward_local: Vec3,
    target: Vec3,
    max_yaw: f32,
    max_pitch: f32,
    weight: f32,
    model_scratch: &mut [Affine],
) {
    if head >= skeleton.joint_count() { return; }
    skeleton.compute_model(pose, model_scratch);
    let p = model_scratch[head].position;
    let cur_q = model_scratch[head].rotation;
    let fwd = (cur_q * forward_local.normalize_or(-Vec3::Z)).normalize();
    let want = (target - p).normalize_or(fwd);
    let local_want = (cur_q.conjugate() * want).normalize();
    let yaw = atan2(local_want.x, -local_want.z).clamp(-max_yaw.abs(), max_yaw.abs());
    let pitch = aero_math::asin(local_want.y.clamp(-1.0, 1.0)).clamp(-max_pitch.abs(), max_pitch.abs());
    let clamped_dir = Vec3::new(sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch));
    let delta_local = Quat::from_to(forward_local.normalize_or(-Vec3::Z), clamped_dir);
    let blended = Quat::IDENTITY.nlerp(delta_local, weight.clamp(0.0, 1.0));
    let q = (pose.joint(head).rotation * blended).normalize();
    (pose.rx[head], pose.ry[head], pose.rz[head], pose.rw[head]) = (q.x, q.y, q.z, q.w);
}

/// Sphere collider pushed against spring-bone particles (hair, capes, tails).
#[derive(Clone, Copy, Debug)]
pub struct SphereCollider {
    pub center: Vec3,
    pub radius: f32,
}

/// Capsule segment collider pushed against spring-bone particles.
#[derive(Clone, Copy, Debug)]
pub struct CapsuleCollider {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}

/// Infinite half-space plane collider keeping spring-bone particles on the positive side.
#[derive(Clone, Copy, Debug)]
pub struct PlaneCollider {
    pub point: Vec3,
    pub normal: Vec3,
}

/// Verlet spring-bone chain simulating secondary motion on hair or tails.
#[derive(Clone, Debug)]
pub struct SpringBoneChain {
    pub joints: Vec<usize>,
    pub rest_lengths: Vec<f32>,
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub stiffness: f32,
    pub damping: f32,
    pub gravity: Vec3,
}

impl SpringBoneChain {
    pub fn new(skeleton: &Skeleton, joints: Vec<usize>, stiffness: f32, damping: f32) -> Self {
        let positions: Vec<Vec3> = joints.iter().map(|&j| skeleton.bind_model[j].position).collect();
        let mut rest_lengths = Vec::with_capacity(joints.len().saturating_sub(1));
        for i in 1..positions.len() {
            rest_lengths.push((positions[i] - positions[i - 1]).length().max(1e-4));
        }
        Self {
            joints, rest_lengths, prev_positions: positions.clone(), positions,
            stiffness: stiffness.max(0.1), damping: damping.clamp(0.0, 1.0),
            gravity: Vec3::new(0.0, -9.81, 0.0),
        }
    }

    pub fn step(
        &mut self,
        skeleton: &Skeleton,
        pose: &mut Pose,
        dt: f32,
        wind: Vec3,
        colliders: &[SphereCollider],
        model_scratch: &mut [Affine],
    ) {
        self.step_all(skeleton, pose, dt, wind, colliders, &[], &[], model_scratch);
    }

    /// Steps the chain against sphere, capsule, and plane colliders.
    #[allow(clippy::too_many_arguments)]
    pub fn step_all(
        &mut self,
        skeleton: &Skeleton,
        pose: &mut Pose,
        dt: f32,
        wind: Vec3,
        spheres: &[SphereCollider],
        capsules: &[CapsuleCollider],
        planes: &[PlaneCollider],
        model_scratch: &mut [Affine],
    ) {
        if self.joints.len() < 2 || !dt.is_finite() || dt <= 0.0 { return; }
        let dt_c = dt.min(0.05);
        skeleton.compute_model(pose, model_scratch);
        self.positions[0] = model_scratch[self.joints[0]].position;
        self.prev_positions[0] = self.positions[0];
        let blend = damp(self.stiffness, dt_c);
        for i in 1..self.joints.len() {
            let cur = self.positions[i];
            let vel = (cur - self.prev_positions[i]) * (1.0 - self.damping);
            let target = model_scratch[self.joints[i]].position;
            let mut next = cur + vel + (self.gravity + wind) * (dt_c * dt_c);
            next = next.lerp(target, blend);
            let dir = (next - self.positions[i - 1]).normalize_or(Vec3::Y);
            next = self.positions[i - 1] + dir * self.rest_lengths[i - 1];
            for col in spheres {
                let d = next - col.center;
                let dist = d.length();
                if dist < col.radius && dist > 1e-6 {
                    next = col.center + d * (col.radius / dist);
                }
            }
            for cap in capsules {
                let ab = cap.b - cap.a;
                let l2 = ab.length_squared();
                let t = if l2 > 1e-8 { ((next - cap.a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let closest = cap.a + ab * t;
                let d = next - closest;
                let dist = d.length();
                if dist < cap.radius && dist > 1e-6 {
                    next = closest + d * (cap.radius / dist);
                }
            }
            for pl in planes {
                let n = pl.normal.normalize_or(Vec3::Y);
                let signed = (next - pl.point).dot(n);
                if signed < 0.0 {
                    next -= n * signed;
                }
            }
            if !next.is_finite() { next = target; }
            self.prev_positions[i] = cur;
            self.positions[i] = next;
        }
        for i in 0..(self.joints.len() - 1) {
            let j = self.joints[i];
            let j_next = self.joints[i + 1];
            skeleton.compute_model(pose, model_scratch);
            let old_d = (model_scratch[j_next].position - model_scratch[j].position).normalize_or(Vec3::Y);
            let new_d = (self.positions[i + 1] - self.positions[i]).normalize_or(old_d);
            let q = (Quat::from_to(old_d, new_d) * model_scratch[j].rotation).normalize();
            set_model_rotation(skeleton, pose, j, q, model_scratch);
        }
    }
}

/// Computes PD angular velocity/torque targets for active-ragdoll joints matching `target_pose`.
pub fn compute_active_ragdoll_targets(
    target_pose: &Pose,
    current_rot: &[Quat],
    current_ang_vel: &[Vec3],
    kp: f32,
    kd: f32,
    out_torque: &mut [Vec3],
) {
    let n = target_pose.joint_count.min(current_rot.len()).min(current_ang_vel.len()).min(out_torque.len());
    for i in 0..n {
        let mut dq = target_pose.joint(i).rotation.normalize() * current_rot[i].normalize().conjugate();
        if dq.w < 0.0 { dq = Quat::new(-dq.x, -dq.y, -dq.z, -dq.w); }
        let s = (dq.x * dq.x + dq.y * dq.y + dq.z * dq.z).sqrt();
        let angle = 2.0 * atan2(s, dq.w);
        let err = if s > 1e-6 { Vec3::new(dq.x, dq.y, dq.z) * (angle / s) } else { Vec3::ZERO };
        out_torque[i] = err * kp - current_ang_vel[i] * kd;
    }
}
