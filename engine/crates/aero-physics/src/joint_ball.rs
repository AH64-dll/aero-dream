//! Ball joint 3x3 block solver, cone/twist limits, and post-contact angular damping.

use crate::body::BodyStore;
use crate::joint::{JointKind, JointSlot};
use crate::joint_solve::{
    apply_lin_impulse, eff_ang_mass, rel_vel_at, solve_ang_1dof_clamped, MAX_BALL_ANG_BIAS,
};
use aero_math::{Quat, Vec3};

/// Post-contact relative angular velocity damping for Ball joints so ragdolls settle cleanly.
pub(crate) fn damp_ball_joints(joints: &[JointSlot], bodies: &mut BodyStore, factor: f32) {
    for j in joints {
        if !j.alive || j.broken || !matches!(j.kind, JointKind::Ball { .. }) {
            continue;
        }
        let (a, b) = (j.a.index as usize, j.b.index as usize);
        if !bodies.is_valid(j.a) || !bodies.is_valid(j.b) { continue; }
        if bodies.is_asleep(a) && bodies.is_asleep(b) { continue; }
        if bodies.inv_mass[a] <= 0.0 && bodies.inv_mass[b] <= 0.0 { continue; }
        let w_rel = bodies.ang_vel(b) - bodies.ang_vel(a);
        let wl = w_rel.length();
        if wl <= 1e-5 { continue; }
        let ax = w_rel / wl;
        let m_ang = eff_ang_mass(bodies, a, b, ax);
        let imp = ax * (-wl * factor * m_ang);
        if bodies.inv_mass[a] > 0.0 {
            let dw = bodies.apply_world_inv_inertia(a, imp);
            bodies.wx[a] -= dw.x; bodies.wy[a] -= dw.y; bodies.wz[a] -= dw.z;
        }
        if bodies.inv_mass[b] > 0.0 {
            let dw = bodies.apply_world_inv_inertia(b, imp);
            bodies.wx[b] += dw.x; bodies.wy[b] += dw.y; bodies.wz[b] += dw.z;
        }
    }
}

/// Solves all live, unbroken joints once per iteration in canonical index order.

#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_ball_3x3(
    b: &mut BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3,
    err: Vec3, bias_scale: f32, max_bias: f32, j: &mut JointSlot,
) {
    let bias = Vec3::new(
        (err.x * bias_scale).clamp(-max_bias, max_bias),
        (err.y * bias_scale).clamp(-max_bias, max_bias),
        (err.z * bias_scale).clamp(-max_bias, max_bias),
    );
    let rhs = -(rel_vel_at(b, ia, ib, ra, rb) + bias);
    // Build symmetric 3x3 effective inverse mass matrix K = (ma+mb)I + [ra]^T Ia^-1 [ra] + ...
    let cols = [Vec3::X, Vec3::Y, Vec3::Z];
    let inv_m_sum = b.inv_mass[ia] + b.inv_mass[ib];
    let mut k = [[0.0f32; 3]; 3];
    for c in 0..3 {
        let f = cols[c];
        let v_a = b.apply_world_inv_inertia(ia, ra.cross(f)).cross(ra);
        let v_b = b.apply_world_inv_inertia(ib, rb.cross(f)).cross(rb);
        // Since `(I^-1 (r x f)) x r = -r x (I^-1 (r x f))`, wait: dv = w x r = (I^-1 (r x f)) x r.
        // Force on B adds `+f`, torque `rb x f`, dv_b = f*mb + (Ib^-1(rb x f)) x rb.
        let dv = f * inv_m_sum + v_a + v_b;
        k[0][c] = dv.x; k[1][c] = dv.y; k[2][c] = dv.z;
    }
    // Mild diagonal regularization absorbs joint-vs-ground fighting without energy spikes.
    let reg = inv_m_sum * 0.02 + 1e-6;
    k[0][0] += reg; k[1][1] += reg; k[2][2] += reg;
    let c00 = k[1][1] * k[2][2] - k[1][2] * k[2][1];
    let c01 = k[1][2] * k[2][0] - k[1][0] * k[2][2];
    let c02 = k[1][0] * k[2][1] - k[1][1] * k[2][0];
    let det = k[0][0] * c00 + k[0][1] * c01 + k[0][2] * c02;
    if det.abs() < 1e-12 {
        return;
    }
    let inv_det = 1.0 / det;
    let c11 = k[0][0] * k[2][2] - k[0][2] * k[2][0];
    let c12 = k[0][2] * k[1][0] - k[0][0] * k[1][2];
    let c22 = k[0][0] * k[1][1] - k[0][1] * k[1][0];
    let imp = Vec3::new(
        (c00 * rhs.x + c01 * rhs.y + c02 * rhs.z) * inv_det,
        (c01 * rhs.x + c11 * rhs.y + c12 * rhs.z) * inv_det,
        (c02 * rhs.x + c12 * rhs.y + c22 * rhs.z) * inv_det,
    );
    apply_lin_impulse(b, ia, ib, ra, rb, imp, j);
}


#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_cone_twist(
    b: &mut BodyStore, ia: usize, ib: usize, qa: Quat, qb: Quat,
    cone_limit: f32, twist_limit: f32, bias_scale: f32, j: &mut JointSlot,
) {
    let axis_a = qa * Vec3::X;
    let axis_b = qb * Vec3::X;
    if cone_limit < aero_math::PI - 1e-4 {
        let d = axis_a.dot(axis_b).clamp(-1.0, 1.0);
        let angle = aero_math::acos(d);
        let limit = cone_limit.max(0.0) + 0.05;
        if angle > limit {
            let n = axis_a.cross(axis_b).normalize_or(axis_a.basis().0);
            let bias = ((angle - limit) * bias_scale).min(MAX_BALL_ANG_BIAS);
            solve_ang_1dof_clamped(b, ia, ib, n, bias, false, j);
        }
    }
    if twist_limit < aero_math::PI - 1e-4 {
        let tw = twist_angle(qa, qb, axis_a);
        let lim = twist_limit.max(0.0) + 0.05;
        if tw > lim {
            let bias = ((tw - lim) * bias_scale).min(MAX_BALL_ANG_BIAS);
            solve_ang_1dof_clamped(b, ia, ib, axis_a, bias, false, j);
        } else if tw < -lim {
            let bias = ((tw + lim) * bias_scale).max(-MAX_BALL_ANG_BIAS);
            solve_ang_1dof_clamped(b, ia, ib, axis_a, bias, true, j);
        }
    }
}

pub(crate) fn twist_angle(qa: Quat, qb: Quat, axis_a: Vec3) -> f32 {
    let mut q_rel = (qb * qa.conjugate()).normalize();
    if q_rel.w < 0.0 {
        q_rel = Quat::new(-q_rel.x, -q_rel.y, -q_rel.z, -q_rel.w);
    }
    let proj = axis_a * q_rel.vector().dot(axis_a);
    let len2 = proj.length_squared() + q_rel.w * q_rel.w;
    if len2 < 1e-8 {
        return 0.0;
    }
    let twist = Quat::new(proj.x, proj.y, proj.z, q_rel.w).normalize();
    let s = twist.vector().dot(axis_a);
    let angle = 2.0 * aero_math::atan2(s, twist.w);
    if angle > aero_math::PI {
        angle - aero_math::TAU
    } else if angle < -aero_math::PI {
        angle + aero_math::TAU
    } else {
        angle
    }
}
