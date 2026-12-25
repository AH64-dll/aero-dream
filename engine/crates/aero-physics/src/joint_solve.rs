//! Parallel union-find solver for non-ball joints (fixed, hinge, slider, distance, rope,
//! wheel, gear) plus sequential mouse joints. Independent connected components run across
//! cores with bit-identical results for any thread count.

use crate::body::BodyStore;
use crate::joint::{JointKind, JointSlot};
use crate::joint_ball::twist_angle;
use crate::types::clean_f32;
use crate::world_step::SyncMutPtr;
use aero_jobs::Pool;
use aero_math::{Quat, Vec3};

const PIECE: usize = 128;
const MAX_LIN_BIAS: f32 = 1.2;
const MAX_ANG_BIAS: f32 = 0.6;

#[derive(Clone, Copy, Default)]
struct Lane {
    joint: u32,
    a: u32,
    b: u32,
    ma: f32,
    mb: f32,
    ra: Vec3,
    rb: Vec3,
    qa: Quat,
    qb: Quat,
    lin: Vec3,
    ang: Vec3,
}

struct View<'a> {
    bodies: &'a BodyStore,
    v: [SyncMutPtr<f32>; 6],
    p: [SyncMutPtr<f32>; 13],
}

impl<'a> View<'a> {
    fn new(b: &'a mut BodyStore) -> Self {
        let v = [&mut b.vx, &mut b.vy, &mut b.vz, &mut b.wx, &mut b.wy, &mut b.wz]
            .map(|c| SyncMutPtr(c.as_mut_ptr()));
        let p = [
            &mut b.px, &mut b.py, &mut b.pz, &mut b.dpx, &mut b.dpy, &mut b.dpz,
            &mut b.dqx, &mut b.dqy, &mut b.dqz, &mut b.qx, &mut b.qy, &mut b.qz, &mut b.qw,
        ].map(|c| SyncMutPtr(c.as_mut_ptr()));
        View { bodies: b, v, p }
    }

    #[inline] fn get3(&self, cols: &[SyncMutPtr<f32>], k: usize, i: u32) -> Vec3 {
        unsafe {
            Vec3::new(
                *cols[k].get().add(i as usize),
                *cols[k + 1].get().add(i as usize),
                *cols[k + 2].get().add(i as usize),
            )
        }
    }
    #[inline] fn add3(&self, cols: &[SyncMutPtr<f32>], k: usize, i: u32, by: Vec3) {
        unsafe {
            *cols[k].get().add(i as usize) += by.x;
            *cols[k + 1].get().add(i as usize) += by.y;
            *cols[k + 2].get().add(i as usize) += by.z;
        }
    }
    #[inline] fn vel(&self, i: u32) -> Vec3 { self.get3(&self.v, 0, i) }
    #[inline] fn spin(&self, i: u32) -> Vec3 { self.get3(&self.v, 3, i) }
    #[inline] fn pos(&self, i: u32) -> Vec3 { self.get3(&self.p, 0, i) }
    #[inline] fn rot(&self, i: u32) -> Quat {
        unsafe {
            let u = i as usize;
            Quat::new(
                *self.p[9].get().add(u), *self.p[10].get().add(u),
                *self.p[11].get().add(u), *self.p[12].get().add(u),
            )
        }
    }
    #[inline] fn turn(&self, i: u32, by: Vec3) {
        let q = self.rot(i).integrate(by, 1.0);
        unsafe {
            let u = i as usize;
            *self.p[9].get().add(u) = q.x;
            *self.p[10].get().add(u) = q.y;
            *self.p[11].get().add(u) = q.z;
            *self.p[12].get().add(u) = q.w;
        }
        self.add3(&self.p, 6, i, by);
    }
    #[inline] fn give(&self, i: u32, m: f32, t: Vec3) -> Vec3 {
        if m > 0.0 { self.bodies.apply_world_inv_inertia(i as usize, t) } else { Vec3::ZERO }
    }
    #[inline] fn rel_v(&self, l: &Lane) -> Vec3 {
        (self.vel(l.b) + self.spin(l.b).cross(l.rb))
            - (self.vel(l.a) + self.spin(l.a).cross(l.ra))
    }
    #[inline] fn eff_lin(&self, l: &Lane, ax: Vec3) -> f32 {
        let rna = l.ra.cross(ax);
        let rnb = l.rb.cross(ax);
        let k = l.ma + l.mb
            + self.give(l.a, l.ma, rna).dot(rna)
            + self.give(l.b, l.mb, rnb).dot(rnb);
        if k > 1e-10 { 1.0 / k } else { 0.0 }
    }
    #[inline] fn eff_ang(&self, l: &Lane, ax: Vec3) -> f32 {
        let k = self.give(l.a, l.ma, ax).dot(ax) + self.give(l.b, l.mb, ax).dot(ax);
        if k > 1e-10 { 1.0 / k } else { 0.0 }
    }
    #[inline] fn push_lin(&self, l: &mut Lane, imp: Vec3) {
        if l.ma > 0.0 {
            self.add3(&self.v, 0, l.a, imp * -l.ma);
            self.add3(&self.v, 3, l.a, -self.give(l.a, l.ma, l.ra.cross(imp)));
        }
        if l.mb > 0.0 {
            self.add3(&self.v, 0, l.b, imp * l.mb);
            self.add3(&self.v, 3, l.b, self.give(l.b, l.mb, l.rb.cross(imp)));
        }
        l.lin += imp;
    }
    #[inline] fn push_ang(&self, l: &mut Lane, imp: Vec3) {
        if l.ma > 0.0 {
            self.add3(&self.v, 3, l.a, -self.give(l.a, l.ma, imp));
        }
        if l.mb > 0.0 {
            self.add3(&self.v, 3, l.b, self.give(l.b, l.mb, imp));
        }
        l.ang += imp;
    }
}

/// All non-ball, non-mouse joints grouped into thread-safe independent components.
#[derive(Default)]
pub(crate) struct OtherJoints {
    lanes: Vec<Lane>,
    ends: Vec<u32>,
    parent: Vec<u32>,
    group: Vec<u32>,
    starts: Vec<u32>,
    unsorted: Vec<Lane>,
    mouse: Vec<u32>,
}

impl OtherJoints {
    pub fn is_empty(&self) -> bool { self.lanes.is_empty() && self.mouse.is_empty() }

    fn root(&mut self, mut i: u32) -> u32 {
        while self.parent[i as usize] != i {
            self.parent[i as usize] = self.parent[self.parent[i as usize] as usize];
            i = self.parent[i as usize];
        }
        i
    }

    pub fn gather(&mut self, joints: &[JointSlot], bodies: &BodyStore) {
        self.lanes.clear();
        self.ends.clear();
        self.unsorted.clear();
        self.mouse.clear();
        self.parent.resize(bodies.len(), 0);
        self.group.resize(bodies.len(), 0);
        for (i, j) in joints.iter().enumerate() {
            if !j.alive || j.broken || matches!(j.kind, JointKind::Ball { .. }) { continue; }
            if !bodies.is_valid(j.a) { continue; }
            if matches!(j.kind, JointKind::Mouse { .. }) {
                self.mouse.push(i as u32);
                continue;
            }
            if !bodies.is_valid(j.b) { continue; }
            let (a, b) = (j.a.index as usize, j.b.index as usize);
            let (ma, mb) = (bodies.inv_mass[a], bodies.inv_mass[b]);
            if a == b || (bodies.is_asleep(a) && bodies.is_asleep(b)) || (ma <= 0.0 && mb <= 0.0) {
                continue;
            }
            self.unsorted.push(Lane {
                joint: i as u32, a: a as u32, b: b as u32, ma, mb, ..Lane::default()
            });
            for k in [a, b] {
                self.parent[k] = k as u32;
                self.group[k] = u32::MAX;
            }
        }
        for i in 0..self.unsorted.len() {
            let l = self.unsorted[i];
            if l.ma > 0.0 && l.mb > 0.0 {
                let (a, b) = (self.root(l.a), self.root(l.b));
                self.parent[a.max(b) as usize] = a.min(b);
            }
        }
        self.starts.clear();
        for i in 0..self.unsorted.len() {
            let l = self.unsorted[i];
            let r = self.root(if l.ma > 0.0 { l.a } else { l.b }) as usize;
            if self.group[r] == u32::MAX {
                self.group[r] = self.starts.len() as u32;
                self.starts.push(0);
            }
            self.starts[self.group[r] as usize] += 1;
        }
        let mut at = 0u32;
        for start in &mut self.starts {
            (*start, at) = (at, at + *start);
            if at as usize >= self.ends.last().map_or(0, |e| *e as usize) + PIECE {
                self.ends.push(at);
            }
        }
        if self.ends.last() != Some(&at) && at > 0 {
            self.ends.push(at);
        }
        self.lanes.resize(at as usize, Lane::default());
        for i in 0..self.unsorted.len() {
            let l = self.unsorted[i];
            let r = self.root(if l.ma > 0.0 { l.a } else { l.b }) as usize;
            let to = &mut self.starts[self.group[r] as usize];
            self.lanes[*to as usize] = l;
            *to += 1;
        }
    }

    fn each(&mut self, pool: &Pool, work: impl Fn(&mut [Lane]) + Sync) {
        if self.ends.is_empty() { return; }
        let (lanes, ends) = (SyncMutPtr(self.lanes.as_mut_ptr()), &self.ends);
        pool.run(ends.len(), 1, &|range| {
            for i in range {
                let lo = if i == 0 { 0 } else { ends[i - 1] as usize };
                let hi = ends[i] as usize;
                work(unsafe { std::slice::from_raw_parts_mut(lanes.get().add(lo), hi - lo) });
            }
        });
    }

    /// Updates anchors/frames in parallel and optionally repairs drift after integration.
    pub fn moved(&mut self, pool: &Pool, joints: &[JointSlot], bodies: &mut BodyStore, repair: bool) {
        let view = View::new(bodies);
        let view = &view;
        self.each(pool, |lanes| {
            for l in lanes {
                let j = &joints[l.joint as usize];
                if repair { repair_lane(l, view, j); }
                let (rot_a, rot_b) = (view.rot(l.a), view.rot(l.b));
                l.ra = rot_a * j.anchor_a;
                l.rb = rot_b * j.anchor_b;
                l.qa = (rot_a * j.frame_a).normalize();
                l.qb = (rot_b * j.frame_b).normalize();
            }
        });
    }

    /// Solves motors/springs once and geometric constraints `iters` times per substep.
    pub fn solve(&mut self, pool: &Pool, joints: &mut [JointSlot], bodies: &mut BodyStore, h: f32) {
        for &ji in &self.mouse {
            let j = &mut joints[ji as usize];
            if let JointKind::Mouse { target, hertz, damping, max_force } = j.kind {
                if bodies.is_valid(j.a) {
                    solve_mouse(bodies, j.a.index as usize, j.anchor_a, target, hertz, damping, max_force, h, j);
                }
            }
        }
        let inv_h = if h > 1e-8 { 1.0 / h } else { 0.0 };
        let jref = &*joints;
        let view = View::new(bodies);
        let view = &view;
        self.each(pool, |lanes| {
            // Apply springs & motors once per substep, then 2 iterations of hard constraints
            // so 100-link chains and bridges stay tightly coupled without doubling stiffness.
            for l in lanes.iter_mut() {
                solve_lane(l, view, &jref[l.joint as usize], h, inv_h, true);
            }
            for l in lanes.iter_mut() {
                solve_lane(l, view, &jref[l.joint as usize], h, inv_h, false);
            }
        });
    }

    /// Breaks overloaded joints in deterministic sorted index order.
    pub fn break_some(&self, joints: &mut [JointSlot], bodies: &mut BodyStore, dt: f32, broken: &mut Vec<u32>) {
        let before = broken.len();
        for l in &self.lanes {
            let j = &mut joints[l.joint as usize];
            j.accum_lin_impulse += l.lin;
            j.accum_ang_impulse += l.ang;
            let force = j.accum_lin_impulse.length() / dt;
            let torque = j.accum_ang_impulse.length() / dt;
            if (j.break_force > 0.0 && force > j.break_force)
                || (j.break_torque > 0.0 && torque > j.break_torque)
            {
                j.broken = true;
                broken.push(l.joint);
                bodies.wake(l.a as usize);
                bodies.wake(l.b as usize);
            }
        }
        broken[before..].sort_unstable();
    }
}

/// Legacy single-threaded helper retained for callers outside `World::step`.
#[allow(dead_code)]
pub(crate) fn solve_joints(
    joints: &mut [JointSlot], bodies: &mut BodyStore, h: f32,
    broken_out: &mut Vec<u32>, check_break: Option<f32>,
) {
    let mut oj = OtherJoints::default();
    oj.gather(joints, bodies);
    let pool = Pool::new(1);
    oj.moved(&pool, joints, bodies, false);
    oj.solve(&pool, joints, bodies, h);
    if let Some(dt) = check_break { oj.break_some(joints, bodies, dt, broken_out); }
}

fn lin_1d(v: &View, l: &mut Lane, ax: Vec3, bias: f32, tv: f32, max_imp: f32) {
    let m = v.eff_lin(l, ax);
    let vn = v.rel_v(l).dot(ax);
    let imp = (-(vn - tv + bias) * m).clamp(-max_imp, max_imp);
    v.push_lin(l, ax * imp);
}

fn lin_clamped(v: &View, l: &mut Lane, ax: Vec3, bias: f32, push_pos: bool) {
    let m = v.eff_lin(l, ax);
    let raw = -(v.rel_v(l).dot(ax) + bias) * m;
    let imp = if push_pos { raw.max(0.0) } else { raw.min(0.0) };
    if imp != 0.0 { v.push_lin(l, ax * imp); }
}

fn ang_1d(v: &View, l: &mut Lane, ax: Vec3, bias: f32, tw: f32, max_imp: f32) {
    let m = v.eff_ang(l, ax);
    let wn = (v.spin(l.b) - v.spin(l.a)).dot(ax);
    let imp = (-(wn - tw + bias) * m).clamp(-max_imp, max_imp);
    v.push_ang(l, ax * imp);
}

fn ang_clamped(v: &View, l: &mut Lane, ax: Vec3, bias: f32, push_pos: bool) {
    let m = v.eff_ang(l, ax);
    let raw = -((v.spin(l.b) - v.spin(l.a)).dot(ax) + bias) * m;
    let imp = if push_pos { raw.max(0.0) } else { raw.min(0.0) };
    if imp != 0.0 { v.push_ang(l, ax * imp); }
}

fn pt_3dof(v: &View, l: &mut Lane, err: Vec3, bs: f32) {
    lin_1d(v, l, Vec3::X, err.x * bs, 0.0, f32::MAX);
    lin_1d(v, l, Vec3::Y, err.y * bs, 0.0, f32::MAX);
    lin_1d(v, l, Vec3::Z, err.z * bs, 0.0, f32::MAX);
}

fn ori_3dof(v: &View, l: &mut Lane, bs: f32) {
    let mut dq = l.qb * l.qa.conjugate();
    if dq.w < 0.0 { dq = Quat::new(-dq.x, -dq.y, -dq.z, -dq.w); }
    let e = dq.vector() * 2.0;
    ang_1d(v, l, Vec3::X, e.x * bs, 0.0, f32::MAX);
    ang_1d(v, l, Vec3::Y, e.y * bs, 0.0, f32::MAX);
    ang_1d(v, l, Vec3::Z, e.z * bs, 0.0, f32::MAX);
}

fn spring_params(hz: f32, damp: f32) -> (f32, f32) {
    let om = 2.0 * aero_math::PI * hz.max(0.0);
    (om * om, 2.0 * damp.max(0.0) * om)
}

fn solve_lane(l: &mut Lane, v: &View, j: &JointSlot, h: f32, inv_h: f32, with_drive: bool) {
    let diff = (v.pos(l.b) + l.rb) - (v.pos(l.a) + l.ra);
    match j.kind {
        JointKind::Fixed => {
            pt_3dof(v, l, diff, inv_h * 0.25);
            ori_3dof(v, l, inv_h * 0.25);
        }
        JointKind::Hinge {
            limit_enabled, min_angle, max_angle, motor_enabled, motor_speed,
            max_motor_torque, spring_hertz, spring_damping, spring_target,
        } => {
            pt_3dof(v, l, diff, inv_h * 0.25);
            let axis_a = l.qa * Vec3::X;
            let err_ax = axis_a.cross(l.qb * Vec3::X);
            let (u, w) = axis_a.basis();
            ang_1d(v, l, u, err_ax.dot(u) * inv_h * 0.2, 0.0, f32::MAX);
            ang_1d(v, l, w, err_ax.dot(w) * inv_h * 0.2, 0.0, f32::MAX);
            let angle = twist_angle(l.qa, l.qb, axis_a);
            if limit_enabled {
                if angle < min_angle {
                    ang_clamped(v, l, axis_a, ((angle - min_angle) * inv_h * 0.2).max(-MAX_ANG_BIAS), true);
                } else if angle > max_angle {
                    ang_clamped(v, l, axis_a, ((angle - max_angle) * inv_h * 0.2).min(MAX_ANG_BIAS), false);
                }
            }
            if with_drive && spring_hertz > 0.0 {
                let (stiff, damp) = spring_params(spring_hertz, spring_damping);
                let wr = (v.spin(l.b) - v.spin(l.a)).dot(axis_a);
                let imp = -(stiff * (angle - spring_target) + damp * wr) * v.eff_ang(l, axis_a) * h;
                v.push_ang(l, axis_a * imp);
            }
            if with_drive && motor_enabled {
                ang_1d(v, l, axis_a, 0.0, motor_speed, max_motor_torque.max(0.0) * h);
            }
        }
        JointKind::Slider {
            limit_enabled, min_pos, max_pos, motor_enabled, motor_speed,
            max_motor_force, spring_hertz, spring_damping, spring_target,
        } => {
            let axis = l.qa * Vec3::X;
            let (u, w) = axis.basis();
            lin_1d(v, l, u, diff.dot(u) * inv_h * 0.25, 0.0, f32::MAX);
            lin_1d(v, l, w, diff.dot(w) * inv_h * 0.25, 0.0, f32::MAX);
            ori_3dof(v, l, inv_h * 0.25);
            let pos = diff.dot(axis);
            if limit_enabled {
                if pos < min_pos {
                    lin_clamped(v, l, axis, ((pos - min_pos) * inv_h * 0.2).max(-MAX_LIN_BIAS), true);
                } else if pos > max_pos {
                    lin_clamped(v, l, axis, ((pos - max_pos) * inv_h * 0.2).min(MAX_LIN_BIAS), false);
                }
            }
            if with_drive && spring_hertz > 0.0 {
                let (stiff, damp) = spring_params(spring_hertz, spring_damping);
                let vr = v.rel_v(l).dot(axis);
                let imp = -(stiff * (pos - spring_target) + damp * vr) * v.eff_lin(l, axis) * h;
                v.push_lin(l, axis * imp);
            }
            if with_drive && motor_enabled {
                lin_1d(v, l, axis, 0.0, motor_speed, max_motor_force.max(0.0) * h);
            }
        }
        JointKind::Distance { length, hertz, damping } => {
            let dist = diff.length();
            if dist > 1e-6 {
                let n = diff / dist;
                let err = dist - length.max(0.0);
                if hertz > 0.0 {
                    if with_drive {
                        let (stiff, damp) = spring_params(hertz, damping);
                        let vn = v.rel_v(l).dot(n);
                        let imp = -(stiff * err + damp * vn) * v.eff_lin(l, n) * h;
                        v.push_lin(l, n * imp);
                    }
                } else {
                    lin_1d(v, l, n, err * inv_h * 0.25, 0.0, f32::MAX);
                }
            }
        }
        JointKind::Rope { max_length } => {
            let dist = diff.length();
            let ml = max_length.max(0.0);
            if dist > ml && dist > 1e-6 {
                lin_clamped(v, l, diff / dist, ((dist - ml) * inv_h * 0.25).min(MAX_LIN_BIAS), false);
            }
        }
        JointKind::Wheel {
            suspension_min, suspension_max, spring_hertz, spring_damping,
            motor_enabled, motor_speed, max_motor_torque,
        } => {
            let (susp, steer, fwd) = (l.qa * Vec3::Y, l.qa * Vec3::X, l.qa * Vec3::Z);
            lin_1d(v, l, steer, diff.dot(steer) * inv_h * 0.25, 0.0, f32::MAX);
            lin_1d(v, l, fwd, diff.dot(fwd) * inv_h * 0.25, 0.0, f32::MAX);
            let pos = diff.dot(susp);
            if pos < suspension_min {
                lin_clamped(v, l, susp, (pos - suspension_min) * inv_h * 0.25, true);
            } else if pos > suspension_max {
                lin_clamped(v, l, susp, (pos - suspension_max) * inv_h * 0.25, false);
            }
            if with_drive && spring_hertz > 0.0 {
                let (stiff, damp) = spring_params(spring_hertz, spring_damping);
                let vr = v.rel_v(l).dot(susp);
                let imp = -(stiff * pos + damp * vr) * v.eff_lin(l, susp) * h;
                v.push_lin(l, susp * imp);
            }
            if with_drive && motor_enabled {
                ang_1d(v, l, steer, 0.0, motor_speed, max_motor_torque.max(0.0) * h);
            }
        }
        JointKind::Gear { ratio } if with_drive => {
            let (ax_a, ax_b, r) = (l.qa * Vec3::X, l.qb * Vec3::X, clean_f32(ratio, 1.0));
            let c = v.spin(l.b).dot(ax_b) - r * v.spin(l.a).dot(ax_a);
            let k = v.give(l.b, l.mb, ax_b).dot(ax_b) + r * r * v.give(l.a, l.ma, ax_a).dot(ax_a);
            if k > 1e-10 {
                let imp = -c / k;
                if l.ma > 0.0 { v.add3(&v.v, 3, l.a, v.give(l.a, l.ma, ax_a * (-r * imp))); }
                if l.mb > 0.0 { v.add3(&v.v, 3, l.b, v.give(l.b, l.mb, ax_b * imp)); }
                l.ang += ax_b * imp;
            }
        }
        _ => {}
    }
}

/// Pure positional repair after integration for stiff joints so long chains never sag apart.
fn repair_lane(l: &Lane, v: &View, j: &JointSlot) {
    let (ma, mb) = (l.ma, l.mb);
    let sum = ma + mb;
    if sum <= 0.0 { return; }
    let (ra, rb) = (v.rot(l.a) * j.anchor_a, v.rot(l.b) * j.anchor_b);
    let apart = (v.pos(l.b) + rb) - (v.pos(l.a) + ra);
    let push_pos = |delta: Vec3| {
        for (i, by, m) in [(l.a, delta, ma), (l.b, -delta, mb)] {
            if m > 0.0 {
                v.add3(&v.p, 0, i, by * m);
                v.add3(&v.p, 3, i, by * m);
            }
        }
    };
    match j.kind {
        JointKind::Fixed | JointKind::Hinge { .. } => {
            let far = apart.length();
            if far > 0.004 {
                push_pos(apart * ((far - 0.004) * 0.25 / (far * sum)));
            }
            if matches!(j.kind, JointKind::Fixed) {
                let qa = (v.rot(l.a) * j.frame_a).normalize();
                let qb = (v.rot(l.b) * j.frame_b).normalize();
                let mut dq = qb * qa.conjugate();
                if dq.w < 0.0 { dq = Quat::new(-dq.x, -dq.y, -dq.z, -dq.w); }
                let e = dq.vector() * 2.0;
                if e.length_squared() > 0.0004 {
                    let half = e * (0.2 / sum.max(1.0)).clamp(-0.08, 0.08);
                    if ma > 0.0 { v.turn(l.a, half * (ma / sum)); }
                    if mb > 0.0 { v.turn(l.b, -half * (mb / sum)); }
                }
            }
        }
        JointKind::Distance { length, hertz, .. } if hertz <= 0.0 => {
            let far = apart.length();
            let err = far - length.max(0.0);
            if far > 1e-5 && err.abs() > 0.004 {
                push_pos(apart * (err * 0.25 / (far * sum)));
            }
        }
        JointKind::Rope { max_length } => {
            let far = apart.length();
            let ml = max_length.max(0.0);
            if far > ml + 0.004 {
                push_pos(apart * ((far - ml) * 0.3 / (far * sum)));
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_mouse(
    bodies: &mut BodyStore, a: usize, anchor_a: Vec3, target: Vec3,
    hertz: f32, damping: f32, max_force: f32, h: f32, j: &mut JointSlot,
) {
    if bodies.inv_mass[a] <= 0.0 { return; }
    bodies.wake(a);
    let r = bodies.rot(a) * anchor_a;
    let err = (bodies.pos(a) + r) - target;
    let (stiff, damp) = spring_params(hertz.max(0.1), damping.max(0.1));
    let va = bodies.vel(a) + bodies.ang_vel(a).cross(r);
    let mut imp = -(err * stiff + va * damp) * (h / bodies.inv_mass[a]);
    let max_imp = max_force.max(0.0) * h;
    if max_imp > 0.0 { imp = imp.clamp_length(max_imp); }
    let im = bodies.inv_mass[a];
    bodies.vx[a] += imp.x * im; bodies.vy[a] += imp.y * im; bodies.vz[a] += imp.z * im;
    let dw = bodies.apply_world_inv_inertia(a, r.cross(imp));
    bodies.wx[a] += dw.x; bodies.wy[a] += dw.y; bodies.wz[a] += dw.z;
    j.accum_lin_impulse += imp;
}
