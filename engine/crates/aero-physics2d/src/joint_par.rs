//! Parallel union-find 2D joint solver with vector L2 impulse accumulation and drift repair.

use crate::body::BodyStore2D;
use crate::joint::{JointKind2D, JointSlot2D};
use crate::types::{clean_f32, rot2};
use aero_jobs::Pool;
use aero_math::{sin_cos, Vec2};

const PIECE: usize = 128;

struct SyncPtr<T>(*mut T);
unsafe impl<T> Sync for SyncPtr<T> {}
unsafe impl<T> Send for SyncPtr<T> {}
impl<T> SyncPtr<T> {
    #[inline] fn get(&self) -> *mut T { self.0 }
}

#[derive(Clone, Copy, Default)]
struct Lane2D {
    joint: u32,
    a: u32,
    b: u32,
    ma: f32,
    mb: f32,
    ia: f32,
    ib: f32,
    ra: Vec2,
    rb: Vec2,
    /// Accumulated vector linear impulse across the whole tick (L2 norm checked on break).
    lin: Vec2,
    ang: f32,
}

struct View2D {
    px: SyncPtr<f32>, py: SyncPtr<f32>, angle: SyncPtr<f32>,
    cos: SyncPtr<f32>, sin: SyncPtr<f32>,
    dpx: SyncPtr<f32>, dpy: SyncPtr<f32>,
    vx: SyncPtr<f32>, vy: SyncPtr<f32>, w: SyncPtr<f32>,
}

impl View2D {
    fn new(b: &mut BodyStore2D) -> Self {
        Self {
            px: SyncPtr(b.px.as_mut_ptr()), py: SyncPtr(b.py.as_mut_ptr()),
            angle: SyncPtr(b.angle.as_mut_ptr()),
            cos: SyncPtr(b.cos.as_mut_ptr()), sin: SyncPtr(b.sin.as_mut_ptr()),
            dpx: SyncPtr(b.dpx.as_mut_ptr()), dpy: SyncPtr(b.dpy.as_mut_ptr()),
            vx: SyncPtr(b.vx.as_mut_ptr()), vy: SyncPtr(b.vy.as_mut_ptr()),
            w: SyncPtr(b.w.as_mut_ptr()),
        }
    }
    #[inline] fn pos(&self, i: u32) -> Vec2 {
        unsafe { Vec2::new(*self.px.get().add(i as usize), *self.py.get().add(i as usize)) }
    }
    #[inline] fn vel(&self, i: u32) -> Vec2 {
        unsafe { Vec2::new(*self.vx.get().add(i as usize), *self.vy.get().add(i as usize)) }
    }
    #[inline] fn spin(&self, i: u32) -> f32 { unsafe { *self.w.get().add(i as usize) } }
    #[inline] fn ang(&self, i: u32) -> f32 { unsafe { *self.angle.get().add(i as usize) } }
    #[inline] fn cs(&self, i: u32) -> (f32, f32) {
        unsafe { (*self.cos.get().add(i as usize), *self.sin.get().add(i as usize)) }
    }
    #[inline] fn rel_v(&self, l: &Lane2D) -> Vec2 {
        let (wa, wb) = (self.spin(l.a), self.spin(l.b));
        (self.vel(l.b) + Vec2::new(-wb * l.rb.y, wb * l.rb.x))
            - (self.vel(l.a) + Vec2::new(-wa * l.ra.y, wa * l.ra.x))
    }
    #[inline] fn eff_m(&self, l: &Lane2D, ax: Vec2) -> f32 {
        let (rna, rnb) = (l.ra.cross(ax), l.rb.cross(ax));
        let k = l.ma + l.mb + rna * rna * l.ia + rnb * rnb * l.ib;
        if k > 1e-10 { 1.0 / k } else { 0.0 }
    }
    #[inline] fn apply_lin(&self, l: &mut Lane2D, imp: Vec2) {
        unsafe {
            if l.ma > 0.0 {
                let a = l.a as usize;
                *self.vx.get().add(a) -= imp.x * l.ma;
                *self.vy.get().add(a) -= imp.y * l.ma;
                *self.w.get().add(a) -= l.ra.cross(imp) * l.ia;
            }
            if l.mb > 0.0 {
                let b = l.b as usize;
                *self.vx.get().add(b) += imp.x * l.mb;
                *self.vy.get().add(b) += imp.y * l.mb;
                *self.w.get().add(b) += l.rb.cross(imp) * l.ib;
            }
        }
        l.lin += imp;
    }
    #[inline] fn push_pos(&self, i: u32, d: Vec2) {
        unsafe {
            let u = i as usize;
            *self.px.get().add(u) += d.x; *self.py.get().add(u) += d.y;
            *self.dpx.get().add(u) += d.x; *self.dpy.get().add(u) += d.y;
        }
    }
}

/// Reusable parallel 2D joint groups (zero per-step allocations once warmed up).
#[derive(Default)]
pub(crate) struct Joints2D {
    lanes: Vec<Lane2D>,
    ends: Vec<u32>,
    parent: Vec<u32>,
    group: Vec<u32>,
    starts: Vec<u32>,
    unsorted: Vec<Lane2D>,
    mouse: Vec<u32>,
}

impl Joints2D {
    pub fn is_empty(&self) -> bool { self.lanes.is_empty() && self.mouse.is_empty() }

    fn root(&mut self, mut i: u32) -> u32 {
        while self.parent[i as usize] != i {
            self.parent[i as usize] = self.parent[self.parent[i as usize] as usize];
            i = self.parent[i as usize];
        }
        i
    }

    pub fn gather(&mut self, joints: &[JointSlot2D], bodies: &BodyStore2D) {
        self.lanes.clear();
        self.ends.clear();
        self.unsorted.clear();
        self.mouse.clear();
        self.parent.resize(bodies.len(), 0);
        self.group.resize(bodies.len(), 0);
        for (i, j) in joints.iter().enumerate() {
            if !j.alive || j.broken || !bodies.is_valid(j.a) { continue; }
            if matches!(j.kind, JointKind2D::Mouse { .. }) {
                self.mouse.push(i as u32);
                continue;
            }
            if !bodies.is_valid(j.b) { continue; }
            let (a, b) = (j.a.index as usize, j.b.index as usize);
            let (ma, mb) = (bodies.inv_mass[a], bodies.inv_mass[b]);
            if a == b || (bodies.is_asleep(a) && bodies.is_asleep(b)) || (ma <= 0.0 && mb <= 0.0) {
                continue;
            }
            self.unsorted.push(Lane2D {
                joint: i as u32, a: a as u32, b: b as u32,
                ma, mb, ia: bodies.inv_inertia[a], ib: bodies.inv_inertia[b],
                ..Lane2D::default()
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
        if self.ends.last() != Some(&at) && at > 0 { self.ends.push(at); }
        self.lanes.resize(at as usize, Lane2D::default());
        for i in 0..self.unsorted.len() {
            let l = self.unsorted[i];
            let r = self.root(if l.ma > 0.0 { l.a } else { l.b }) as usize;
            let to = &mut self.starts[self.group[r] as usize];
            self.lanes[*to as usize] = l;
            *to += 1;
        }
    }

    fn each(&mut self, pool: &Pool, work: impl Fn(&mut [Lane2D]) + Sync) {
        if self.ends.is_empty() { return; }
        let (lanes, ends) = (SyncPtr(self.lanes.as_mut_ptr()), &self.ends);
        pool.run(ends.len(), 1, &|range| {
            for i in range {
                let lo = if i == 0 { 0 } else { ends[i - 1] as usize };
                let hi = ends[i] as usize;
                work(unsafe { std::slice::from_raw_parts_mut(lanes.get().add(lo), hi - lo) });
            }
        });
    }

    pub fn moved(&mut self, pool: &Pool, joints: &[JointSlot2D], bodies: &mut BodyStore2D, repair: bool) {
        let view = View2D::new(bodies);
        let view = &view;
        self.each(pool, |lanes| {
            for l in lanes {
                let j = &joints[l.joint as usize];
                if repair { repair_2d(l, view, j); }
                let (ca, sa) = view.cs(l.a);
                let (cb, sb) = view.cs(l.b);
                l.ra = rot2(j.anchor_a, ca, sa);
                l.rb = rot2(j.anchor_b, cb, sb);
            }
        });
    }

    pub fn solve(&mut self, pool: &Pool, joints: &mut [JointSlot2D], bodies: &mut BodyStore2D, h: f32) {
        for &ji in &self.mouse {
            let j = &mut joints[ji as usize];
            if let JointKind2D::Mouse { target, hertz, damping, max_force } = j.kind {
                let a = j.a.index as usize;
                if bodies.inv_mass[a] <= 0.0 { continue; }
                bodies.wake(a);
                let r = rot2(j.anchor_a, bodies.cos[a], bodies.sin[a]);
                let err = bodies.pos(a) + r - target;
                let om = 2.0 * aero_math::PI * hertz.max(0.1);
                let va = bodies.vel(a) + Vec2::new(-bodies.w[a] * r.y, bodies.w[a] * r.x);
                let mut imp = -(err * (om * om) + va * (2.0 * damping.max(0.1) * om))
                    * (h / bodies.inv_mass[a]);
                let max_i = max_force.max(0.0) * h;
                if max_i > 0.0 { imp = imp.clamp_length(max_i); }
                bodies.vx[a] += imp.x * bodies.inv_mass[a];
                bodies.vy[a] += imp.y * bodies.inv_mass[a];
                bodies.w[a] += r.cross(imp) * bodies.inv_inertia[a];
                j.accum_lin_vec += imp;
            }
        }
        let inv_h = if h > 1e-8 { 1.0 / h } else { 0.0 };
        let jref = &*joints;
        let view = View2D::new(bodies);
        let view = &view;
        self.each(pool, |lanes| {
            // Pass 1: hard constraints + springs. Pass 2: hard constraints + motors/limits
            // so target-velocity motors aren't cancelled by the second anchor solve.
            for l in lanes.iter_mut() {
                solve_lane_2d(l, view, &jref[l.joint as usize], h, inv_h, true, false);
            }
            for l in lanes.iter_mut() {
                solve_lane_2d(l, view, &jref[l.joint as usize], h, inv_h, false, true);
            }
        });
    }

    pub fn break_some(
        &self, joints: &mut [JointSlot2D], bodies: &mut BodyStore2D, dt: f32, broken: &mut Vec<u32>,
    ) {
        let inv_dt = if dt > 1e-8 { 1.0 / dt } else { 0.0 };
        let before = broken.len();
        for l in &self.lanes {
            let j = &mut joints[l.joint as usize];
            j.accum_lin_vec += l.lin;
            j.accum_ang += l.ang.abs();
            // Compare true vector magnitude (L2) so diagonal pulls break at the stated force.
            if (j.break_force > 0.0 && j.accum_lin_vec.length() * inv_dt > j.break_force)
                || (j.break_torque > 0.0 && j.accum_ang * inv_dt > j.break_torque)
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

fn wrap_angle(mut a: f32) -> f32 {
    while a > aero_math::PI { a -= aero_math::TAU; }
    while a < -aero_math::PI { a += aero_math::TAU; }
    a
}

fn lin_1d(v: &View2D, l: &mut Lane2D, ax: Vec2, bias: f32, tv: f32, max_i: f32) {
    let vn = v.rel_v(l).dot(ax);
    let imp = (-(vn - tv + bias) * v.eff_m(l, ax)).clamp(-max_i, max_i);
    v.apply_lin(l, ax * imp);
}

fn lin_clamped(v: &View2D, l: &mut Lane2D, ax: Vec2, bias: f32, pos: bool) {
    let raw = -(v.rel_v(l).dot(ax) + bias) * v.eff_m(l, ax);
    let imp = if pos { raw.max(0.0) } else { raw.min(0.0) };
    if imp != 0.0 { v.apply_lin(l, ax * imp); }
}

fn ang_1d(v: &View2D, l: &mut Lane2D, bias: f32, tw: f32, max_i: f32) {
    let k = l.ia + l.ib;
    if k <= 1e-10 { return; }
    let imp = (-(v.spin(l.b) - v.spin(l.a) - tw + bias) / k).clamp(-max_i, max_i);
    unsafe {
        if l.ma > 0.0 { *v.w.get().add(l.a as usize) -= imp * l.ia; }
        if l.mb > 0.0 { *v.w.get().add(l.b as usize) += imp * l.ib; }
    }
    l.ang += imp;
}

fn ang_clamped(v: &View2D, l: &mut Lane2D, bias: f32, pos: bool) {
    let k = l.ia + l.ib;
    if k <= 1e-10 { return; }
    let raw = -(v.spin(l.b) - v.spin(l.a) + bias) / k;
    let imp = if pos { raw.max(0.0) } else { raw.min(0.0) };
    unsafe {
        if l.ma > 0.0 { *v.w.get().add(l.a as usize) -= imp * l.ia; }
        if l.mb > 0.0 { *v.w.get().add(l.b as usize) += imp * l.ib; }
    }
    l.ang += imp;
}

fn solve_lane_2d(
    l: &mut Lane2D, v: &View2D, j: &JointSlot2D, h: f32, inv_h: f32,
    with_spring: bool, with_motor: bool,
) {
    let diff = (v.pos(l.b) + l.rb) - (v.pos(l.a) + l.ra);
    match j.kind {
        JointKind2D::Fixed { ref_angle } => {
            lin_1d(v, l, Vec2::X, diff.x * inv_h * 0.4, 0.0, f32::MAX);
            lin_1d(v, l, Vec2::Y, diff.y * inv_h * 0.4, 0.0, f32::MAX);
            let err = wrap_angle((v.ang(l.b) - v.ang(l.a)) - ref_angle);
            ang_1d(v, l, err * inv_h * 0.4, 0.0, f32::MAX);
        }
        JointKind2D::Hinge {
            limit_enabled, min_angle, max_angle, motor_enabled, motor_speed, max_motor_torque,
        } => {
            lin_1d(v, l, Vec2::X, diff.x * inv_h * 0.4, 0.0, f32::MAX);
            lin_1d(v, l, Vec2::Y, diff.y * inv_h * 0.4, 0.0, f32::MAX);
            if with_motor && motor_enabled {
                ang_1d(v, l, 0.0, motor_speed, max_motor_torque.max(0.0) * h);
            }
            if limit_enabled {
                let ang = wrap_angle(v.ang(l.b) - v.ang(l.a));
                if ang < min_angle {
                    ang_clamped(v, l, (ang - min_angle) * inv_h * 0.45, true);
                } else if ang > max_angle {
                    ang_clamped(v, l, (ang - max_angle) * inv_h * 0.45, false);
                }
            }
        }
        JointKind2D::Slider {
            axis_a, limit_enabled, min_pos, max_pos,
            motor_enabled, motor_speed, max_motor_force,
        } => {
            let (s, c) = sin_cos(v.ang(l.a));
            let ax = rot2(axis_a.normalize_or(Vec2::X), c, s);
            let perp = ax.perp();
            lin_1d(v, l, perp, diff.dot(perp) * inv_h * 0.35, 0.0, f32::MAX);
            ang_1d(v, l, wrap_angle(v.ang(l.b) - v.ang(l.a)) * inv_h * 0.35, 0.0, f32::MAX);
            if with_motor && motor_enabled {
                lin_1d(v, l, ax, 0.0, motor_speed, max_motor_force.max(0.0) * h);
            }
            let pos = diff.dot(ax);
            if limit_enabled {
                if pos < min_pos {
                    lin_clamped(v, l, ax, (pos - min_pos) * inv_h * 0.45, true);
                } else if pos > max_pos {
                    lin_clamped(v, l, ax, (pos - max_pos) * inv_h * 0.45, false);
                }
            }
        }
        JointKind2D::Distance { length, hertz, damping } => {
            let dist = diff.length();
            if dist > 1e-6 {
                let n = diff / dist;
                let err = dist - length.max(0.0);
                if hertz > 0.0 {
                    if with_spring {
                        let om = 2.0 * aero_math::PI * hertz;
                        let vn = v.rel_v(l).dot(n);
                        let imp = -(om * om * err + 2.0 * damping.max(0.0) * om * vn)
                            * v.eff_m(l, n) * h;
                        v.apply_lin(l, n * imp);
                    }
                } else {
                    lin_1d(v, l, n, err * inv_h * 0.4, 0.0, f32::MAX);
                }
            }
        }
        JointKind2D::Rope { max_length } => {
            let dist = diff.length();
            let ml = max_length.max(0.0);
            if dist > ml && dist > 1e-6 {
                lin_clamped(v, l, diff / dist, (dist - ml) * inv_h * 0.4, false);
            }
        }
        JointKind2D::Wheel {
            axis_a, spring_hertz, spring_damping, motor_enabled, motor_speed, max_motor_torque,
        } => {
            let (ca, sa) = v.cs(l.a);
            let ax = rot2(axis_a.normalize_or(Vec2::Y), ca, sa);
            let perp = ax.perp();
            lin_1d(v, l, perp, diff.dot(perp) * inv_h * 0.35, 0.0, f32::MAX);
            if with_spring && spring_hertz > 0.0 {
                let om = 2.0 * aero_math::PI * spring_hertz;
                let vn = v.rel_v(l).dot(ax);
                let imp = -(om * om * diff.dot(ax) + 2.0 * spring_damping.max(0.0) * om * vn)
                    * v.eff_m(l, ax) * h;
                v.apply_lin(l, ax * imp);
            }
            if with_motor && motor_enabled {
                ang_1d(v, l, 0.0, motor_speed, max_motor_torque.max(0.0) * h);
            }
        }
        JointKind2D::Gear { ratio } if with_motor => {
            let r = clean_f32(ratio, 1.0);
            let k = l.ib + r * r * l.ia;
            if k > 1e-10 {
                let imp = -(v.spin(l.b) - r * v.spin(l.a)) / k;
                unsafe {
                    if l.ma > 0.0 { *v.w.get().add(l.a as usize) -= r * imp * l.ia; }
                    if l.mb > 0.0 { *v.w.get().add(l.b as usize) += imp * l.ib; }
                }
                l.ang += imp;
            }
        }
        _ => {}
    }
}

fn repair_2d(l: &Lane2D, v: &View2D, j: &JointSlot2D) {
    let sum = l.ma + l.mb;
    if sum <= 0.0 { return; }
    let (ca, sa) = v.cs(l.a);
    let (cb, sb) = v.cs(l.b);
    let apart = (v.pos(l.b) + rot2(j.anchor_b, cb, sb)) - (v.pos(l.a) + rot2(j.anchor_a, ca, sa));
    let push = |delta: Vec2| {
        if l.ma > 0.0 { v.push_pos(l.a, delta * l.ma); }
        if l.mb > 0.0 { v.push_pos(l.b, delta * -l.mb); }
    };
    match j.kind {
        JointKind2D::Fixed { .. } | JointKind2D::Hinge { .. } => {
            let far = apart.length();
            if far > 0.004 { push(apart * ((far - 0.004) * 0.25 / (far * sum))); }
        }
        JointKind2D::Distance { length, hertz, .. } if hertz <= 0.0 => {
            let far = apart.length();
            let err = far - length.max(0.0);
            if far > 1e-5 && err.abs() > 0.004 { push(apart * (err * 0.25 / (far * sum))); }
        }
        JointKind2D::Rope { max_length } => {
            let far = apart.length();
            let ml = max_length.max(0.0);
            if far > ml + 0.004 { push(apart * ((far - ml) * 0.3 / (far * sum))); }
        }
        _ => {}
    }
}
