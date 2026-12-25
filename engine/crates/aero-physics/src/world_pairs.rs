//! Pair-cache merge, pose-reuse checks, contact event emission, and filter predicates.

use crate::collide::collide_shapes;
use crate::color::OVERFLOW_COLOR;
use crate::solver_wide::ManifoldGroup;
use crate::types::{BodyId, BodyKind, ContactEvent, ContactEventKind};
use crate::world::{CachedContact, CachedPair, CachedPairPose, World};
use aero_math::Vec3;

/// Relative-pose change thresholds below which cached convex contacts are reused directly.
const REUSE_POS2: f32 = 0.0008 * 0.0008;
const REUSE_DOT_Q: f32 = 0.999998;

impl World {
    #[inline]
    pub(crate) fn can_reuse_pose(&self, ai: usize, bi: usize, old_p: &CachedPairPose) -> bool {
        let ra = self.bodies.rot(ai);
        let rb = self.bodies.rot(bi);
        let rel_p = ra.conjugate() * (self.bodies.pos(bi) - self.bodies.pos(ai));
        let dp = rel_p - old_p.rel_p;
        if dp.length_squared() > REUSE_POS2 {
            return false;
        }
        let rel_q = ra.conjugate() * rb;
        let dot = rel_q.dot(old_p.rel_q).abs();
        dot >= REUSE_DOT_Q
    }

    pub(crate) fn drain_prev_pair(&mut self, prev_i: usize) {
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
            self.pair_cache.push(old);
            self.pair_poses.push(self.prev_poses[prev_i]);
            if old.was_touching {
                self.sleep_edges.push((old.a, old.b));
            }
            return;
        }
        if old.was_touching {
            let ida = BodyId { index: old.a, gen: self.bodies.gen[a_i] };
            let idb = BodyId { index: old.b, gen: self.bodies.gen[b_i] };
            let sens = self.bodies.is_sensor(a_i) || self.bodies.is_sensor(b_i);
            self.events.push(ContactEvent {
                kind: ContactEventKind::End,
                a: ida, b: idb, is_sensor: sens,
                point: Vec3::ZERO, normal: Vec3::Y, speed: 0.0,
            });
        }
    }

    pub(crate) fn process_candidate_pair(
        &mut self,
        pi_cand: usize,
        a: u32,
        b: u32,
        spec: f32,
        cached: Option<CachedPair>,
    ) {
        let (ai, bi) = (a as usize, b as usize);
        let is_sensor = self.bodies.is_sensor(ai) || self.bodies.is_sensor(bi);
        let was_touching = cached.map(|c| c.was_touching).unwrap_or(false);
        let color_hint = cached.map(|c| c.color).unwrap_or(OVERFLOW_COLOR as u8);
        let sa = &self.shapes[self.bodies.shape[ai].index as usize];
        let sb = &self.shapes[self.bodies.shape[bi].index as usize];
        let (Some(shape_a), Some(shape_b)) = (sa.shape.as_ref(), sb.shape.as_ref()) else { return };
        self.manifolds_scratch.clear();
        if shape_a.is_convex() && shape_b.is_convex() {
            if let Some(m) = self.narrow_results[pi_cand] {
                self.manifolds_scratch.push(m);
            }
        } else {
            collide_shapes(
                shape_a, self.bodies.pos(ai), self.bodies.rot(ai),
                shape_b, self.bodies.pos(bi), self.bodies.rot(bi),
                spec, &mut self.manifolds_scratch,
            );
        }
        let mut new_entry = CachedPair {
            a, b, was_touching: false, count: 0, color: color_hint,
            points: [CachedContact::default(); 4],
        };
        let (pa, ra) = (self.bodies.pos(ai), self.bodies.rot(ai));
        let (pb, rb) = (self.bodies.pos(bi), self.bodies.rot(bi));
        let ra_inv = ra.conjugate();
        let rb_inv = rb.conjugate();
        let reused_pose = if self.cand_reuse[pi_cand] >= 0 {
            Some(self.prev_poses[self.cand_reuse[pi_cand] as usize])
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
        let pair_idx = self.pair_cache.len() as u32;
        let use_precomp = !is_sensor
            && shape_a.is_convex()
            && shape_b.is_convex()
            && self.narrow_con_counts.get(pi_cand).copied().unwrap_or(0) > 0;
        for m in &self.manifolds_scratch {
            let grp_first = self.constraints.len() as u32;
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
                self.constraints.push(con);
                grp_count += 1;
                pt_slot = pt_slot.saturating_add(1);
            }
            if grp_count > 0 {
                self.manifold_groups.push(ManifoldGroup { a, b, first: grp_first, count: grp_count });
                self.group_color_hints.push(color_hint);
                self.group_pair_idx.push(pair_idx);
            }
        }
        new_entry.was_touching = touching;
        if touching {
            self.sleep_edges.push((a, b));
            if self.bodies.is_dynamic(ai) && self.bodies.is_asleep(ai)
                && (self.bodies.is_dynamic(bi) || self.bodies.kind[bi] == BodyKind::Kinematic as u8)
                && self.bodies.vel(bi).length_squared() > 0.01
            {
                self.wake_list.push(a);
            }
            if self.bodies.is_dynamic(bi) && self.bodies.is_asleep(bi)
                && (self.bodies.is_dynamic(ai) || self.bodies.kind[ai] == BodyKind::Kinematic as u8)
                && self.bodies.vel(ai).length_squared() > 0.01
            {
                self.wake_list.push(b);
            }
            if !was_touching {
                self.events.push(ContactEvent {
                    kind: ContactEventKind::Begin,
                    a: BodyId { index: a, gen: self.bodies.gen[ai] },
                    b: BodyId { index: b, gen: self.bodies.gen[bi] },
                    is_sensor, point: hit_point, normal: hit_normal, speed: max_close,
                });
            }
            if !is_sensor && max_close > self.settings.restitution_threshold {
                self.hit_events_scratch.push(ContactEvent {
                    kind: ContactEventKind::Hit,
                    a: BodyId { index: a, gen: self.bodies.gen[ai] },
                    b: BodyId { index: b, gen: self.bodies.gen[bi] },
                    is_sensor: false, point: hit_point, normal: hit_normal, speed: max_close,
                });
            }
        } else if was_touching {
            self.events.push(ContactEvent {
                kind: ContactEventKind::End,
                a: BodyId { index: a, gen: self.bodies.gen[ai] },
                b: BodyId { index: b, gen: self.bodies.gen[bi] },
                is_sensor, point: Vec3::ZERO, normal: Vec3::Y, speed: 0.0,
            });
        }
        if touching || !self.manifolds_scratch.is_empty() {
            self.pair_cache.push(new_entry);
            self.pair_poses.push(new_pose);
        }
    }

    pub(crate) fn pair_allowed(&self, a: usize, b: usize) -> bool {
        let bs = &self.bodies;
        if !bs.alive[a] || !bs.alive[b] { return false; }
        let (ka, kb) = (bs.kind[a], bs.kind[b]);
        if ka != BodyKind::Dynamic as u8 && kb != BodyKind::Dynamic as u8 { return false; }
        if ka == BodyKind::Dynamic as u8 && bs.is_asleep(a)
            && (kb != BodyKind::Dynamic as u8 || bs.is_asleep(b))
        {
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
