//! Sequential-impulse joint solver with soft-clamped Ball limits and viscous damping.

use crate::body::BodyStore;
use crate::joint::{JointKind, JointSlot};
use crate::types::clean_f32;
use crate::joint_ball::{solve_ball_3x3, solve_cone_twist, twist_angle};
use aero_math::{Quat, Vec3};

const MAX_BALL_LIN_BIAS: f32 = 1.2;
pub(crate) const MAX_BALL_ANG_BIAS: f32 = 0.6;

pub(crate) fn solve_joints(
    joints: &mut [JointSlot],
    bodies: &mut BodyStore,
    h: f32,
    broken_out: &mut Vec<u32>,
    check_break: bool,
) {
    let inv_h = if h > 1e-8 { 1.0 / h } else { 0.0 };
    for (ji, j) in joints.iter_mut().enumerate() {
        if !j.alive || j.broken {
            continue;
        }
        let a = j.a.index as usize;
        if !bodies.is_valid(j.a) {
            continue;
        }
        if let JointKind::Mouse { target, hertz, damping, max_force } = j.kind {
            solve_mouse(bodies, a, j.anchor_a, target, hertz, damping, max_force, h, j);
            continue;
        }
        let b = j.b.index as usize;
        if !bodies.is_valid(j.b) {
            continue;
        }
        if bodies.is_asleep(a) && bodies.is_asleep(b) {
            continue;
        }
        if bodies.inv_mass[a] <= 0.0 && bodies.inv_mass[b] <= 0.0 {
            continue;
        }

        let pa = bodies.pos(a);
        let ra = bodies.rot(a);
        let pb = bodies.pos(b);
        let rb = bodies.rot(b);
        let r_a = ra * j.anchor_a;
        let r_b = rb * j.anchor_b;
        let wa = pa + r_a;
        let wb = pb + r_b;
        let qa = (ra * j.frame_a).normalize();
        let qb = (rb * j.frame_b).normalize();

        match j.kind {
            JointKind::Fixed => {
                solve_point_3dof(bodies, a, b, r_a, r_b, wb - wa, inv_h * 0.25, f32::MAX, j);
                solve_orientation_3dof(bodies, a, b, qa, qb, inv_h * 0.25, j);
            }
            JointKind::Ball { cone_limit, twist_limit } => {
                // Zero-bias velocity solve (position drift is projected separately without energy pump).
                solve_ball_3x3(bodies, a, b, r_a, r_b, Vec3::ZERO, 0.0, 0.0, j);
                solve_cone_twist(bodies, a, b, qa, qb, cone_limit, twist_limit, 0.0, j);
                // Mild h-scaled viscous damping kills jitter without freezing gravity collapse.
                let w_rel = bodies.ang_vel(b) - bodies.ang_vel(a);
                let wl = w_rel.length();
                if wl > 1e-4 {
                    let ax = w_rel / wl;
                    let m_ang = eff_ang_mass(bodies, a, b, ax);
                    let damp_k = (12.0 * h).min(0.2);
                    let d_imp = -wl * damp_k * m_ang;
                    apply_ang_impulse(bodies, a, b, ax * d_imp, j);
                }
            }
            JointKind::Hinge {
                limit_enabled, min_angle, max_angle, motor_enabled, motor_speed,
                max_motor_torque, spring_hertz, spring_damping, spring_target,
            } => {
                solve_point_3dof(bodies, a, b, r_a, r_b, wb - wa, inv_h * 0.25, f32::MAX, j);
                let axis_a = qa * Vec3::X;
                let axis_b = qb * Vec3::X;
                let err_ax = axis_a.cross(axis_b);
                let (u, v) = axis_a.basis();
                solve_ang_1dof(bodies, a, b, u, err_ax.dot(u) * inv_h * 0.2, 0.0, f32::MAX, j);
                solve_ang_1dof(bodies, a, b, v, err_ax.dot(v) * inv_h * 0.2, 0.0, f32::MAX, j);
                let angle = twist_angle(qa, qb, axis_a);
                if limit_enabled {
                    if angle < min_angle {
                        let bias = ((angle - min_angle) * inv_h * 0.2).max(-MAX_BALL_ANG_BIAS);
                        solve_ang_1dof_clamped(bodies, a, b, axis_a, bias, true, j);
                    } else if angle > max_angle {
                        let bias = ((angle - max_angle) * inv_h * 0.2).min(MAX_BALL_ANG_BIAS);
                        solve_ang_1dof_clamped(bodies, a, b, axis_a, bias, false, j);
                    }
                }
                if spring_hertz > 0.0 {
                    let (stiff, damp) = spring_params(spring_hertz, spring_damping);
                    let err = angle - spring_target;
                    let w_rel = bodies.ang_vel(b).dot(axis_a) - bodies.ang_vel(a).dot(axis_a);
                    let imp = -(stiff * err + damp * w_rel) * eff_ang_mass(bodies, a, b, axis_a) * h;
                    apply_ang_impulse(bodies, a, b, axis_a * imp, j);
                }
                if motor_enabled {
                    let max_imp = max_motor_torque.max(0.0) * h;
                    solve_ang_1dof(bodies, a, b, axis_a, 0.0, motor_speed, max_imp, j);
                }
            }
            JointKind::Slider {
                limit_enabled, min_pos, max_pos, motor_enabled, motor_speed,
                max_motor_force, spring_hertz, spring_damping, spring_target,
            } => {
                let axis = qa * Vec3::X;
                let (u, v) = axis.basis();
                let diff = wb - wa;
                solve_lin_1dof(bodies, a, b, r_a, r_b, u, diff.dot(u) * inv_h * 0.25, 0.0, f32::MAX, j);
                solve_lin_1dof(bodies, a, b, r_a, r_b, v, diff.dot(v) * inv_h * 0.25, 0.0, f32::MAX, j);
                solve_orientation_3dof(bodies, a, b, qa, qb, inv_h * 0.25, j);
                let pos = diff.dot(axis);
                if limit_enabled {
                    if pos < min_pos {
                        let bias = ((pos - min_pos) * inv_h * 0.2).max(-MAX_BALL_LIN_BIAS);
                        solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, axis, bias, true, j);
                    } else if pos > max_pos {
                        let bias = ((pos - max_pos) * inv_h * 0.2).min(MAX_BALL_LIN_BIAS);
                        solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, axis, bias, false, j);
                    }
                }
                if spring_hertz > 0.0 {
                    let (stiff, damp) = spring_params(spring_hertz, spring_damping);
                    let err = pos - spring_target;
                    let vr = rel_vel_at(bodies, a, b, r_a, r_b).dot(axis);
                    let imp = -(stiff * err + damp * vr) * eff_lin_mass(bodies, a, b, r_a, r_b, axis) * h;
                    apply_lin_impulse(bodies, a, b, r_a, r_b, axis * imp, j);
                }
                if motor_enabled {
                    let max_imp = max_motor_force.max(0.0) * h;
                    solve_lin_1dof(bodies, a, b, r_a, r_b, axis, 0.0, motor_speed, max_imp, j);
                }
            }
            JointKind::Distance { length, hertz, damping } => {
                let d = wb - wa;
                let dist = d.length();
                if dist > 1e-6 {
                    let n = d / dist;
                    let err = dist - length.max(0.0);
                    if hertz > 0.0 {
                        let (stiff, damp) = spring_params(hertz, damping);
                        let vn = rel_vel_at(bodies, a, b, r_a, r_b).dot(n);
                        let imp = -(stiff * err + damp * vn) * eff_lin_mass(bodies, a, b, r_a, r_b, n) * h;
                        apply_lin_impulse(bodies, a, b, r_a, r_b, n * imp, j);
                    } else {
                        solve_lin_1dof(bodies, a, b, r_a, r_b, n, err * inv_h * 0.25, 0.0, f32::MAX, j);
                    }
                }
            }
            JointKind::Rope { max_length } => {
                let d = wb - wa;
                let dist = d.length();
                let ml = max_length.max(0.0);
                if dist > ml && dist > 1e-6 {
                    let n = d / dist;
                    let bias = ((dist - ml) * inv_h * 0.25).min(MAX_BALL_LIN_BIAS);
                    solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, n, bias, false, j);
                }
            }
            JointKind::Wheel {
                suspension_min, suspension_max, spring_hertz, spring_damping,
                motor_enabled, motor_speed, max_motor_torque,
            } => {
                let susp = qa * Vec3::Y;
                let steer = qa * Vec3::X;
                let fwd = qa * Vec3::Z;
                let diff = wb - wa;
                let sb = diff.dot(steer) * inv_h * 0.25;
                solve_lin_1dof(bodies, a, b, r_a, r_b, steer, sb, 0.0, f32::MAX, j);
                solve_lin_1dof(bodies, a, b, r_a, r_b, fwd, diff.dot(fwd) * inv_h * 0.25, 0.0, f32::MAX, j);
                let pos = diff.dot(susp);
                if pos < suspension_min {
                    let bias = (pos - suspension_min) * inv_h * 0.25;
                    solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, susp, bias, true, j);
                } else if pos > suspension_max {
                    let bias = (pos - suspension_max) * inv_h * 0.25;
                    solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, susp, bias, false, j);
                }
                if spring_hertz > 0.0 {
                    let (stiff, damp) = spring_params(spring_hertz, spring_damping);
                    let vr = rel_vel_at(bodies, a, b, r_a, r_b).dot(susp);
                    let imp = -(stiff * pos + damp * vr) * eff_lin_mass(bodies, a, b, r_a, r_b, susp) * h;
                    apply_lin_impulse(bodies, a, b, r_a, r_b, susp * imp, j);
                }
                if motor_enabled {
                    let max_imp = max_motor_torque.max(0.0) * h;
                    solve_ang_1dof(bodies, a, b, steer, 0.0, motor_speed, max_imp, j);
                }
            }
            JointKind::Gear { ratio } => {
                let ax_a = qa * Vec3::X;
                let ax_b = qb * Vec3::X;
                let r = clean_f32(ratio, 1.0);
                let c = bodies.ang_vel(b).dot(ax_b) - r * bodies.ang_vel(a).dot(ax_a);
                let k = bodies.apply_world_inv_inertia(b, ax_b).dot(ax_b)
                    + r * r * bodies.apply_world_inv_inertia(a, ax_a).dot(ax_a);
                if k > 1e-10 {
                    let imp = -c / k;
                    if bodies.inv_mass[a] > 0.0 {
                        let ia = bodies.apply_world_inv_inertia(a, ax_a * (-r * imp));
                        bodies.wx[a] += ia.x; bodies.wy[a] += ia.y; bodies.wz[a] += ia.z;
                    }
                    if bodies.inv_mass[b] > 0.0 {
                        let ib = bodies.apply_world_inv_inertia(b, ax_b * imp);
                        bodies.wx[b] += ib.x; bodies.wy[b] += ib.y; bodies.wz[b] += ib.z;
                    }
                    j.accum_ang_impulse += imp.abs();
                }
            }
            JointKind::Mouse { .. } => {}
        }

        if check_break {
            let force = j.accum_lin_impulse * inv_h;
            let torque = j.accum_ang_impulse * inv_h;
            if (j.break_force > 0.0 && force > j.break_force)
                || (j.break_torque > 0.0 && torque > j.break_torque)
            {
                j.broken = true;
                broken_out.push(ji as u32);
                bodies.wake(a);
                bodies.wake(b);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_mouse(
    bodies: &mut BodyStore,
    a: usize,
    anchor_a: Vec3,
    target: Vec3,
    hertz: f32,
    damping: f32,
    max_force: f32,
    h: f32,
    j: &mut JointSlot,
) {
    if bodies.inv_mass[a] <= 0.0 {
        return;
    }
    bodies.wake(a);
    let r = bodies.rot(a) * anchor_a;
    let err = (bodies.pos(a) + r) - target;
    let (stiff, damp) = spring_params(hertz.max(0.1), damping.max(0.1));
    let va = bodies.vel(a) + bodies.ang_vel(a).cross(r);
    let m = 1.0 / bodies.inv_mass[a];
    let mut imp = -(err * stiff + va * damp) * m * h;
    let max_imp = max_force.max(0.0) * h;
    if max_imp > 0.0 {
        imp = imp.clamp_length(max_imp);
    }
    let im = bodies.inv_mass[a];
    bodies.vx[a] += imp.x * im;
    bodies.vy[a] += imp.y * im;
    bodies.vz[a] += imp.z * im;
    let dw = bodies.apply_world_inv_inertia(a, r.cross(imp));
    bodies.wx[a] += dw.x; bodies.wy[a] += dw.y; bodies.wz[a] += dw.z;
    j.accum_lin_impulse += imp.length();
}

#[inline]
fn spring_params(hertz: f32, damping_ratio: f32) -> (f32, f32) {
    let omega = 2.0 * aero_math::PI * hertz.max(0.0);
    (omega * omega, 2.0 * damping_ratio.max(0.0) * omega)
}

#[inline]
pub(crate) fn rel_vel_at(b: &BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3) -> Vec3 {
    (b.vel(ib) + b.ang_vel(ib).cross(rb)) - (b.vel(ia) + b.ang_vel(ia).cross(ra))
}

#[inline]
fn eff_lin_mass(b: &BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3, axis: Vec3) -> f32 {
    let rna = ra.cross(axis);
    let rnb = rb.cross(axis);
    let k = b.inv_mass[ia] + b.inv_mass[ib]
        + b.apply_world_inv_inertia(ia, rna).dot(rna)
        + b.apply_world_inv_inertia(ib, rnb).dot(rnb);
    if k > 1e-10 { 1.0 / k } else { 0.0 }
}

#[inline]
pub(crate) fn eff_ang_mass(b: &BodyStore, ia: usize, ib: usize, axis: Vec3) -> f32 {
    let k = b.apply_world_inv_inertia(ia, axis).dot(axis)
        + b.apply_world_inv_inertia(ib, axis).dot(axis);
    if k > 1e-10 { 1.0 / k } else { 0.0 }
}

pub(crate) fn apply_lin_impulse(
    b: &mut BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3, imp: Vec3, j: &mut JointSlot,
) {
    let (ma, mb) = (b.inv_mass[ia], b.inv_mass[ib]);
    if ma > 0.0 {
        b.vx[ia] -= imp.x * ma; b.vy[ia] -= imp.y * ma; b.vz[ia] -= imp.z * ma;
        let dw = b.apply_world_inv_inertia(ia, ra.cross(imp));
        b.wx[ia] -= dw.x; b.wy[ia] -= dw.y; b.wz[ia] -= dw.z;
    }
    if mb > 0.0 {
        b.vx[ib] += imp.x * mb; b.vy[ib] += imp.y * mb; b.vz[ib] += imp.z * mb;
        let dw = b.apply_world_inv_inertia(ib, rb.cross(imp));
        b.wx[ib] += dw.x; b.wy[ib] += dw.y; b.wz[ib] += dw.z;
    }
    j.accum_lin_impulse += imp.length();
}

fn apply_ang_impulse(b: &mut BodyStore, ia: usize, ib: usize, imp: Vec3, j: &mut JointSlot) {
    if b.inv_mass[ia] > 0.0 {
        let dw = b.apply_world_inv_inertia(ia, imp);
        b.wx[ia] -= dw.x; b.wy[ia] -= dw.y; b.wz[ia] -= dw.z;
    }
    if b.inv_mass[ib] > 0.0 {
        let dw = b.apply_world_inv_inertia(ib, imp);
        b.wx[ib] += dw.x; b.wy[ib] += dw.y; b.wz[ib] += dw.z;
    }
    j.accum_ang_impulse += imp.length();
}

#[allow(clippy::too_many_arguments)]
fn solve_point_3dof(
    b: &mut BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3,
    err: Vec3, bias_scale: f32, max_bias: f32, j: &mut JointSlot,
) {
    let bx = (err.x * bias_scale).clamp(-max_bias, max_bias);
    let by = (err.y * bias_scale).clamp(-max_bias, max_bias);
    let bz = (err.z * bias_scale).clamp(-max_bias, max_bias);
    solve_lin_1dof(b, ia, ib, ra, rb, Vec3::X, bx, 0.0, f32::MAX, j);
    solve_lin_1dof(b, ia, ib, ra, rb, Vec3::Y, by, 0.0, f32::MAX, j);
    solve_lin_1dof(b, ia, ib, ra, rb, Vec3::Z, bz, 0.0, f32::MAX, j);
}

#[allow(clippy::too_many_arguments)]
fn solve_lin_1dof(
    b: &mut BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3,
    axis: Vec3, bias: f32, target_v: f32, max_imp: f32, j: &mut JointSlot,
) {
    let m = eff_lin_mass(b, ia, ib, ra, rb, axis);
    let vn = rel_vel_at(b, ia, ib, ra, rb).dot(axis);
    let imp = (-(vn - target_v + bias) * m).clamp(-max_imp, max_imp);
    apply_lin_impulse(b, ia, ib, ra, rb, axis * imp, j);
}

#[allow(clippy::too_many_arguments)]
fn solve_lin_1dof_clamped(
    b: &mut BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3,
    axis: Vec3, bias: f32, push_pos: bool, j: &mut JointSlot,
) {
    let m = eff_lin_mass(b, ia, ib, ra, rb, axis);
    let vn = rel_vel_at(b, ia, ib, ra, rb).dot(axis);
    let raw = -(vn + bias) * m;
    let imp = if push_pos { raw.max(0.0) } else { raw.min(0.0) };
    if imp != 0.0 {
        apply_lin_impulse(b, ia, ib, ra, rb, axis * imp, j);
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_ang_1dof(
    b: &mut BodyStore, ia: usize, ib: usize,
    axis: Vec3, bias: f32, target_w: f32, max_imp: f32, j: &mut JointSlot,
) {
    let m = eff_ang_mass(b, ia, ib, axis);
    let wn = (b.ang_vel(ib) - b.ang_vel(ia)).dot(axis);
    let imp = (-(wn - target_w + bias) * m).clamp(-max_imp, max_imp);
    apply_ang_impulse(b, ia, ib, axis * imp, j);
}

pub(crate) fn solve_ang_1dof_clamped(
    b: &mut BodyStore, ia: usize, ib: usize, axis: Vec3, bias: f32, push_pos: bool, j: &mut JointSlot,
) {
    let m = eff_ang_mass(b, ia, ib, axis);
    let wn = (b.ang_vel(ib) - b.ang_vel(ia)).dot(axis);
    let raw = -(wn + bias) * m;
    let imp = if push_pos { raw.max(0.0) } else { raw.min(0.0) };
    if imp != 0.0 {
        apply_ang_impulse(b, ia, ib, axis * imp, j);
    }
}

fn solve_orientation_3dof(
    b: &mut BodyStore, ia: usize, ib: usize, qa: Quat, qb: Quat, bias_scale: f32, j: &mut JointSlot,
) {
    let mut dq = qb * qa.conjugate();
    if dq.w < 0.0 {
        dq = Quat::new(-dq.x, -dq.y, -dq.z, -dq.w);
    }
    let err = dq.vector() * 2.0;
    solve_ang_1dof(b, ia, ib, Vec3::X, err.x * bias_scale, 0.0, f32::MAX, j);
    solve_ang_1dof(b, ia, ib, Vec3::Y, err.y * bias_scale, 0.0, f32::MAX, j);
    solve_ang_1dof(b, ia, ib, Vec3::Z, err.z * bias_scale, 0.0, f32::MAX, j);
}

