//! Joint definitions and substepped constraint solver (with limits, motors, springs, and breaking).

use crate::body::BodyStore;
use crate::types::{clean_f32, clean_nonneg, clean_quat, clean_vec3, BodyId, PhysicsError};
use aero_math::{Quat, Vec3};

/// Parameters defining a joint between two bodies (or one body and the world for `Mouse`).
#[derive(Clone, Copy, Debug)]
pub enum JointKind {
    Fixed,
    Ball {
        /// Half-angle of swing cone in radians (`>= PI` disables cone limit).
        cone_limit: f32,
        /// Symmetric twist half-limit in radians (`>= PI` disables twist limit).
        twist_limit: f32,
    },
    Hinge {
        limit_enabled: bool,
        min_angle: f32,
        max_angle: f32,
        motor_enabled: bool,
        motor_speed: f32,
        max_motor_torque: f32,
        spring_hertz: f32,
        spring_damping: f32,
        spring_target: f32,
    },
    Slider {
        limit_enabled: bool,
        min_pos: f32,
        max_pos: f32,
        motor_enabled: bool,
        motor_speed: f32,
        max_motor_force: f32,
        spring_hertz: f32,
        spring_damping: f32,
        spring_target: f32,
    },
    Distance {
        length: f32,
        hertz: f32,
        damping: f32,
    },
    Rope {
        max_length: f32,
    },
    Wheel {
        suspension_min: f32,
        suspension_max: f32,
        spring_hertz: f32,
        spring_damping: f32,
        motor_enabled: bool,
        motor_speed: f32,
        max_motor_torque: f32,
    },
    /// Couples angular velocity of `a` (local X) to `b` (local X) by `ratio`.
    Gear {
        ratio: f32,
    },
    /// Soft grab constraint pulling `anchor_a` on body `a` toward world `target`.
    Mouse {
        target: Vec3,
        hertz: f32,
        damping: f32,
        max_force: f32,
    },
}

/// Creation descriptor for any joint type.
#[derive(Clone, Copy, Debug)]
pub struct JointDesc {
    pub a: BodyId,
    pub b: BodyId,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub frame_a: Quat,
    pub frame_b: Quat,
    pub kind: JointKind,
    /// Linear impulse magnitude / dt threshold above which the joint breaks (`0` = unbreakable).
    pub break_force: f32,
    /// Angular impulse magnitude / dt threshold above which the joint breaks (`0` = unbreakable).
    pub break_torque: f32,
}

impl JointDesc {
    pub fn simple(a: BodyId, b: BodyId, anchor_a: Vec3, anchor_b: Vec3, kind: JointKind) -> Self {
        Self {
            a, b, anchor_a, anchor_b,
            frame_a: Quat::IDENTITY,
            frame_b: Quat::IDENTITY,
            kind,
            break_force: 0.0,
            break_torque: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct JointSlot {
    pub alive: bool,
    pub gen: u32,
    pub a: BodyId,
    pub b: BodyId,
    pub anchor_a: Vec3,
    pub anchor_b: Vec3,
    pub frame_a: Quat,
    pub frame_b: Quat,
    pub kind: JointKind,
    pub break_force: f32,
    pub break_torque: f32,
    pub broken: bool,
    pub accum_lin_impulse: f32,
    pub accum_ang_impulse: f32,
}

impl JointSlot {
    pub fn dead(gen: u32) -> Self {
        Self {
            alive: false,
            gen,
            a: BodyId::INVALID,
            b: BodyId::INVALID,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::ZERO,
            frame_a: Quat::IDENTITY,
            frame_b: Quat::IDENTITY,
            kind: JointKind::Fixed,
            break_force: 0.0,
            break_torque: 0.0,
            broken: false,
            accum_lin_impulse: 0.0,
            accum_ang_impulse: 0.0,
        }
    }

    pub fn from_desc(desc: &JointDesc, gen: u32) -> Self {
        Self {
            alive: true,
            gen,
            a: desc.a,
            b: desc.b,
            anchor_a: clean_vec3(desc.anchor_a),
            anchor_b: clean_vec3(desc.anchor_b),
            frame_a: clean_quat(desc.frame_a),
            frame_b: clean_quat(desc.frame_b),
            kind: desc.kind,
            break_force: clean_nonneg(desc.break_force, 0.0),
            break_torque: clean_nonneg(desc.break_torque, 0.0),
            broken: false,
            accum_lin_impulse: 0.0,
            accum_ang_impulse: 0.0,
        }
    }

    pub fn kind_tag(&self) -> u8 {
        match self.kind {
            JointKind::Fixed => 1,
            JointKind::Ball { .. } => 2,
            JointKind::Hinge { .. } => 3,
            JointKind::Slider { .. } => 4,
            JointKind::Distance { .. } => 5,
            JointKind::Rope { .. } => 6,
            JointKind::Wheel { .. } => 7,
            JointKind::Gear { .. } => 8,
            JointKind::Mouse { .. } => 9,
        }
    }

    pub fn write_params(&self, wf: &mut Vec<f32>, wb: &mut Vec<bool>) {
        wf.clear();
        wb.clear();
        match self.kind {
            JointKind::Fixed => {}
            JointKind::Ball { cone_limit, twist_limit } => { wf.push(cone_limit); wf.push(twist_limit); }
            JointKind::Hinge {
                limit_enabled, min_angle, max_angle, motor_enabled, motor_speed,
                max_motor_torque, spring_hertz, spring_damping, spring_target,
            } => {
                wb.push(limit_enabled); wf.push(min_angle); wf.push(max_angle);
                wb.push(motor_enabled); wf.push(motor_speed); wf.push(max_motor_torque);
                wf.push(spring_hertz); wf.push(spring_damping); wf.push(spring_target);
            }
            JointKind::Slider {
                limit_enabled, min_pos, max_pos, motor_enabled, motor_speed,
                max_motor_force, spring_hertz, spring_damping, spring_target,
            } => {
                wb.push(limit_enabled); wf.push(min_pos); wf.push(max_pos);
                wb.push(motor_enabled); wf.push(motor_speed); wf.push(max_motor_force);
                wf.push(spring_hertz); wf.push(spring_damping); wf.push(spring_target);
            }
            JointKind::Distance { length, hertz, damping } => {
                wf.push(length); wf.push(hertz); wf.push(damping);
            }
            JointKind::Rope { max_length } => { wf.push(max_length); }
            JointKind::Wheel {
                suspension_min, suspension_max, spring_hertz, spring_damping,
                motor_enabled, motor_speed, max_motor_torque,
            } => {
                wf.push(suspension_min); wf.push(suspension_max);
                wf.push(spring_hertz); wf.push(spring_damping);
                wb.push(motor_enabled); wf.push(motor_speed); wf.push(max_motor_torque);
            }
            JointKind::Gear { ratio } => { wf.push(ratio); }
            JointKind::Mouse { target, hertz, damping, max_force } => {
                wf.push(target.x); wf.push(target.y); wf.push(target.z);
                wf.push(hertz); wf.push(damping); wf.push(max_force);
            }
        }
    }

    pub fn param_counts(tag: u8) -> Option<(usize, usize)> {
        match tag {
            1 => Some((0, 0)),
            2 => Some((2, 0)),
            3 => Some((7, 2)),
            4 => Some((7, 2)),
            5 => Some((3, 0)),
            6 => Some((1, 0)),
            7 => Some((6, 1)),
            8 => Some((1, 0)),
            9 => Some((6, 0)),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn read_params(
        tag: u8, gen: u32, a: BodyId, b: BodyId,
        anchor_a: Vec3, anchor_b: Vec3, frame_a: Quat, frame_b: Quat,
        break_force: f32, break_torque: f32, broken: bool,
        fs: &[f32], bs: &[bool],
    ) -> Result<Self, PhysicsError> {
        let kind = match tag {
            1 => JointKind::Fixed,
            2 => JointKind::Ball { cone_limit: fs[0], twist_limit: fs[1] },
            3 => JointKind::Hinge {
                limit_enabled: bs[0], min_angle: fs[0], max_angle: fs[1],
                motor_enabled: bs[1], motor_speed: fs[2], max_motor_torque: fs[3],
                spring_hertz: fs[4], spring_damping: fs[5], spring_target: fs[6],
            },
            4 => JointKind::Slider {
                limit_enabled: bs[0], min_pos: fs[0], max_pos: fs[1],
                motor_enabled: bs[1], motor_speed: fs[2], max_motor_force: fs[3],
                spring_hertz: fs[4], spring_damping: fs[5], spring_target: fs[6],
            },
            5 => JointKind::Distance { length: fs[0], hertz: fs[1], damping: fs[2] },
            6 => JointKind::Rope { max_length: fs[0] },
            7 => JointKind::Wheel {
                suspension_min: fs[0], suspension_max: fs[1],
                spring_hertz: fs[2], spring_damping: fs[3],
                motor_enabled: bs[0], motor_speed: fs[4], max_motor_torque: fs[5],
            },
            8 => JointKind::Gear { ratio: fs[0] },
            9 => JointKind::Mouse {
                target: Vec3::new(fs[0], fs[1], fs[2]),
                hertz: fs[3], damping: fs[4], max_force: fs[5],
            },
            _ => return Err(PhysicsError::new("unknown joint kind in snapshot")),
        };
        Ok(Self {
            alive: true, gen, a, b, anchor_a, anchor_b, frame_a, frame_b, kind,
            break_force, break_torque, broken, accum_lin_impulse: 0.0, accum_ang_impulse: 0.0,
        })
    }
}

/// Solves all live, unbroken joints once per substep in canonical index order.
pub(crate) fn solve_joints(
    joints: &mut [JointSlot],
    bodies: &mut BodyStore,
    h: f32,
    broken_out: &mut Vec<u32>,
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
        j.accum_lin_impulse = 0.0;
        j.accum_ang_impulse = 0.0;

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
                solve_point_3dof(bodies, a, b, r_a, r_b, wb - wa, inv_h * 0.4, 0.0, j);
                solve_orientation_3dof(bodies, a, b, qa, qb, inv_h * 0.4, j);
            }
            JointKind::Ball { cone_limit, twist_limit } => {
                solve_point_3dof(bodies, a, b, r_a, r_b, wb - wa, inv_h * 0.25, 0.0, j);
                solve_cone_twist(bodies, a, b, qa, qb, cone_limit, twist_limit, inv_h * 0.15, j);
                // Mild joint friction dampens ragdoll limb oscillation so piles settle and sleep.
                let w_rel = bodies.ang_vel(b) - bodies.ang_vel(a);
                let wl = w_rel.length();
                if wl > 1e-4 {
                    let ax = w_rel / wl;
                    let m_ang = eff_ang_mass(bodies, a, b, ax);
                    let d_imp = (-wl * 0.15 * m_ang).clamp(-2.0 * h, 2.0 * h);
                    apply_ang_impulse(bodies, a, b, ax * d_imp, j);
                }
            }
            JointKind::Hinge {
                limit_enabled, min_angle, max_angle, motor_enabled, motor_speed,
                max_motor_torque, spring_hertz, spring_damping, spring_target,
            } => {
                solve_point_3dof(bodies, a, b, r_a, r_b, wb - wa, inv_h * 0.4, 0.0, j);
                let axis_a = qa * Vec3::X;
                let axis_b = qb * Vec3::X;
                // Align hinge axes using two perpendicular swing corrections.
                let err_ax = axis_a.cross(axis_b);
                let (u, v) = axis_a.basis();
                solve_ang_1dof(bodies, a, b, u, err_ax.dot(u) * inv_h * 0.35, 0.0, f32::MAX, j);
                solve_ang_1dof(bodies, a, b, v, err_ax.dot(v) * inv_h * 0.35, 0.0, f32::MAX, j);
                let angle = twist_angle(qa, qb, axis_a);
                if limit_enabled {
                    if angle < min_angle {
                        let bias = (angle - min_angle) * inv_h * 0.3;
                        solve_ang_1dof_clamped(bodies, a, b, axis_a, bias, true, j);
                    } else if angle > max_angle {
                        let bias = (angle - max_angle) * inv_h * 0.3;
                        solve_ang_1dof_clamped(bodies, a, b, axis_a, bias, false, j);
                    }
                }
                if spring_hertz > 0.0 {
                    let (stiff, damp) = spring_params(spring_hertz, spring_damping, h);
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
                solve_lin_1dof(bodies, a, b, r_a, r_b, u, diff.dot(u) * inv_h * 0.35, 0.0, f32::MAX, j);
                solve_lin_1dof(bodies, a, b, r_a, r_b, v, diff.dot(v) * inv_h * 0.35, 0.0, f32::MAX, j);
                solve_orientation_3dof(bodies, a, b, qa, qb, inv_h * 0.35, j);
                let pos = diff.dot(axis);
                if limit_enabled {
                    if pos < min_pos {
                        solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, axis, (pos - min_pos) * inv_h * 0.3, true, j);
                    } else if pos > max_pos {
                        solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, axis, (pos - max_pos) * inv_h * 0.3, false, j);
                    }
                }
                if spring_hertz > 0.0 {
                    let (stiff, damp) = spring_params(spring_hertz, spring_damping, h);
                    let err = pos - spring_target;
                    let vr = rel_vel_at(bodies, a, b, r_a, r_b).dot(axis);
                    let imp = -(stiff * err + damp * vr) * eff_lin_mass(bodies, a, b, r_a, r_b, axis) * h;
                    apply_lin_impulse(bodies, a, b, r_a, r_b, axis * imp, j);
                }
                if motor_enabled {
                    solve_lin_1dof(bodies, a, b, r_a, r_b, axis, 0.0, motor_speed, max_motor_force.max(0.0) * h, j);
                }
            }
            JointKind::Distance { length, hertz, damping } => {
                let d = wb - wa;
                let dist = d.length();
                if dist > 1e-6 {
                    let n = d / dist;
                    let err = dist - length.max(0.0);
                    if hertz > 0.0 {
                        let (stiff, damp) = spring_params(hertz, damping, h);
                        let vn = rel_vel_at(bodies, a, b, r_a, r_b).dot(n);
                        let imp = -(stiff * err + damp * vn) * eff_lin_mass(bodies, a, b, r_a, r_b, n) * h;
                        apply_lin_impulse(bodies, a, b, r_a, r_b, n * imp, j);
                    } else {
                        solve_lin_1dof(bodies, a, b, r_a, r_b, n, err * inv_h * 0.4, 0.0, f32::MAX, j);
                    }
                }
            }
            JointKind::Rope { max_length } => {
                let d = wb - wa;
                let dist = d.length();
                if dist > max_length.max(0.0) && dist > 1e-6 {
                    let n = d / dist;
                    let err = dist - max_length.max(0.0);
                    solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, n, err * inv_h * 0.4, false, j);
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
                solve_lin_1dof(bodies, a, b, r_a, r_b, steer, diff.dot(steer) * inv_h * 0.35, 0.0, f32::MAX, j);
                solve_lin_1dof(bodies, a, b, r_a, r_b, fwd, diff.dot(fwd) * inv_h * 0.35, 0.0, f32::MAX, j);
                let pos = diff.dot(susp);
                if pos < suspension_min {
                    solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, susp, (pos - suspension_min) * inv_h * 0.35, true, j);
                } else if pos > suspension_max {
                    solve_lin_1dof_clamped(bodies, a, b, r_a, r_b, susp, (pos - suspension_max) * inv_h * 0.35, false, j);
                }
                if spring_hertz > 0.0 {
                    let (stiff, damp) = spring_params(spring_hertz, spring_damping, h);
                    let vr = rel_vel_at(bodies, a, b, r_a, r_b).dot(susp);
                    let imp = -(stiff * pos + damp * vr) * eff_lin_mass(bodies, a, b, r_a, r_b, susp) * h;
                    apply_lin_impulse(bodies, a, b, r_a, r_b, susp * imp, j);
                }
                if motor_enabled {
                    solve_ang_1dof(bodies, a, b, steer, 0.0, motor_speed, max_motor_torque.max(0.0) * h, j);
                }
            }
            JointKind::Gear { ratio } => {
                let ax_a = qa * Vec3::X;
                let ax_b = qb * Vec3::X;
                let r = clean_f32(ratio, 1.0);
                let wa_v = bodies.ang_vel(a);
                let wb_v = bodies.ang_vel(b);
                let c = wb_v.dot(ax_b) - r * wa_v.dot(ax_a);
                let k = bodies.apply_world_inv_inertia(b, ax_b).dot(ax_b)
                    + r * r * bodies.apply_world_inv_inertia(a, ax_a).dot(ax_a);
                if k > 1e-10 {
                    let imp = -c / k;
                    let ia = bodies.apply_world_inv_inertia(a, ax_a * (-r * imp));
                    let ib = bodies.apply_world_inv_inertia(b, ax_b * imp);
                    if bodies.inv_mass[a] > 0.0 {
                        bodies.wx[a] += ia.x; bodies.wy[a] += ia.y; bodies.wz[a] += ia.z;
                    }
                    if bodies.inv_mass[b] > 0.0 {
                        bodies.wx[b] += ib.x; bodies.wy[b] += ib.y; bodies.wz[b] += ib.z;
                    }
                    j.accum_ang_impulse += imp.abs();
                }
            }
            JointKind::Mouse { .. } => {}
        }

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
    let wp = bodies.pos(a) + r;
    let err = wp - target;
    let (stiff, damp) = spring_params(hertz.max(0.1), damping.max(0.1), h);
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

fn spring_params(hertz: f32, damping_ratio: f32, _h: f32) -> (f32, f32) {
    let omega = 2.0 * aero_math::PI * hertz.max(0.0);
    (omega * omega, 2.0 * damping_ratio.max(0.0) * omega)
}

#[inline]
fn rel_vel_at(b: &BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3) -> Vec3 {
    (b.vel(ib) + b.ang_vel(ib).cross(rb)) - (b.vel(ia) + b.ang_vel(ia).cross(ra))
}

fn eff_lin_mass(b: &BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3, axis: Vec3) -> f32 {
    let rna = ra.cross(axis);
    let rnb = rb.cross(axis);
    let k = b.inv_mass[ia] + b.inv_mass[ib]
        + b.apply_world_inv_inertia(ia, rna).dot(rna)
        + b.apply_world_inv_inertia(ib, rnb).dot(rnb);
    if k > 1e-10 { 1.0 / k } else { 0.0 }
}

fn eff_ang_mass(b: &BodyStore, ia: usize, ib: usize, axis: Vec3) -> f32 {
    let k = b.apply_world_inv_inertia(ia, axis).dot(axis)
        + b.apply_world_inv_inertia(ib, axis).dot(axis);
    if k > 1e-10 { 1.0 / k } else { 0.0 }
}

fn apply_lin_impulse(
    b: &mut BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3, imp: Vec3, j: &mut JointSlot,
) {
    let ma = b.inv_mass[ia];
    let mb = b.inv_mass[ib];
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

fn solve_point_3dof(
    b: &mut BodyStore, ia: usize, ib: usize, ra: Vec3, rb: Vec3,
    err: Vec3, bias_scale: f32, _target: f32, j: &mut JointSlot,
) {
    solve_lin_1dof(b, ia, ib, ra, rb, Vec3::X, err.x * bias_scale, 0.0, f32::MAX, j);
    solve_lin_1dof(b, ia, ib, ra, rb, Vec3::Y, err.y * bias_scale, 0.0, f32::MAX, j);
    solve_lin_1dof(b, ia, ib, ra, rb, Vec3::Z, err.z * bias_scale, 0.0, f32::MAX, j);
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

fn solve_ang_1dof(
    b: &mut BodyStore, ia: usize, ib: usize,
    axis: Vec3, bias: f32, target_w: f32, max_imp: f32, j: &mut JointSlot,
) {
    let m = eff_ang_mass(b, ia, ib, axis);
    let wn = (b.ang_vel(ib) - b.ang_vel(ia)).dot(axis);
    let imp = (-(wn - target_w + bias) * m).clamp(-max_imp, max_imp);
    apply_ang_impulse(b, ia, ib, axis * imp, j);
}

fn solve_ang_1dof_clamped(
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

fn solve_cone_twist(
    b: &mut BodyStore, ia: usize, ib: usize, qa: Quat, qb: Quat,
    cone_limit: f32, twist_limit: f32, bias_scale: f32, j: &mut JointSlot,
) {
    let axis_a = qa * Vec3::X;
    let axis_b = qb * Vec3::X;
    if cone_limit < aero_math::PI - 1e-4 {
        let d = axis_a.dot(axis_b).clamp(-1.0, 1.0);
        let angle = aero_math::acos(d);
        let limit = cone_limit.max(0.0) + 0.02;
        if angle > limit {
            let n = axis_a.cross(axis_b).normalize_or(axis_a.basis().0);
            let err = angle - limit;
            solve_ang_1dof_clamped(b, ia, ib, n, err * bias_scale, false, j);
        }
    }
    if twist_limit < aero_math::PI - 1e-4 {
        let tw = twist_angle(qa, qb, axis_a);
        let lim = twist_limit.max(0.0) + 0.02;
        if tw > lim {
            solve_ang_1dof_clamped(b, ia, ib, axis_a, (tw - lim) * bias_scale, false, j);
        } else if tw < -lim {
            solve_ang_1dof_clamped(b, ia, ib, axis_a, (tw + lim) * bias_scale, true, j);
        }
    }
}

fn twist_angle(qa: Quat, qb: Quat, axis_a: Vec3) -> f32 {
    let q_rel = (qb * qa.conjugate()).normalize();
    let proj = axis_a * q_rel.vector().dot(axis_a);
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
