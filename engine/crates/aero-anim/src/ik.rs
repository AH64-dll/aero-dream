//! Model-space targets, local rotations. Callers supply one model transform per joint.
use crate::{Pose, Skeleton};
use aero_math::{atan2, Affine, Quat, Vec3};
mod spring;
pub use spring::*;

fn ready(s: &Skeleton, p: &Pose, c: &[usize], m: &mut [Affine]) -> bool {
    let n = s.joint_count();
    if m.len() < n
        || p.joint_count < n
        || c.is_empty()
        || c.iter().any(|&i| i >= n)
        || c.windows(2).any(|w| s.parents[w[1]] as usize != w[0])
    {
        return false;
    }
    s.compute_model(p, m);
    true
}

fn set_world(s: &Skeleton, p: &mut Pose, i: usize, q: Quat, m: &mut [Affine]) {
    let parent = s.parents[i] as usize;
    let mut local = p.joint(i);
    local.rotation = if parent < i {
        m[parent].rotation.conjugate() * q
    } else {
        q
    }
    .normalize();
    p.set_joint(i, local);
    m[i] = if parent < i {
        m[parent].child(&local)
    } else {
        local
    };
}

fn aim(s: &Skeleton, p: &mut Pose, i: usize, j: usize, target: Vec3, m: &mut [Affine]) {
    let child = m[i].child(&p.joint(j));
    let a = (child.position - m[i].position).normalize_or(Vec3::Y);
    let b = (target - m[i].position).normalize_or(a);
    set_world(s, p, i, Quat::from_to(a, b) * m[i].rotation, m);
    m[j] = m[i].child(&p.joint(j));
}

/// The pole is a point in model space. Project it onto the plane perpendicular to the reach.
pub fn solve_two_bone_ik(
    s: &Skeleton,
    p: &mut Pose,
    a: usize,
    b: usize,
    c: usize,
    target: Vec3,
    pole: Vec3,
    m: &mut [Affine],
) {
    if !target.is_finite() || !pole.is_finite() || !ready(s, p, &[a, b, c], m) {
        return;
    }
    let root = m[a].position;
    let l = root.distance(m[b].position);
    let r = m[b].position.distance(m[c].position);
    if l.min(r) < 1e-6 {
        return;
    }
    let axis = (target - root).normalize_or((m[c].position - root).normalize_or(Vec3::Y));
    let d = target.distance(root).clamp((l - r).abs().max(1e-6), l + r);
    let along = (l * l - r * r + d * d) / (2. * d);
    let fallback = axis
        .cross(if axis.y.abs() < 0.9 { Vec3::Y } else { Vec3::X })
        .normalize_or(Vec3::Z);
    let v = pole - root;
    let side = (v - axis * v.dot(axis)).normalize_or(fallback);
    aim(
        s,
        p,
        a,
        b,
        root + axis * along + side * (l * l - along * along).max(0.).sqrt(),
        m,
    );
    aim(s, p, b, c, root + axis * d, m);
    s.compute_model(p, m);
}

pub fn solve_fabrik(
    s: &Skeleton,
    p: &mut Pose,
    c: &[usize],
    target: Vec3,
    tol: f32,
    iterations: usize,
    m: &mut [Affine],
) {
    if c.len() < 2 || iterations == 0 || !target.is_finite() || !ready(s, p, c, m) {
        return;
    }
    let mut points: Vec<_> = c.iter().map(|&i| m[i].position).collect();
    let root = points[0];
    let lengths: Vec<_> = points.windows(2).map(|w| w[0].distance(w[1])).collect();
    let end = c.len() - 1;
    if target.distance(root) >= lengths.iter().sum() {
        let dir = (target - root).normalize_or(Vec3::Y);
        for i in 0..end {
            points[i + 1] = points[i] + dir * lengths[i];
        }
    } else {
        for _ in 0..iterations {
            if points[end].distance(target) <= tol.max(0.) {
                break;
            }
            points[end] = target;
            for i in (0..end).rev() {
                points[i] = points[i + 1] + (points[i] - points[i + 1]).normalize_or(-Vec3::Y) * lengths[i];
            }
            points[0] = root;
            for i in 0..end {
                points[i + 1] = points[i] + (points[i + 1] - points[i]).normalize_or(Vec3::Y) * lengths[i];
            }
        }
    }
    for i in 0..end {
        aim(s, p, c[i], c[i + 1], points[i + 1], m);
    }
    s.compute_model(p, m);
}

pub fn solve_ccd(
    s: &Skeleton,
    p: &mut Pose,
    c: &[usize],
    target: Vec3,
    limit: f32,
    tol: f32,
    iterations: usize,
    m: &mut [Affine],
) {
    if c.len() < 2 || !target.is_finite() || !ready(s, p, c, m) {
        return;
    }
    let end = c[c.len() - 1];
    for _ in 0..iterations {
        for &i in c[..c.len() - 1].iter().rev() {
            if m[end].position.distance(target) <= tol {
                return;
            }
            let a = (m[end].position - m[i].position).normalize_or(Vec3::Y);
            let b = (target - m[i].position).normalize_or(a);
            let q = Quat::from_to(a, b);
            let angle = 2. * atan2(q.vector().length(), q.w.abs());
            let delta = Quat::IDENTITY.slerp(q, (limit.max(0.) / angle.max(1e-7)).min(1.));
            set_world(s, p, i, delta * m[i].rotation, m);
            s.compute_model(p, m);
        }
    }
}

pub fn solve_look_at(
    s: &Skeleton,
    p: &mut Pose,
    i: usize,
    forward: Vec3,
    target: Vec3,
    yaw: f32,
    pitch: f32,
    weight: f32,
    m: &mut [Affine],
) {
    if !target.is_finite() || !weight.is_finite() || !ready(s, p, &[i], m) {
        return;
    }
    let basis = m[i].rotation * Quat::from_to(-Vec3::Z, forward.normalize_or(-Vec3::Z));
    let v = basis.conjugate() * (target - m[i].position);
    if v.length() < 1e-6 {
        return;
    }
    let y = atan2(-v.x, -v.z).clamp(-yaw.max(0.), yaw.max(0.));
    let x = atan2(v.y, (v.x * v.x + v.z * v.z).sqrt()).clamp(-pitch.max(0.), pitch.max(0.));
    let q =
        basis * Quat::IDENTITY.slerp(Quat::from_euler(y, x, 0.), weight.clamp(0., 1.)) * basis.conjugate();
    set_world(s, p, i, q * m[i].rotation, m);
    s.compute_model(p, m);
}

pub fn solve_hand_target(
    s: &Skeleton,
    p: &mut Pose,
    a: usize,
    b: usize,
    c: usize,
    target: Vec3,
    q: Quat,
    pole: Vec3,
    m: &mut [Affine],
) {
    if !ready(s, p, &[a, b, c], m) || !q.dot(q).is_finite() || !target.is_finite() {
        return;
    }
    solve_two_bone_ik(s, p, a, b, c, target, pole, m);
    set_world(s, p, c, q, m);
    s.compute_model(p, m);
}

#[derive(Clone, Copy, Debug)]
pub struct LegChain {
    pub hip: usize,
    pub knee: usize,
    pub ankle: usize,
    pub pole_offset: Vec3,
    pub foot_height: f32,
}
/// Query both contacts before moving the pelvis so the second query sees the same input pose.
pub fn place_feet(
    s: &Skeleton,
    p: &mut Pose,
    pelvis: usize,
    left: LegChain,
    right: LegChain,
    reach: f32,
    mut ground: impl FnMut(Vec3, f32) -> Option<(Vec3, Vec3)>,
    m: &mut [Affine],
) {
    if !ready(s, p, &[pelvis], m) || !reach.is_finite() || reach <= 0. {
        return;
    }
    let mut drop = 0f32;
    let targets = [left, right].map(|leg| {
        if !ready(s, p, &[leg.hip, leg.knee, leg.ankle], m) {
            return None;
        }
        let foot = m[leg.ankle];
        let (point, n) = ground(foot.position, reach)?;
        if !point.is_finite() || !n.is_finite() {
            return None;
        }
        let normal = n.normalize_or(Vec3::Y);
        let goal = point + normal * leg.foot_height;
        drop = drop.min(goal.y - foot.position.y);
        Some((
            leg,
            goal,
            Quat::from_to(foot.rotation * Vec3::Y, normal) * foot.rotation,
            m[leg.hip].position + leg.pole_offset,
        ))
    });
    let parent = s.parents[pelvis] as usize;
    let goal = m[pelvis].position + Vec3::Y * drop.max(-reach);
    let mut a = p.joint(pelvis);
    a.position = if parent < pelvis {
        m[parent].inverse_point(goal)
    } else {
        goal
    };
    p.set_joint(pelvis, a);
    for (l, t, q, pole) in targets.into_iter().flatten() {
        solve_hand_target(s, p, l.hip, l.knee, l.ankle, t, q, pole, m);
    }
}

pub fn compute_active_ragdoll_targets(
    p: &Pose,
    current: &[Quat],
    vel: &[Vec3],
    kp: f32,
    kd: f32,
    out: &mut [Vec3],
) {
    for i in 0..p.joint_count.min(current.len()).min(vel.len()).min(out.len()) {
        let q = (p.joint(i).rotation * current[i].conjugate()).normalize();
        let axis = q.vector() * if q.w < 0. { -1. } else { 1. };
        out[i] = axis.normalize_or(Vec3::ZERO) * (kp * 2. * atan2(axis.length(), q.w.abs())) - vel[i] * kd;
    }
}
