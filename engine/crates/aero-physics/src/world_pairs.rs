//! Pair-cache merge, pose-reuse checks, contact event emission, and filter predicates.

use crate::color::OVERFLOW_COLOR;
use crate::solver_wide::{ContactConstraint, ManifoldGroup};
use crate::types::{BodyId, BodyKind, ContactEvent, ContactEventKind};
use crate::world::{CachedContact, CachedPair, CachedPairPose, World};
use crate::collide::Manifold;
use crate::world_step::SyncMutPtr;
use aero_jobs::Pool;
use aero_math::Vec3;

/// Relative-pose change thresholds below which cached convex contacts are reused directly.
const REUSE_POS2: f32 = 0.0014 * 0.0014;
const REUSE_DOT_Q: f32 = 0.99996;
const MAX_REUSE_AGE: u8 = 4;

/// What a run of neighbouring pairs gives. Numbers of pairs and constraints count from the start of the run.
#[derive(Default)]
pub(crate) struct PairOut {
    pair_cache: Vec<CachedPair>,
    pair_poses: Vec<CachedPairPose>,
    constraints: Vec<ContactConstraint>,
    groups: Vec<ManifoldGroup>,
    hints: Vec<u8>,
    group_pairs: Vec<u32>,
    sleep_edges: Vec<(u32, u32)>,
    wakes: Vec<u32>,
    events: Vec<ContactEvent>,
    hits: Vec<ContactEvent>,
}

impl PairOut {
    fn clear(&mut self) {
        self.pair_cache.clear();
        self.pair_poses.clear();
        self.constraints.clear();
        self.groups.clear();
        self.hints.clear();
        self.group_pairs.clear();
        self.sleep_edges.clear();
        self.wakes.clear();
        self.events.clear();
        self.hits.clear();
    }
}

/// Pairs that one thread takes at a time.
const RUN: usize = 512;

/// Copies the parts of many lists behind each other into one, on all threads.
fn join<T: Copy + Send + Sync>(pool: &Pool, outs: &[PairOut], to: &mut Vec<T>, part: impl Fn(&PairOut) -> &Vec<T> + Sync, fix: impl Fn(&mut T, usize) + Sync) {
    let mut starts = Vec::with_capacity(outs.len());
    let mut sum = 0;
    for o in outs {
        starts.push(sum);
        sum += part(o).len();
    }
    to.clear();
    to.reserve(sum);
    let all = SyncMutPtr(to.as_mut_ptr());
    pool.run(outs.len(), 4, &|range| {
        for i in range {
            let from = part(&outs[i]);
            // Sound: there is room for all of them, and no two parts share a place.
            unsafe {
                let to = all.get().add(starts[i]);
                std::ptr::copy_nonoverlapping(from.as_ptr(), to, from.len());
                (0..from.len()).for_each(|k| fix(&mut *to.add(k), i));
            }
        }
    });
    // All of them were written above.
    unsafe { to.set_len(sum) };
}

pub(crate) fn can_reuse_pose_raw(
    bodies: &crate::body::BodyStore, ai: usize, bi: usize, old_p: &CachedPairPose,
) -> bool {
    if old_p.age >= MAX_REUSE_AGE {
        return false;
    }
    let ra = bodies.rot(ai);
    let rb = bodies.rot(bi);
    let rel_p = ra.conjugate() * (bodies.pos(bi) - bodies.pos(ai));
    let dp = rel_p - old_p.rel_p;
    if dp.length_squared() > REUSE_POS2 {
        return false;
    }
    let rel_q = ra.conjugate() * rb;
    rel_q.dot(old_p.rel_q).abs() >= REUSE_DOT_Q
}

impl World {
    /// Goes through the candidates and last step's pairs side by side, both in order, and makes this step's pairs,
    /// constraints and events.
    pub(crate) fn merge_pairs(&mut self, pool: &Pool) {
        let count = self.candidate_pairs.len();
        let runs = count.div_ceil(RUN).max(1);
        let mut outs = std::mem::take(&mut self.pair_outs);
        if outs.len() < runs {
            outs.resize_with(runs, PairOut::default);
        }
        let me = &*self;
        // The first of last step's pairs that isn't before a candidate.
        let old_from = |c: usize| if c >= count { me.prev_cache.len() } else { me.prev_cache.partition_point(|p| (p.a, p.b) < me.candidate_pairs[c]) };
        pool.slices(&mut outs[..runs], 1, |first, some| {
            for (r, out) in (first..).zip(some) {
                out.clear();
                let (start, end) = (r * RUN, ((r + 1) * RUN).min(count));
                let mut old = if r == 0 { 0 } else { old_from(start) };
                let last = if r + 1 == runs { me.prev_cache.len() } else { old_from(end) };
                let mut wide = me.wide_pairs.partition_point(|w| (*w as usize) < start);
                for c in start..end {
                    let (a, b) = me.candidate_pairs[c];
                    while old < last && (me.prev_cache[old].a, me.prev_cache[old].b) < (a, b) {
                        me.drain_prev_pair(old, out);
                        old += 1;
                    }
                    let mut cached = None;
                    if old < last && (me.prev_cache[old].a, me.prev_cache[old].b) == (a, b) {
                        cached = Some(me.prev_cache[old]);
                        old += 1;
                    }
                    let mut own = None;
                    if me.wide_pairs.get(wide) == Some(&(c as u32)) {
                        own = Some(wide);
                        wide += 1;
                    }
                    me.process_candidate_pair(c, a, b, own, cached, out);
                }
                while old < last {
                    me.drain_prev_pair(old, out);
                    old += 1;
                }
            }
        });
        let all = &outs[..runs];
        let (mut pairs, mut cons) = (Vec::with_capacity(runs), Vec::with_capacity(runs));
        let (mut pair_sum, mut con_sum) = (0u32, 0u32);
        for o in all {
            pairs.push(pair_sum);
            cons.push(con_sum);
            pair_sum += o.pair_cache.len() as u32;
            con_sum += o.constraints.len() as u32;
            self.sleep_edges.extend_from_slice(&o.sleep_edges);
            self.wake_list.extend_from_slice(&o.wakes);
            self.events.extend_from_slice(&o.events);
            self.hit_events_scratch.extend_from_slice(&o.hits);
            self.group_color_hints.extend_from_slice(&o.hints);
        }
        join(pool, all, &mut self.pair_cache, |o| &o.pair_cache, |_, _| ());
        join(pool, all, &mut self.pair_poses, |o| &o.pair_poses, |_, _| ());
        join(pool, all, &mut self.constraints, |o| &o.constraints, |c, i| c.pair_idx += pairs[i]);
        join(pool, all, &mut self.manifold_groups, |o| &o.groups, |g, i| g.first += cons[i]);
        join(pool, all, &mut self.group_pair_idx, |o| &o.group_pairs, |g, i| *g += pairs[i]);
        self.pair_outs = outs;
    }

    pub(crate) fn drain_prev_pair(&self, prev_i: usize, out: &mut PairOut) {
        let old = self.prev_cache[prev_i];
        let a_i = old.a as usize;
        let b_i = old.b as usize;
        if a_i >= self.bodies.len() || b_i >= self.bodies.len() {
            return;
        }
        // Keep asleep-asleep pairs directly in sorted order without re-sorting `pair_cache`!
        if self.bodies.alive[a_i] && self.bodies.alive[b_i]
            && (!self.bodies.is_dynamic(a_i) || self.bodies.is_asleep(a_i))
            && (!self.bodies.is_dynamic(b_i) || self.bodies.is_asleep(b_i))
        {
            out.pair_cache.push(old);
            out.pair_poses.push(self.prev_poses[prev_i]);
            if old.was_touching {
                out.sleep_edges.push((old.a, old.b));
            }
            return;
        }
        if old.was_touching {
            let ida = BodyId { index: old.a, gen: self.bodies.gen[a_i] };
            let idb = BodyId { index: old.b, gen: self.bodies.gen[b_i] };
            let sens = self.bodies.is_sensor(a_i) || self.bodies.is_sensor(b_i);
            out.events.push(ContactEvent {
                kind: ContactEventKind::End,
                a: ida, b: idb, is_sensor: sens,
                point: Vec3::ZERO, normal: Vec3::Y, speed: 0.0,
            });
        }
    }

    pub(crate) fn process_candidate_pair(
        &self,
        pi_cand: usize,
        a: u32,
        b: u32,
        wide: Option<usize>,
        cached: Option<CachedPair>,
        out: &mut PairOut,
    ) {
        let (ai, bi) = (a as usize, b as usize);
        let is_sensor = self.bodies.is_sensor(ai) || self.bodies.is_sensor(bi);
        let was_touching = cached.map(|c| c.was_touching).unwrap_or(false);
        let color_hint = cached.map(|c| c.color).unwrap_or(OVERFLOW_COLOR as u8);
        let sa = &self.shapes[self.bodies.shape[ai].index as usize];
        let sb = &self.shapes[self.bodies.shape[bi].index as usize];
        let (Some(shape_a), Some(shape_b)) = (sa.shape.as_ref(), sb.shape.as_ref()) else { return };
        let own;
        let manifolds: &[Manifold] = if shape_a.is_convex() && shape_b.is_convex() {
            own = self.narrow_results[pi_cand];
            own.as_slice()
        } else {
            wide.map_or(&[], |w| self.wide_results[w].as_slice())
        };
        let mut new_entry = CachedPair {
            a, b, was_touching: false, count: 0, color: color_hint,
            points: [CachedContact::default(); 4],
        };
        let (pa, ra) = (self.bodies.pos(ai), self.bodies.rot(ai));
        let (pb, rb) = (self.bodies.pos(bi), self.bodies.rot(bi));
        let ra_inv = ra.conjugate();
        let rb_inv = rb.conjugate();
        let reused_pose = if self.cand_reuse[pi_cand] >= 0 {
            let mut p = self.prev_poses[self.cand_reuse[pi_cand] as usize];
            p.age = p.age.saturating_add(1);
            Some(p)
        } else {
            None
        };
        let mut new_pose = reused_pose.unwrap_or_else(|| CachedPairPose {
            rel_p: ra_inv * (pb - pa),
            rel_q: (ra_inv * rb).normalize(),
            ..CachedPairPose::default()
        });
        let mut touching = false;
        let mut hit_point = Vec3::ZERO;
        let mut hit_normal = Vec3::Y;
        let mut max_close = 0.0f32;
        let mut pt_slot = 0u8;
        let pair_idx = out.pair_cache.len() as u32;
        let use_precomp = !is_sensor
            && shape_a.is_convex()
            && shape_b.is_convex()
            && self.narrow_con_counts.get(pi_cand).copied().unwrap_or(0) > 0;
        for m in manifolds {
            let grp_first = out.constraints.len() as u32;
            let mut grp_count = 0u8;
            if new_entry.count == 0 && reused_pose.is_none() {
                new_pose.local_normal = ra_inv * m.normal;
            }
            for cp in &m.points[..m.count] {
                if cp.separation <= 0.002 {
                    touching = true;
                }
                if is_sensor {
                    continue;
                }
                let mut con = if use_precomp {
                    let mut c = self.narrow_cons[pi_cand][pt_slot as usize];
                    c.pair_idx = pair_idx;
                    c
                } else {
                    let warm = cached.as_ref().and_then(|old| {
                        old.points[..old.count as usize].iter().find(|p| p.id == cp.id)
                    });
                    self.prepare_constraint(a, b, pair_idx, pt_slot, m.normal, cp, warm)
                };
                con.pair_idx = pair_idx;
                let close_speed = -con.vn0;
                if close_speed > max_close {
                    max_close = close_speed;
                    hit_point = (cp.point_a + cp.point_b) * 0.5;
                    hit_normal = m.normal;
                }
                if (new_entry.count as usize) < 4 {
                    let s = new_entry.count as usize;
                    new_entry.points[s] = CachedContact {
                        id: cp.id,
                        normal_impulse: con.normal_impulse,
                        t1_impulse: con.t1_impulse,
                        t2_impulse: con.t2_impulse,
                        roll_impulse: con.roll_impulse,
                    };
                    if reused_pose.is_none() {
                        new_pose.local_a[s] = ra_inv * (cp.point_a - pa);
                        new_pose.local_b[s] = rb_inv * (cp.point_b - pb);
                        new_pose.sep[s] = cp.separation;
                    }
                    new_entry.count += 1;
                }
                out.constraints.push(con);
                grp_count += 1;
                pt_slot = pt_slot.saturating_add(1);
            }
            if grp_count > 0 {
                out.groups.push(ManifoldGroup { a, b, first: grp_first, count: grp_count });
                out.hints.push(color_hint);
                out.group_pairs.push(pair_idx);
            }
        }
        new_entry.was_touching = touching;
        if touching {
            out.sleep_edges.push((a, b));
            if self.bodies.is_dynamic(ai) && self.bodies.is_asleep(ai)
                && (self.bodies.is_dynamic(bi) || self.bodies.kind[bi] == BodyKind::Kinematic as u8)
                && self.bodies.vel(bi).length_squared() > 0.01
            {
                out.wakes.push(a);
            }
            if self.bodies.is_dynamic(bi) && self.bodies.is_asleep(bi)
                && (self.bodies.is_dynamic(ai) || self.bodies.kind[ai] == BodyKind::Kinematic as u8)
                && self.bodies.vel(ai).length_squared() > 0.01
            {
                out.wakes.push(b);
            }
            if !was_touching {
                out.events.push(ContactEvent {
                    kind: ContactEventKind::Begin,
                    a: BodyId { index: a, gen: self.bodies.gen[ai] },
                    b: BodyId { index: b, gen: self.bodies.gen[bi] },
                    is_sensor, point: hit_point, normal: hit_normal, speed: max_close,
                });
            }
            if !is_sensor && max_close > self.settings.restitution_threshold {
                out.hits.push(ContactEvent {
                    kind: ContactEventKind::Hit,
                    a: BodyId { index: a, gen: self.bodies.gen[ai] },
                    b: BodyId { index: b, gen: self.bodies.gen[bi] },
                    is_sensor: false, point: hit_point, normal: hit_normal, speed: max_close,
                });
            }
        } else if was_touching {
            out.events.push(ContactEvent {
                kind: ContactEventKind::End,
                a: BodyId { index: a, gen: self.bodies.gen[ai] },
                b: BodyId { index: b, gen: self.bodies.gen[bi] },
                is_sensor, point: Vec3::ZERO, normal: Vec3::Y, speed: 0.0,
            });
        }
        if touching || !manifolds.is_empty() {
            out.pair_cache.push(new_entry);
            out.pair_poses.push(new_pose);
        }
    }

    pub(crate) fn pair_allowed(&self, a: usize, b: usize) -> bool {
        let bs = &self.bodies;
        if !bs.alive[a] || !bs.alive[b] { return false; }
        let (ka, kb) = (bs.kind[a], bs.kind[b]);
        if ka != BodyKind::Dynamic as u8 && kb != BodyKind::Dynamic as u8 { return false; }
        let rests = |kind: u8, i: usize| kind == BodyKind::Static as u8 || kind == BodyKind::Dynamic as u8 && bs.is_asleep(i);
        if rests(ka, a) && rests(kb, b) {
            return false;
        }
        if (bs.layer[a] & bs.mask[b]) == 0 || (bs.layer[b] & bs.mask[a]) == 0 { return false; }
        let ga = bs.ignore_group[a];
        if ga != 0 && ga == bs.ignore_group[b] { return false; }
        true
    }

    /// Sets the collision self-ignore group on a body (`0` re-enables all collisions).
    pub fn bodies_ignore_set(&mut self, id: BodyId, group: u32) {
        if self.bodies.is_valid(id) {
            self.bodies.ignore_group[id.index as usize] = group;
        }
    }

    /// Reads a body's collision layer bitmask.
    pub fn body_layer(&self, id: BodyId) -> Option<u32> {
        self.bodies.is_valid(id).then(|| self.bodies.layer[id.index as usize])
    }

    /// Updates a body's collision layer bitmask.
    pub fn set_body_layer(&mut self, id: BodyId, layer: u32) {
        if self.bodies.is_valid(id) {
            self.bodies.layer[id.index as usize] = layer;
        }
    }

    /// Updates motor speed/torque and limits on an existing hinge joint in place.
    pub fn update_hinge_motor(
        &mut self, id: crate::types::JointId, speed: f32, max_torque: f32, min_a: f32, max_a: f32,
    ) {
        let Some(j) = self.joints.get_mut(id.index as usize) else { return };
        if !j.alive || j.gen != id.gen { return; }
        if let crate::joint::JointKind::Hinge {
            limit_enabled, min_angle, max_angle, motor_enabled, motor_speed, max_motor_torque, ..
        } = &mut j.kind {
            *limit_enabled = true;
            *min_angle = min_a;
            *max_angle = max_a;
            *motor_enabled = true;
            *motor_speed = speed;
            *max_motor_torque = max_torque.max(0.0);
        }
    }

    /// Updates motor speed/force and limits on an existing slider joint in place.
    pub fn update_slider_motor(
        &mut self, id: crate::types::JointId, speed: f32, max_force: f32, min_p: f32, max_p: f32,
    ) {
        let Some(j) = self.joints.get_mut(id.index as usize) else { return };
        if !j.alive || j.gen != id.gen { return; }
        if let crate::joint::JointKind::Slider {
            limit_enabled, min_pos, max_pos, motor_enabled, motor_speed, max_motor_force, ..
        } = &mut j.kind {
            *limit_enabled = true;
            *min_pos = min_p;
            *max_pos = max_p;
            *motor_enabled = true;
            *motor_speed = speed;
            *max_motor_force = max_force.max(0.0);
        }
    }
}
