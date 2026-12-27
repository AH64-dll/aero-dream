//! Joint, door, and lift component synchronization onto `aero_physics` joints.

use crate::components::{Door, JointLink, Lift};
use crate::Mechanics;
use aero_math::{Mat3, Quat, Vec3};
use aero_physics::{BodyId, JointDesc, JointId, JointKind};
use aero_script::{rows, Component, Walker};
use aero_world::{Entity, Event, Text, Value, World};

#[derive(Clone, Copy, Debug)]
pub(crate) struct JointSlot {
    pub entity: Entity,
    pub target: Entity,
    pub joint_id: JointId,
    pub config_hash: u64,
    pub seen: u32,
    pub broken_reported: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DoorSlot {
    pub entity: Entity,
    pub frame: Entity,
    pub joint_id: JointId,
    pub base_rot: Quat,
    pub seen: u32,
    /// How far it swings for who walks through.
    pub lets: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LiftSlot {
    pub entity: Entity,
    pub rail: Entity,
    pub joint_id: JointId,
    pub base_pos: Vec3,
    pub axis: Vec3,
    pub seen: u32,
}

fn frame_from_axis(axis: Vec3) -> Quat {
    let a = axis.normalize_or(Vec3::Y);
    let (u, v) = a.basis();
    Quat::from_mat3(Mat3 { x: a, y: u, z: v }).normalize()
}

fn hash_joint_cfg(c: &JointLink) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, v: u64| { *h ^= v; *h = h.wrapping_mul(0x100_0000_01b3); };
    mix(&mut h, c.target.index as u64);
    mix(&mut h, c.target.generation as u64);
    mix(&mut h, c.kind as u64);
    for f in [c.anchor_a.x, c.anchor_a.y, c.anchor_a.z, c.anchor_b.x, c.anchor_b.y, c.anchor_b.z] {
        mix(&mut h, f.to_bits() as u64);
    }
    for f in [c.axis.x, c.axis.y, c.axis.z, c.min_val, c.max_val, c.rest_len] {
        mix(&mut h, f.to_bits() as u64);
    }
    for f in [c.spring_hz, c.spring_damp, c.motor_speed, c.motor_force, c.break_force, c.break_torque] {
        mix(&mut h, f.to_bits() as u64);
    }
    mix(&mut h, c.limit_on as u64);
    mix(&mut h, c.motor_on as u64);
    mix(&mut h, c.ignore_pair as u64);
    h
}

impl Mechanics {
    pub(crate) fn body_of(&self, e: Entity) -> Option<BodyId> {
        if e.is_none() { return None; }
        let s = self.body_slots.get(e.index as usize)?;
        if s.active && s.entity_gen == e.generation { Some(s.body_id) } else { None }
    }

    fn set_pair_ignore(&mut self, a: BodyId, b: BodyId, on: bool) {
        let g = if on { (a.index.min(b.index) + 1) | 0x8000_0000 } else { 0 };
        if self.phys.is_valid(a) { self.phys.bodies_ignore_set(a, g); }
        if self.phys.is_valid(b) { self.phys.bodies_ignore_set(b, g); }
    }

    pub(crate) fn sync_joints(&mut self, world: &mut World, stamp: u32) {
        let table_exists = world.table(JointLink::NAME).is_ok();
        if !table_exists {
            self.clear_all_joints();
            return;
        }
        let mut updates: Vec<(Entity, u32, bool)> = Vec::new();
        {
            let (ents, list) = rows::<JointLink>(world);
            for (row, cfg) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let (Some(ba), Some(bb)) = (self.body_of(ea), self.body_of(cfg.target)) else {
                    continue;
                };
                if ba == bb { continue; }
                let ch = hash_joint_cfg(cfg);
                if let Some(idx) = self.joint_slots.iter().position(|s| s.entity == ea) {
                    self.joint_slots[idx].seen = stamp;
                    if self.joint_slots[idx].config_hash == ch && self.joint_slots[idx].target == cfg.target {
                        let jid = self.joint_slots[idx].joint_id;
                        let broken = self.phys.is_joint_broken(jid) == Some(true);
                        if broken && !self.joint_slots[idx].broken_reported {
                            self.joint_slots[idx].broken_reported = true;
                            updates.push((ea, 1, true));
                        }
                        continue;
                    }
                    let old_jid = self.joint_slots[idx].joint_id;
                    self.phys.remove_joint(old_jid);
                    if let Some(jid) = self.spawn_joint_link(ba, bb, cfg) {
                        let slot = &mut self.joint_slots[idx];
                        slot.joint_id = jid;
                        slot.target = cfg.target;
                        slot.config_hash = ch;
                        slot.broken_reported = false;
                        updates.push((ea, 0, false));
                    }
                } else if let Some(jid) = self.spawn_joint_link(ba, bb, cfg) {
                    self.joint_slots.push(JointSlot {
                        entity: ea, target: cfg.target, joint_id: jid,
                        config_hash: ch, seen: stamp, broken_reported: false,
                    });
                }
            }
        }
        let mut i = 0;
        while i < self.joint_slots.len() {
            if self.joint_slots[i].seen != stamp {
                let jid = self.joint_slots[i].joint_id;
                self.phys.remove_joint(jid);
                self.joint_slots.swap_remove(i);
            } else {
                i += 1;
            }
        }
        if !updates.is_empty() {
            let ev_break = Text(world.texts.put("joint_break").0);
            for (e, broken_val, emit) in updates {
                let _ = world.set(e, JointLink::NAME, "broken", &Value::U32(broken_val));
                if emit {
                    let at = match world.get(e, "place", "position") {
                        Ok(Value::Vec3(p)) => p,
                        _ => Vec3::ZERO,
                    };
                    world.events.send(Event {
                        kind: ev_break, source: e, target: e, value: 1.0, at,
                    });
                }
            }
        }
    }

    fn spawn_joint_link(&mut self, ba: BodyId, bb: BodyId, c: &JointLink) -> Option<JointId> {
        if c.ignore_pair != 0 {
            self.set_pair_ignore(ba, bb, true);
        }
        let ra = self.phys.rotation(ba).unwrap_or(Quat::IDENTITY);
        let rb = self.phys.rotation(bb).unwrap_or(Quat::IDENTITY);
        let fa = frame_from_axis(c.axis);
        let fb = (rb.conjugate() * ra * fa).normalize();
        let lim = c.limit_on != 0;
        let mot = c.motor_on != 0;
        let kind = match c.kind {
            0 => JointKind::Fixed,
            1 => JointKind::Hinge {
                limit_enabled: lim,
                min_angle: c.min_val,
                max_angle: c.max_val.max(c.min_val),
                motor_enabled: mot,
                motor_speed: c.motor_speed,
                max_motor_torque: c.motor_force.max(0.0),
                spring_hertz: c.spring_hz.max(0.0),
                spring_damping: c.spring_damp.max(0.0),
                spring_target: 0.0,
            },
            2 => JointKind::Slider {
                limit_enabled: lim,
                min_pos: c.min_val,
                max_pos: c.max_val.max(c.min_val),
                motor_enabled: mot,
                motor_speed: c.motor_speed,
                max_motor_force: c.motor_force.max(0.0),
                spring_hertz: c.spring_hz.max(0.0),
                spring_damping: c.spring_damp.max(0.0),
                spring_target: 0.0,
            },
            3 => JointKind::Ball {
                cone_limit: if lim { c.max_val.max(0.0) } else { aero_math::PI },
                twist_limit: if lim { c.min_val.abs() } else { aero_math::PI },
                side_limit: aero_math::PI,
            },
            4 => JointKind::Rope { max_length: c.max_val.max(0.01) },
            _ => JointKind::Distance {
                length: c.rest_len.max(0.0),
                hertz: c.spring_hz.max(0.0),
                damping: c.spring_damp.max(0.0),
            },
        };
        let jd = JointDesc {
            a: ba, b: bb,
            anchor_a: c.anchor_a, anchor_b: c.anchor_b,
            frame_a: fa, frame_b: fb,
            kind,
            break_force: c.break_force.max(0.0),
            break_torque: c.break_torque.max(0.0),
        };
        self.phys.add_joint(jd).ok()
    }

    fn clear_all_joints(&mut self) {
        for s in self.joint_slots.drain(..) {
            self.phys.remove_joint(s.joint_id);
        }
    }

    pub(crate) fn sync_doors(&mut self, world: &mut World, stamp: u32) {
        if world.table(Door::NAME).is_err() {
            for s in self.door_slots.drain(..) { self.phys.remove_joint(s.joint_id); }
            return;
        }
        let mut angle_out: Vec<(Entity, f32)> = Vec::new();
        {
            let (ents, list) = rows::<Door>(world);
            let mut walkers: Vec<(Vec3, Vec3)> = Vec::new();
            if list.iter().any(|d| d.near > 0.0) && world.table(Walker::NAME).is_ok() {
                let (who, all) = rows::<Walker>(world);
                walkers.extend(who.iter().zip(all).filter_map(|(e, w)| Some((aero_script::placed(world, *e)?.position, w.wish))));
            }
            for (row, d) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(b_door) = self.body_of(ea) else { continue };
                let hangs = self.door_slots.iter().any(|s| s.entity == ea);
                let Some(b_frame) = (if !d.frame.is_none() { self.body_of(d.frame) } else if hangs { Some(b_door) } else { self.stands_at(b_door, d.hinge_offset) }) else {
                    continue;
                };
                let (min_a, max_a) = if d.near > 0.0 {
                    (-d.open_angle.abs(), d.open_angle.abs())
                } else if d.open_angle >= 0.0 {
                    (0.0, d.open_angle)
                } else {
                    (d.open_angle, 0.0)
                };
                let slot_idx = if let Some(idx) = self.door_slots.iter().position(|s| s.entity == ea) {
                    self.door_slots[idx].seen = stamp;
                    idx
                } else {
                    self.set_pair_ignore(b_frame, b_door, true);
                    let pf = self.phys.position(b_frame).unwrap_or(Vec3::ZERO);
                    let rf = self.phys.rotation(b_frame).unwrap_or(Quat::IDENTITY);
                    let pd = self.phys.position(b_door).unwrap_or(Vec3::ZERO);
                    let rd = self.phys.rotation(b_door).unwrap_or(Quat::IDENTITY);
                    let anchor_w = pd + rd * d.hinge_offset;
                    let fa = (rf.conjugate() * rd * frame_from_axis(d.axis)).normalize();
                    let fb = frame_from_axis(d.axis);
                    let jd = JointDesc {
                        a: b_frame, b: b_door,
                        anchor_a: rf.conjugate() * (anchor_w - pf),
                        anchor_b: d.hinge_offset,
                        frame_a: fa, frame_b: fb,
                        kind: JointKind::Hinge {
                            limit_enabled: true,
                            min_angle: min_a, max_angle: max_a,
                            motor_enabled: true, motor_speed: 0.0,
                            max_motor_torque: d.torque.max(0.0),
                            spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
                        },
                        break_force: 0.0, break_torque: 0.0,
                    };
                    let Ok(jid) = self.phys.add_joint(jd) else { continue };
                    self.door_slots.push(DoorSlot {
                        entity: ea, frame: d.frame, joint_id: jid, base_rot: rd, seen: stamp, lets: 0.0,
                    });
                    self.door_slots.len() - 1
                };
                let slot = self.door_slots[slot_idx];
                if self.phys.is_joint_broken(slot.joint_id) != Some(false) {
                    // What it hung from is gone.
                    continue;
                }
                let rd = self.phys.rotation(b_door).unwrap_or(slot.base_rot);
                let ax_w = (slot.base_rot * d.axis.normalize_or(Vec3::Y)).normalize_or(Vec3::Y);
                let mut dq = rd * slot.base_rot.conjugate();
                if dq.w < 0.0 { dq = Quat::new(-dq.x, -dq.y, -dq.z, -dq.w); }
                let cur_ang = 2.0 * aero_math::atan2(dq.vector().dot(ax_w), dq.w);
                if d.near > 0.0 {
                    let leaf = slot.base_rot * -d.hinge_offset;
                    let hinge = self.phys.position(b_door).unwrap_or(Vec3::ZERO) + rd * d.hinge_offset;
                    let middle = hinge + leaf;
                    // The nearest who comes. Once it is open it waits for everybody around.
                    let comes = walkers.iter().filter_map(|(at, wish)| {
                        let way = middle - *at;
                        let far = way.xz().length();
                        let is_meant = slot.lets != 0.0 || wish.xz().dot(way.xz()) > 0.5 * far * wish.xz().length() && wish.xz().length() > 0.1;
                        (far < d.near && way.y.abs() < 1.8 && is_meant).then_some((far, way))
                    }).min_by(|a, b| a.0.total_cmp(&b.0));
                    self.door_slots[slot_idx].lets = match comes {
                        None => 0.0,
                        Some(_) if slot.lets != 0.0 => slot.lets,
                        Some((_, way)) => if ax_w.cross(leaf).dot(way) > 0.0 { d.open_angle.abs() } else { -d.open_angle.abs() },
                    };
                }
                let target_ang = if d.open != 0 { d.open_angle } else { self.door_slots[slot_idx].lets };
                let err = target_ang - cur_ang;
                let mspd = (err * 6.0).clamp(-d.speed.abs(), d.speed.abs());
                self.phys.update_hinge_motor(slot.joint_id, mspd, d.torque.max(0.0), min_a, max_a);
                if err.abs() > 0.02 { self.phys.wake_body(b_door); }
                if (d.angle - cur_ang).abs() > 1e-4 { angle_out.push((ea, cur_ang)); }
            }
        }
        let mut i = 0;
        while i < self.door_slots.len() {
            if self.door_slots[i].seen != stamp {
                self.phys.remove_joint(self.door_slots[i].joint_id);
                self.door_slots.swap_remove(i);
            } else { i += 1; }
        }
        for (e, a) in angle_out {
            let _ = world.set(e, Door::NAME, "angle", &Value::F32(a));
        }
    }

    /// What stands still where a door has its hinge.
    fn stands_at(&self, door: BodyId, hinge: Vec3) -> Option<BodyId> {
        let at = self.phys.position(door)? + self.phys.rotation(door)? * hinge;
        let mut around = Vec::new();
        self.phys.overlap_aabb(&aero_math::Aabb::around(at, Vec3::splat(0.12)), &aero_physics::QueryFilter::default(), &mut around);
        around.into_iter().filter(|b| *b != door && !self.phys.bodies.is_dynamic(b.index as usize)).min_by_key(|b| b.index)
    }

    pub(crate) fn sync_lifts(&mut self, world: &mut World, stamp: u32) {
        if world.table(Lift::NAME).is_err() {
            for s in self.lift_slots.drain(..) { self.phys.remove_joint(s.joint_id); }
            return;
        }
        let mut pos_out: Vec<(Entity, f32)> = Vec::new();
        {
            let (ents, list) = rows::<Lift>(world);
            for (row, l) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let (Some(b_lift), Some(b_rail)) = (self.body_of(ea), self.body_of(l.rail)) else {
                    continue;
                };
                let (lo, hi) = (l.min_height.min(l.max_height), l.min_height.max(l.max_height));
                let target = l.target.clamp(lo, hi);
                let slot_idx = if let Some(idx) = self.lift_slots.iter().position(|s| s.entity == ea) {
                    self.lift_slots[idx].seen = stamp;
                    idx
                } else {
                    self.set_pair_ignore(b_rail, b_lift, true);
                    let pr = self.phys.position(b_rail).unwrap_or(Vec3::ZERO);
                    let rr = self.phys.rotation(b_rail).unwrap_or(Quat::IDENTITY);
                    let pl = self.phys.position(b_lift).unwrap_or(Vec3::ZERO);
                    let rl = self.phys.rotation(b_lift).unwrap_or(Quat::IDENTITY);
                    let ax = l.axis.normalize_or(Vec3::Y);
                    let fa = frame_from_axis(ax);
                    let fb = (rl.conjugate() * rr * fa).normalize();
                    let jd = JointDesc {
                        a: b_rail, b: b_lift,
                        anchor_a: rr.conjugate() * (pl - pr),
                        anchor_b: Vec3::ZERO,
                        frame_a: fa, frame_b: fb,
                        kind: JointKind::Slider {
                            limit_enabled: true, min_pos: lo, max_pos: hi,
                            motor_enabled: true, motor_speed: 0.0,
                            max_motor_force: l.force.max(0.0),
                            spring_hertz: 0.0, spring_damping: 0.0, spring_target: 0.0,
                        },
                        break_force: 0.0, break_torque: 0.0,
                    };
                    let Ok(jid) = self.phys.add_joint(jd) else { continue };
                    self.lift_slots.push(LiftSlot {
                        entity: ea, rail: l.rail, joint_id: jid,
                        base_pos: pl, axis: (rr * ax).normalize_or(Vec3::Y), seen: stamp,
                    });
                    self.lift_slots.len() - 1
                };
                let slot = self.lift_slots[slot_idx];
                let pl = self.phys.position(b_lift).unwrap_or(slot.base_pos);
                let cur = (pl - slot.base_pos).dot(slot.axis);
                let err = target - cur;
                let mspd = (err * 5.0).clamp(-l.speed.abs(), l.speed.abs());
                self.phys.update_slider_motor(slot.joint_id, mspd, l.force.max(0.0), lo, hi);
                if err.abs() > 0.01 { self.phys.wake_body(b_lift); }
                pos_out.push((ea, cur));
            }
        }
        let mut i = 0;
        while i < self.lift_slots.len() {
            if self.lift_slots[i].seen != stamp {
                self.phys.remove_joint(self.lift_slots[i].joint_id);
                self.lift_slots.swap_remove(i);
            } else { i += 1; }
        }
        for (e, p) in pos_out {
            let _ = world.set(e, Lift::NAME, "position", &Value::F32(p));
        }
    }
}
