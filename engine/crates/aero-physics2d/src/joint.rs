//! 2D joints (fixed, hinge, slider, distance, rope, wheel, gear, mouse) with breaking thresholds.

use crate::body::BodyStore2D;
use crate::types::{clean_f32, clean_nonneg, clean_vec2, rot2, BodyId2D, PhysicsError2D};
use aero_math::{sin_cos, Vec2};

#[derive(Clone, Copy, Debug)]
pub enum JointKind2D {
    Fixed { ref_angle: f32 },
    Hinge {
        limit_enabled: bool, min_angle: f32, max_angle: f32,
        motor_enabled: bool, motor_speed: f32, max_motor_torque: f32,
    },
    Slider {
        axis_a: Vec2,
        limit_enabled: bool, min_pos: f32, max_pos: f32,
        motor_enabled: bool, motor_speed: f32, max_motor_force: f32,
    },
    Distance { length: f32, hertz: f32, damping: f32 },
    Rope { max_length: f32 },
    Wheel {
        axis_a: Vec2, spring_hertz: f32, spring_damping: f32,
        motor_enabled: bool, motor_speed: f32, max_motor_torque: f32,
    },
    Gear { ratio: f32 },
    Mouse { target: Vec2, hertz: f32, damping: f32, max_force: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct JointDesc2D {
    pub a: BodyId2D, pub b: BodyId2D,
    pub anchor_a: Vec2, pub anchor_b: Vec2,
    pub kind: JointKind2D,
    pub break_force: f32, pub break_torque: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct JointSlot2D {
    pub alive: bool, pub gen: u32,
    pub a: BodyId2D, pub b: BodyId2D,
    pub anchor_a: Vec2, pub anchor_b: Vec2,
    pub kind: JointKind2D,
    pub break_force: f32, pub break_torque: f32,
    pub broken: bool,
    pub(crate) accum_lin_vec: Vec2,
    pub(crate) accum_ang: f32,
}

impl JointSlot2D {
    pub fn dead(gen: u32) -> Self {
        Self {
            alive: false, gen, a: BodyId2D::INVALID, b: BodyId2D::INVALID,
            anchor_a: Vec2::ZERO, anchor_b: Vec2::ZERO,
            kind: JointKind2D::Fixed { ref_angle: 0.0 },
            break_force: 0.0, break_torque: 0.0, broken: false,
            accum_lin_vec: Vec2::ZERO, accum_ang: 0.0,
        }
    }
    pub fn from_desc(d: &JointDesc2D, gen: u32) -> Self {
        Self {
            alive: true, gen, a: d.a, b: d.b,
            anchor_a: clean_vec2(d.anchor_a), anchor_b: clean_vec2(d.anchor_b),
            kind: d.kind,
            break_force: clean_nonneg(d.break_force, 0.0),
            break_torque: clean_nonneg(d.break_torque, 0.0),
            broken: false, accum_lin_vec: Vec2::ZERO, accum_ang: 0.0,
        }
    }
    pub fn tag(&self) -> u8 {
        match self.kind {
            JointKind2D::Fixed { .. } => 1,
            JointKind2D::Hinge { .. } => 2,
            JointKind2D::Slider { .. } => 3,
            JointKind2D::Distance { .. } => 4,
            JointKind2D::Rope { .. } => 5,
            JointKind2D::Wheel { .. } => 6,
            JointKind2D::Gear { .. } => 7,
            JointKind2D::Mouse { .. } => 8,
        }
    }
    pub fn write_params(&self, fs: &mut Vec<f32>, bs: &mut Vec<bool>) {
        fs.clear(); bs.clear();
        match self.kind {
            JointKind2D::Fixed { ref_angle } => fs.push(ref_angle),
            JointKind2D::Hinge {
                limit_enabled, min_angle, max_angle, motor_enabled, motor_speed, max_motor_torque,
            } => {
                bs.push(limit_enabled); bs.push(motor_enabled);
                fs.push(min_angle); fs.push(max_angle);
                fs.push(motor_speed); fs.push(max_motor_torque);
            }
            JointKind2D::Slider {
                axis_a, limit_enabled, min_pos, max_pos,
                motor_enabled, motor_speed, max_motor_force,
            } => {
                bs.push(limit_enabled); bs.push(motor_enabled);
                fs.push(axis_a.x); fs.push(axis_a.y);
                fs.push(min_pos); fs.push(max_pos);
                fs.push(motor_speed); fs.push(max_motor_force);
            }
            JointKind2D::Distance { length, hertz, damping } => {
                fs.push(length); fs.push(hertz); fs.push(damping);
            }
            JointKind2D::Rope { max_length } => fs.push(max_length),
            JointKind2D::Wheel {
                axis_a, spring_hertz, spring_damping, motor_enabled, motor_speed, max_motor_torque,
            } => {
                bs.push(motor_enabled);
                fs.push(axis_a.x); fs.push(axis_a.y); fs.push(spring_hertz); fs.push(spring_damping);
                fs.push(motor_speed); fs.push(max_motor_torque);
            }
            JointKind2D::Gear { ratio } => fs.push(ratio),
            JointKind2D::Mouse { target, hertz, damping, max_force } => {
                fs.push(target.x); fs.push(target.y); fs.push(hertz); fs.push(damping); fs.push(max_force);
            }
        }
    }
    pub fn param_counts(tag: u8) -> Option<(usize, usize)> {
        match tag {
            1 => Some((1, 0)), 2 => Some((4, 2)), 3 => Some((6, 2)), 4 => Some((3, 0)),
            5 => Some((1, 0)), 6 => Some((6, 1)), 7 => Some((1, 0)), 8 => Some((5, 0)),
            _ => None,
        }
    }
    pub fn read_params(
        tag: u8, gen: u32, a: BodyId2D, b: BodyId2D, anchor_a: Vec2, anchor_b: Vec2,
        break_force: f32, break_torque: f32, broken: bool, fs: &[f32], bs: &[bool],
    ) -> Result<Self, PhysicsError2D> {
        let kind = match tag {
            1 => JointKind2D::Fixed { ref_angle: fs[0] },
            2 => JointKind2D::Hinge {
                limit_enabled: bs[0], motor_enabled: bs[1],
                min_angle: fs[0], max_angle: fs[1], motor_speed: fs[2], max_motor_torque: fs[3],
            },
            3 => JointKind2D::Slider {
                limit_enabled: bs[0], motor_enabled: bs[1], axis_a: Vec2::new(fs[0], fs[1]),
                min_pos: fs[2], max_pos: fs[3], motor_speed: fs[4], max_motor_force: fs[5],
            },
            4 => JointKind2D::Distance { length: fs[0], hertz: fs[1], damping: fs[2] },
            5 => JointKind2D::Rope { max_length: fs[0] },
            6 => JointKind2D::Wheel {
                motor_enabled: bs[0], axis_a: Vec2::new(fs[0], fs[1]),
                spring_hertz: fs[2], spring_damping: fs[3], motor_speed: fs[4], max_motor_torque: fs[5],
            },
            7 => JointKind2D::Gear { ratio: fs[0] },
            8 => JointKind2D::Mouse {
                target: Vec2::new(fs[0], fs[1]), hertz: fs[2], damping: fs[3], max_force: fs[4],
            },
            _ => return Err(PhysicsError2D::new("unknown 2d joint kind")),
        };
        Ok(Self {
            alive: true, gen, a, b, anchor_a, anchor_b, kind,
            break_force, break_torque, broken, accum_lin_vec: Vec2::ZERO, accum_ang: 0.0,
        })
    }
}

#[allow(dead_code)]
pub(crate) fn solve_joints_2d(
    joints: &mut [JointSlot2D], bodies: &mut BodyStore2D, h: f32, broken_out: &mut Vec<u32>,
) {
    let inv_h = if h > 1e-8 { 1.0 / h } else { 0.0 };
    for (ji, j) in joints.iter_mut().enumerate() {
        if !j.alive || j.broken || !bodies.is_valid(j.a) { continue; }
        let a = j.a.index as usize;
        j.accum_lin_vec = Vec2::ZERO; j.accum_ang = 0.0;
        if let JointKind2D::Mouse { target, hertz, damping, max_force } = j.kind {
            if bodies.inv_mass[a] <= 0.0 { continue; }
            bodies.wake(a);
            let r = rot2(j.anchor_a, bodies.cos[a], bodies.sin[a]);
            let err = bodies.pos(a) + r - target;
            let om = 2.0 * aero_math::PI * hertz.max(0.1);
            let va = bodies.vel(a) + Vec2::new(-bodies.w[a] * r.y, bodies.w[a] * r.x);
            let mut imp = -(err * (om * om) + va * (2.0 * damping.max(0.1) * om)) * (h / bodies.inv_mass[a]);
            let max_i = max_force.max(0.0) * h;
            if max_i > 0.0 { imp = imp.clamp_length(max_i); }
            bodies.vx[a] += imp.x * bodies.inv_mass[a];
            bodies.vy[a] += imp.y * bodies.inv_mass[a];
            bodies.w[a] += r.cross(imp) * bodies.inv_inertia[a];
            j.accum_lin_vec += imp;
            continue;
        }
        if !bodies.is_valid(j.b) { continue; }
        let b = j.b.index as usize;
        if bodies.is_asleep(a) && bodies.is_asleep(b) { continue; }
        if bodies.inv_mass[a] <= 0.0 && bodies.inv_mass[b] <= 0.0 { continue; }
        let ra = rot2(j.anchor_a, bodies.cos[a], bodies.sin[a]);
        let rb = rot2(j.anchor_b, bodies.cos[b], bodies.sin[b]);
        let wa = bodies.pos(a) + ra;
        let wb = bodies.pos(b) + rb;
        let diff = wb - wa;
        match j.kind {
            JointKind2D::Fixed { ref_angle } => {
                lin_1d(bodies, a, b, ra, rb, Vec2::X, diff.x * inv_h * 0.4, 0.0, f32::MAX, j);
                lin_1d(bodies, a, b, ra, rb, Vec2::Y, diff.y * inv_h * 0.4, 0.0, f32::MAX, j);
                let err = wrap_angle((bodies.angle[b] - bodies.angle[a]) - ref_angle);
                ang_1d(bodies, a, b, err * inv_h * 0.4, 0.0, f32::MAX, j);
            }
            JointKind2D::Hinge {
                limit_enabled, min_angle, max_angle, motor_enabled, motor_speed, max_motor_torque,
            } => {
                lin_1d(bodies, a, b, ra, rb, Vec2::X, diff.x * inv_h * 0.4, 0.0, f32::MAX, j);
                lin_1d(bodies, a, b, ra, rb, Vec2::Y, diff.y * inv_h * 0.4, 0.0, f32::MAX, j);
                if motor_enabled {
                    ang_1d(bodies, a, b, 0.0, motor_speed, max_motor_torque.max(0.0) * h, j);
                }
                if limit_enabled {
                    let ang = wrap_angle(bodies.angle[b] - bodies.angle[a]);
                    if ang < min_angle {
                        ang_clamped(bodies, a, b, (ang - min_angle) * inv_h * 0.45, true, j);
                    } else if ang > max_angle {
                        ang_clamped(bodies, a, b, (ang - max_angle) * inv_h * 0.45, false, j);
                    }
                }
            }
            JointKind2D::Slider {
                axis_a, limit_enabled, min_pos, max_pos,
                motor_enabled, motor_speed, max_motor_force,
            } => {
                let (s, c) = sin_cos(bodies.angle[a]);
                let ax = rot2(axis_a.normalize_or(Vec2::X), c, s);
                let perp = ax.perp();
                lin_1d(bodies, a, b, ra, rb, perp, diff.dot(perp) * inv_h * 0.35, 0.0, f32::MAX, j);
                let ang_err = wrap_angle(bodies.angle[b] - bodies.angle[a]);
                ang_1d(bodies, a, b, ang_err * inv_h * 0.35, 0.0, f32::MAX, j);
                if motor_enabled {
                    lin_1d(bodies, a, b, ra, rb, ax, 0.0, motor_speed, max_motor_force.max(0.0) * h, j);
                }
                let pos = diff.dot(ax);
                if limit_enabled {
                    if pos < min_pos {
                        let bias = (pos - min_pos) * inv_h * 0.45;
                        lin_clamped(bodies, a, b, ra, rb, ax, bias, true, j);
                    } else if pos > max_pos {
                        let bias = (pos - max_pos) * inv_h * 0.45;
                        lin_clamped(bodies, a, b, ra, rb, ax, bias, false, j);
                    }
                }
            }
            JointKind2D::Distance { length, hertz, damping } => {
                let dist = diff.length();
                if dist > 1e-6 {
                    let n = diff / dist;
                    let err = dist - length.max(0.0);
                    if hertz > 0.0 {
                        let om = 2.0 * aero_math::PI * hertz;
                        let vn = rel_v(bodies, a, b, ra, rb).dot(n);
                        let m = eff_m(bodies, a, b, ra, rb, n);
                        let imp = -(om * om * err + 2.0 * damping.max(0.0) * om * vn) * m * h;
                        apply_lin(bodies, a, b, ra, rb, n * imp, j);
                    } else {
                        lin_1d(bodies, a, b, ra, rb, n, err * inv_h * 0.4, 0.0, f32::MAX, j);
                    }
                }
            }
            JointKind2D::Rope { max_length } => {
                let dist = diff.length();
                if dist > max_length.max(0.0) && dist > 1e-6 {
                    let bias = (dist - max_length.max(0.0)) * inv_h * 0.4;
                    lin_clamped(bodies, a, b, ra, rb, diff / dist, bias, false, j);
                }
            }
            JointKind2D::Wheel {
                axis_a, spring_hertz, spring_damping, motor_enabled, motor_speed, max_motor_torque,
            } => {
                let ax = rot2(axis_a.normalize_or(Vec2::Y), bodies.cos[a], bodies.sin[a]);
                let perp = ax.perp();
                lin_1d(bodies, a, b, ra, rb, perp, diff.dot(perp) * inv_h * 0.35, 0.0, f32::MAX, j);
                let pos = diff.dot(ax);
                if spring_hertz > 0.0 {
                    let om = 2.0 * aero_math::PI * spring_hertz;
                    let vn = rel_v(bodies, a, b, ra, rb).dot(ax);
                    let m = eff_m(bodies, a, b, ra, rb, ax);
                    let imp = -(om * om * pos + 2.0 * spring_damping.max(0.0) * om * vn) * m * h;
                    apply_lin(bodies, a, b, ra, rb, ax * imp, j);
                }
                if motor_enabled { ang_1d(bodies, a, b, 0.0, motor_speed, max_motor_torque.max(0.0) * h, j); }
            }
            JointKind2D::Gear { ratio } => {
                let r = clean_f32(ratio, 1.0);
                let c = bodies.w[b] - r * bodies.w[a];
                let k = bodies.inv_inertia[b] + r * r * bodies.inv_inertia[a];
                if k > 1e-10 {
                    let imp = -c / k;
                    if bodies.inv_mass[a] > 0.0 { bodies.w[a] -= r * imp * bodies.inv_inertia[a]; }
                    if bodies.inv_mass[b] > 0.0 { bodies.w[b] += imp * bodies.inv_inertia[b]; }
                    j.accum_ang += imp.abs();
                }
            }
            JointKind2D::Mouse { .. } => {}
        }
        if (j.break_force > 0.0 && j.accum_lin_vec.length() * inv_h > j.break_force)
            || (j.break_torque > 0.0 && j.accum_ang * inv_h > j.break_torque)
        {
            j.broken = true;
            broken_out.push(ji as u32);
            bodies.wake(a); bodies.wake(b);
        }
    }
}

fn wrap_angle(mut a: f32) -> f32 {
    while a > aero_math::PI { a -= aero_math::TAU; }
    while a < -aero_math::PI { a += aero_math::TAU; }
    a
}
fn rel_v(b: &BodyStore2D, a: usize, b_i: usize, ra: Vec2, rb: Vec2) -> Vec2 {
    (b.vel(b_i) + Vec2::new(-b.w[b_i] * rb.y, b.w[b_i] * rb.x))
        - (b.vel(a) + Vec2::new(-b.w[a] * ra.y, b.w[a] * ra.x))
}
fn eff_m(b: &BodyStore2D, a: usize, bi: usize, ra: Vec2, rb: Vec2, ax: Vec2) -> f32 {
    let rna = ra.cross(ax); let rnb = rb.cross(ax);
    let k = b.inv_mass[a] + b.inv_mass[bi] + rna * rna * b.inv_inertia[a] + rnb * rnb * b.inv_inertia[bi];
    if k > 1e-10 { 1.0 / k } else { 0.0 }
}
fn apply_lin(b: &mut BodyStore2D, a: usize, bi: usize, ra: Vec2, rb: Vec2, imp: Vec2, j: &mut JointSlot2D) {
    if b.inv_mass[a] > 0.0 {
        b.vx[a] -= imp.x * b.inv_mass[a]; b.vy[a] -= imp.y * b.inv_mass[a];
        b.w[a] -= ra.cross(imp) * b.inv_inertia[a];
    }
    if b.inv_mass[bi] > 0.0 {
        b.vx[bi] += imp.x * b.inv_mass[bi]; b.vy[bi] += imp.y * b.inv_mass[bi];
        b.w[bi] += rb.cross(imp) * b.inv_inertia[bi];
    }
    j.accum_lin_vec += imp;
}
#[allow(clippy::too_many_arguments)]
fn lin_1d(
    b: &mut BodyStore2D, a: usize, bi: usize, ra: Vec2, rb: Vec2,
    ax: Vec2, bias: f32, tv: f32, max_i: f32, j: &mut JointSlot2D,
) {
    let vn = rel_v(b, a, bi, ra, rb).dot(ax);
    let imp = (-(vn - tv + bias) * eff_m(b, a, bi, ra, rb, ax)).clamp(-max_i, max_i);
    apply_lin(b, a, bi, ra, rb, ax * imp, j);
}
#[allow(clippy::too_many_arguments)]
fn lin_clamped(
    b: &mut BodyStore2D, a: usize, bi: usize, ra: Vec2, rb: Vec2,
    ax: Vec2, bias: f32, pos: bool, j: &mut JointSlot2D,
) {
    let raw = -(rel_v(b, a, bi, ra, rb).dot(ax) + bias) * eff_m(b, a, bi, ra, rb, ax);
    let imp = if pos { raw.max(0.0) } else { raw.min(0.0) };
    if imp != 0.0 { apply_lin(b, a, bi, ra, rb, ax * imp, j); }
}
fn ang_1d(b: &mut BodyStore2D, a: usize, bi: usize, bias: f32, tw: f32, max_i: f32, j: &mut JointSlot2D) {
    let k = b.inv_inertia[a] + b.inv_inertia[bi];
    if k <= 1e-10 { return; }
    let imp = (-(b.w[bi] - b.w[a] - tw + bias) / k).clamp(-max_i, max_i);
    if b.inv_mass[a] > 0.0 { b.w[a] -= imp * b.inv_inertia[a]; }
    if b.inv_mass[bi] > 0.0 { b.w[bi] += imp * b.inv_inertia[bi]; }
    j.accum_ang += imp.abs();
}
fn ang_clamped(b: &mut BodyStore2D, a: usize, bi: usize, bias: f32, pos: bool, j: &mut JointSlot2D) {
    let k = b.inv_inertia[a] + b.inv_inertia[bi];
    if k <= 1e-10 { return; }
    let raw = -(b.w[bi] - b.w[a] + bias) / k;
    let imp = if pos { raw.max(0.0) } else { raw.min(0.0) };
    if b.inv_mass[a] > 0.0 { b.w[a] -= imp * b.inv_inertia[a]; }
    if b.inv_mass[bi] > 0.0 { b.w[bi] += imp * b.inv_inertia[bi]; }
    j.accum_ang += imp.abs();
}
