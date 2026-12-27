//! Ball joints, as in ragdolls and chains. What depends only on places is worked out once per sub-step, and
//! bodies that no joint links are solved on different cores, with the same result as one after another.

use crate::body::BodyStore;
use crate::joint::{JointKind, JointSlot};
use crate::world_step::SyncMutPtr;
use aero_jobs::Pool;
use aero_math::{Quat, Vec3};

/// About so many joints are solved in 20 microseconds.
const PIECE: usize = 160;
/// How far a joint may be beyond its limit or apart, in radians and metres, before it is moved back.
const SLACK_TURN: f32 = 0.05;
const SLACK: f32 = 0.003;

/// A limit that is reached now: no turning on around `axis`.
#[derive(Clone, Copy, Default)]
struct Limit {
    axis: Vec3,
    /// What a push around `axis` does to the spin of each body.
    spin_a: Vec3,
    spin_b: Vec3,
    mass: f32,
    /// The sign of the pushes that are allowed, 0 without a limit.
    way: f32,
}

#[derive(Clone, Copy, Default)]
struct Lane {
    joint: u32,
    a: u32,
    b: u32,
    /// 0 for bodies that can't be moved.
    ma: f32,
    mb: f32,
    ra: Vec3,
    rb: Vec3,
    /// The spin that a push along each axis at the joint gives.
    spin_a: [Vec3; 3],
    spin_b: [Vec3; 3],
    /// Symmetric: xx xy xz yy yz zz.
    push: [f32; 6],
    limits: [Limit; 3],
    /// All pushes and twists of this step together.
    lin: Vec3,
    ang: Vec3,
}

/// The columns of the store that joints change, for several threads.
struct View<'a> {
    bodies: &'a BodyStore,
    v: [SyncMutPtr<f32>; 6],
    p: [SyncMutPtr<f32>; 13],
}

impl<'a> View<'a> {
    fn new(b: &'a mut BodyStore) -> Self {
        let v = [&mut b.vx, &mut b.vy, &mut b.vz, &mut b.wx, &mut b.wy, &mut b.wz].map(|c| SyncMutPtr(c.as_mut_ptr()));
        let p = [
            &mut b.px, &mut b.py, &mut b.pz, &mut b.dpx, &mut b.dpy, &mut b.dpz, &mut b.dqx, &mut b.dqy, &mut b.dqz,
            &mut b.qx, &mut b.qy, &mut b.qz, &mut b.qw,
        ]
        .map(|c| SyncMutPtr(c.as_mut_ptr()));
        // Only the columns that aren't above are read through this.
        View { bodies: b, v, p }
    }

    // SAFETY of all these: indices were checked in `gather`, and a body that can be moved belongs to one thread.
    fn get(&self, from: &[SyncMutPtr<f32>], k: usize, i: u32) -> Vec3 {
        unsafe { Vec3::new(*from[k].get().add(i as usize), *from[k + 1].get().add(i as usize), *from[k + 2].get().add(i as usize)) }
    }

    fn add(&self, to: &[SyncMutPtr<f32>], k: usize, i: u32, by: Vec3) {
        for (n, by) in [by.x, by.y, by.z].into_iter().enumerate() {
            unsafe { *to[k + n].get().add(i as usize) += by };
        }
    }

    fn vel(&self, i: u32) -> Vec3 { self.get(&self.v, 0, i) }
    fn spin(&self, i: u32) -> Vec3 { self.get(&self.v, 3, i) }
    fn pos(&self, i: u32) -> Vec3 { self.get(&self.p, 0, i) }

    fn rot(&self, i: u32) -> Quat {
        let at = |k: usize| unsafe { *self.p[k].get().add(i as usize) };
        Quat { x: at(9), y: at(10), z: at(11), w: at(12) }
    }

    fn turn(&self, i: u32, by: Vec3) {
        let q = self.rot(i).integrate(by, 1.0);
        for (k, new) in [(9, q.x), (10, q.y), (11, q.z), (12, q.w)] {
            unsafe { *self.p[k].get().add(i as usize) = new };
        }
        self.add(&self.p, 6, i, by);
    }

    /// The spin from a twist. Nothing for what can't be moved.
    fn give(&self, i: u32, m: f32, twist: Vec3) -> Vec3 {
        if m > 0.0 { self.bodies.apply_world_inv_inertia(i as usize, twist) } else { Vec3::ZERO }
    }
}

/// All ball joints that work in this step.
#[derive(Default)]
pub(crate) struct BallJoints {
    lanes: Vec<Lane>,
    /// Ends of the pieces for the threads. No body that can be moved is in two of them.
    ends: Vec<u32>,
    parent: Vec<u32>,
    /// For each root the number of its group.
    group: Vec<u32>,
    starts: Vec<u32>,
    unsorted: Vec<Lane>,
}

impl BallJoints {
    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }

    /// True when any active ball joint needs tight interleaved floor-contact passes (ragdolls).
    pub fn has_tight_chains(&self, joints: &[JointSlot]) -> bool {
        self.lanes.iter().any(|l| joints[l.joint as usize].break_force == 0.0)
    }

    fn root(&mut self, mut i: u32) -> u32 {
        while self.parent[i as usize] != i {
            self.parent[i as usize] = self.parent[self.parent[i as usize] as usize];
            i = self.parent[i as usize];
        }
        i
    }

    /// Finds the joints that matter and puts those that share bodies next to each other, in the order of their numbers.
    pub fn gather(&mut self, joints: &[JointSlot], bodies: &BodyStore) {
        self.lanes.clear();
        self.ends.clear();
        self.unsorted.clear();
        self.parent.resize(bodies.len(), 0);
        self.group.resize(bodies.len(), 0);
        for (i, j) in joints.iter().enumerate() {
            if !j.alive || j.broken || !matches!(j.kind, JointKind::Ball { .. }) || !bodies.is_valid(j.a) || !bodies.is_valid(j.b) {
                continue;
            }
            let (a, b) = (j.a.index as usize, j.b.index as usize);
            let (ma, mb) = (bodies.inv_mass[a], bodies.inv_mass[b]);
            if a == b || bodies.is_asleep(a) && bodies.is_asleep(b) || ma <= 0.0 && mb <= 0.0 {
                continue;
            }
            self.unsorted.push(Lane { joint: i as u32, a: a as u32, b: b as u32, ma, mb, ..Lane::default() });
            for i in [a, b] {
                (self.parent[i], self.group[i]) = (i as u32, u32::MAX);
            }
        }
        for i in 0..self.unsorted.len() {
            let l = self.unsorted[i];
            // Things that can't be moved link nothing: whoever hangs on them doesn't feel the others.
            if l.ma > 0.0 && l.mb > 0.0 {
                let (a, b) = (self.root(l.a), self.root(l.b));
                self.parent[a.max(b) as usize] = a.min(b);
            }
        }
        self.starts.clear();
        for i in 0..self.unsorted.len() {
            let l = self.unsorted[i];
            let root = self.root(if l.ma > 0.0 { l.a } else { l.b }) as usize;
            if self.group[root] == u32::MAX {
                self.group[root] = self.starts.len() as u32;
                self.starts.push(0);
            }
            self.starts[self.group[root] as usize] += 1;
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
            let root = self.root(if l.ma > 0.0 { l.a } else { l.b }) as usize;
            let to = &mut self.starts[self.group[root] as usize];
            self.lanes[*to as usize] = l;
            *to += 1;
        }
    }

    fn each(&mut self, pool: &Pool, work: impl Fn(&mut [Lane]) + Sync) {
        let (lanes, ends) = (SyncMutPtr(self.lanes.as_mut_ptr()), &self.ends);
        pool.run(ends.len(), 1, &|range| {
            for i in range {
                let (from, to) = (if i == 0 { 0 } else { ends[i - 1] as usize }, ends[i] as usize);
                // SAFETY: the pieces don't overlap, and each is given to one thread.
                work(unsafe { std::slice::from_raw_parts_mut(lanes.get().add(from), to - from) });
            }
        });
    }

    /// After something moved: optionally brings together what drifted apart, then works out what the solving needs.
    pub fn moved(&mut self, pool: &Pool, joints: &[JointSlot], bodies: &mut BodyStore, repair: bool) {
        let view = View::new(bodies);
        let view = &view;
        self.each(pool, |lanes| {
            if repair {
                lanes.iter().for_each(|l| l.repair(view, &joints[l.joint as usize]));
            }
            lanes.iter_mut().for_each(|l| l.prepare(view, &joints[l.joint as usize]));
        });
    }

    /// Takes away the speeds that would part the joints or pass their limits, `times` times over.
    pub fn solve(&mut self, pool: &Pool, bodies: &mut BodyStore, times: usize) {
        let view = View::new(bodies);
        let view = &view;
        self.each(pool, |lanes| {
            // There and back, so that what happens at one end of a chain gets to the other in one go.
            for i in 0..times {
                if i % 2 == 0 {
                    lanes.iter_mut().rev().for_each(|l| l.solve(view));
                } else {
                    lanes.iter_mut().for_each(|l| l.solve(view));
                }
            }
        });
    }

    /// Slows the turning of the joints down by a part of it.
    pub fn damp(&mut self, pool: &Pool, bodies: &mut BodyStore, part: f32) {
        let view = View::new(bodies);
        let view = &view;
        self.each(pool, |lanes| lanes.iter_mut().for_each(|l| l.damp(view, part)));
    }

    /// Breaks what was pulled too hard in this step of `dt` seconds.
    pub fn break_some(&self, joints: &mut [JointSlot], bodies: &mut BodyStore, dt: f32, broken: &mut Vec<u32>) {
        let before = broken.len();
        for l in &self.lanes {
            let j = &mut joints[l.joint as usize];
            let is_over = |limit: f32, had: Vec3| limit > 0.0 && had.length() > limit * dt;
            if is_over(j.break_force, l.lin) || is_over(j.break_torque, l.ang) {
                j.broken = true;
                broken.push(l.joint);
                bodies.wake(l.a as usize);
                bodies.wake(l.b as usize);
            }
        }
        broken[before..].sort_unstable();
    }
}

impl Lane {
    fn prepare(&mut self, view: &View, j: &JointSlot) {
        let JointKind::Ball { cone_limit, twist_limit, side_limit } = j.kind else { return };
        let (rot_a, rot_b) = (view.rot(self.a), view.rot(self.b));
        (self.ra, self.rb) = (rot_a * j.anchor_a, rot_b * j.anchor_b);
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        self.spin_a = axes.map(|x| view.give(self.a, self.ma, self.ra.cross(x)));
        self.spin_b = axes.map(|x| view.give(self.b, self.mb, self.rb.cross(x)));
        // How much speed a push along each axis makes at the joint. A little more lets it give way to the ground.
        let sum = self.ma + self.mb;
        let k = [0, 1, 2].map(|c| axes[c] * (sum * 1.008 + 1e-6) + self.spin_a[c].cross(self.ra) + self.spin_b[c].cross(self.rb));
        let (xx, xy, xz, yy, yz, zz) = (k[0].x, k[1].x, k[2].x, k[1].y, k[2].y, k[2].z);
        let (c0, c1, c2) = (yy * zz - yz * yz, yz * xz - xy * zz, xy * yz - yy * xz);
        let det = xx * c0 + xy * c1 + xz * c2;
        let inv = if det.abs() < 1e-12 { 0.0 } else { 1.0 / det };
        self.push = [c0, c1, c2, xx * zz - xz * xz, xy * xz - xx * yz, xx * yy - xy * xy].map(|c| c * inv);

        self.limits = [Limit::default(); 3];
        let qa = (rot_a * j.frame_a).normalize();
        let qb = (rot_b * j.frame_b).normalize();
        for (limit, over) in self.limits.iter_mut().zip(over_limits(qa, qb, cone_limit, twist_limit, side_limit)) {
            let Some((axis, by)) = over else { continue };
            let (spin_a, spin_b) = (view.give(self.a, self.ma, axis), view.give(self.b, self.mb, axis));
            let k = (spin_a + spin_b).dot(axis);
            let mass = if k > 1e-10 { 1.0 / k } else { 0.0 };
            *limit = Limit { axis, spin_a, spin_b, mass, way: if by > 0.0 { -1.0 } else { 1.0 } };
        }
    }

    fn solve(&mut self, view: &View) {
        let (mut va, mut wa) = (view.vel(self.a), view.spin(self.a));
        let (mut vb, mut wb) = (view.vel(self.b), view.spin(self.b));
        let v = (va + wa.cross(self.ra)) - (vb + wb.cross(self.rb));
        let p = &self.push;
        let push = Vec3::new(
            p[0] * v.x + p[1] * v.y + p[2] * v.z,
            p[1] * v.x + p[3] * v.y + p[4] * v.z,
            p[2] * v.x + p[4] * v.y + p[5] * v.z,
        );
        va -= push * self.ma;
        vb += push * self.mb;
        wa -= self.spin_a[0] * push.x + self.spin_a[1] * push.y + self.spin_a[2] * push.z;
        wb += self.spin_b[0] * push.x + self.spin_b[1] * push.y + self.spin_b[2] * push.z;
        self.lin += push;
        for l in self.limits.iter().filter(|l| l.way != 0.0) {
            let twist = -(wb - wa).dot(l.axis) * l.mass;
            if twist * l.way > 0.0 {
                wa -= l.spin_a * twist;
                wb += l.spin_b * twist;
                self.ang += l.axis * twist;
            }
        }
        self.store(view, va, wa, vb, wb);
    }

    fn damp(&mut self, view: &View, part: f32) {
        let (wa, wb) = (view.spin(self.a), view.spin(self.b));
        let speed = (wb - wa).length();
        if speed <= 1e-5 {
            return;
        }
        let axis = (wb - wa) / speed;
        let (spin_a, spin_b) = (view.give(self.a, self.ma, axis), view.give(self.b, self.mb, axis));
        let k = (spin_a + spin_b).dot(axis);
        // When the joint moves slowly near rest, bleed off micro-oscillations promptly.
        let eff_part = if speed < 0.8 { (part * 2.2).min(0.75) } else { part };
        if k > 1e-10 {
            let twist = speed * eff_part / k;
            self.ang -= axis * twist;
            self.store(view, view.vel(self.a), wa + spin_a * twist, view.vel(self.b), wb - spin_b * twist);
        }
    }

    fn store(&self, view: &View, va: Vec3, wa: Vec3, vb: Vec3, wb: Vec3) {
        for (i, m, v, w) in [(self.a, self.ma, va, wa), (self.b, self.mb, vb, wb)] {
            // What can't be moved may belong to several threads.
            if m > 0.0 {
                for (k, new) in [v.x, v.y, v.z, w.x, w.y, w.z].into_iter().enumerate() {
                    unsafe { *view.v[k].get().add(i as usize) = new };
                }
            }
        }
    }

    /// Moves both a little towards where they belong. It doesn't change speeds, so it brings no energy in.
    fn repair(&self, view: &View, j: &JointSlot) {
        let JointKind::Ball { cone_limit, twist_limit, side_limit } = j.kind else { return };
        let (rot_a, rot_b) = (view.rot(self.a), view.rot(self.b));
        let apart = (view.pos(self.b) + rot_b * j.anchor_b) - (view.pos(self.a) + rot_a * j.anchor_a);
        let far = apart.length();
        if far > SLACK {
            // Both also turn, as from a push where they hang together: moved only, a chain would begin to spin on its own.
            let way = apart / far;
            let (la, lb) = ((rot_a * j.anchor_a).cross(way), (rot_b * j.anchor_b).cross(way));
            let (ta, tb) = (view.give(self.a, self.ma, la), view.give(self.b, self.mb, lb));
            let k = self.ma + self.mb + ta.dot(la) + tb.dot(lb);
            // Softly, or it fights with the ground that they rest on. A wide gap is seen, and closes at once.
            let push = (far - SLACK) * (0.35 + (far * 30.0).min(0.5)) / k;
            for (i, push, m, turn) in [(self.a, push, self.ma, ta), (self.b, -push, self.mb, tb)] {
                if m > 0.0 {
                    view.add(&view.p, 0, i, way * (push * m));
                    view.add(&view.p, 3, i, way * (push * m));
                    view.turn(i, turn * push);
                }
            }
        }
        let qa = (rot_a * j.frame_a).normalize();
        let qb = (rot_b * j.frame_b).normalize();
        for (axis, by) in over_limits(qa, qb, cone_limit, twist_limit, side_limit).into_iter().flatten() {
            let (ta, tb) = (view.give(self.a, self.ma, axis), view.give(self.b, self.mb, axis));
            let (ka, kb) = (ta.dot(axis), tb.dot(axis));
            if ka + kb < 1e-10 {
                continue;
            }
            let by = (by * 0.08).clamp(-0.04, 0.04) / (ka + kb);
            for (i, by, k, turn) in [(self.a, by, ka, ta), (self.b, -by, kb, tb)] {
                if k > 0.0 {
                    view.turn(i, turn * by);
                }
            }
        }
    }
}

/// How far the second body is beyond the cone, the twist and the plane that it is allowed, and around which axes.
fn over_limits(qa: Quat, qb: Quat, cone: f32, twist: f32, side: f32) -> [Option<(Vec3, f32)>; 3] {
    const NONE: f32 = aero_math::PI - 1e-4;
    let mut out = [None; 3];
    let axis = qa * Vec3::X;
    if cone < NONE {
        let other = qb * Vec3::X;
        let most = cone.max(0.0) + SLACK_TURN;
        let angle = aero_math::acos(axis.dot(other).clamp(-1.0, 1.0));
        if angle > most {
            out[0] = Some((axis.cross(other).normalize_or(axis.basis().0), angle - most));
        }
    }
    if twist < NONE {
        let most = twist.max(0.0) + SLACK_TURN;
        let angle = twist_angle(qa, qb, axis);
        if angle.abs() > most {
            out[1] = Some((axis, if angle > 0.0 { angle - most } else { angle + most }));
        }
    }
    if side < NONE {
        let (other, up) = (qb * Vec3::X, qa * Vec3::Y);
        let most = side.max(0.0) + SLACK_TURN;
        let angle = aero_math::asin(other.dot(up).clamp(-1.0, 1.0));
        if angle.abs() > most {
            out[2] = Some((other.cross(up).normalize_or(axis), if angle > 0.0 { angle - most } else { angle + most }));
        }
    }
    out
}

/// Swing-twist decomposition: twist angle of `qb` relative to `qa` around `axis = qa * Vec3::X`.
pub(crate) fn twist_angle(qa: Quat, qb: Quat, axis: Vec3) -> f32 {
    let q = qb * qa.conjugate();
    let other = qb * Vec3::X;
    let swing = Quat::from_to(axis, other);
    let qt = (swing.conjugate() * q).normalize();
    let (s, w) = if qt.w < 0.0 { (-qt.vector().dot(axis), -qt.w) } else { (qt.vector().dot(axis), qt.w) };
    if s * s + w * w < 1e-8 { 0.0 } else { 2.0 * aero_math::atan2(s, w) }
}
