//! 2D joint component synchronization onto `aero_physics2d` joints.

use crate::components::JointLink2D;
use crate::Mechanics2D;
use aero_physics2d::{BodyId2D, JointDesc2D, JointId2D, JointKind2D};
use aero_script::{rows, Component};
use aero_world::{Entity, Event, Text, Value, World};

#[derive(Clone, Copy, Debug)]
pub(crate) struct JointSlot2D {
    pub entity: Entity,
    pub target: Entity,
    pub joint_id: JointId2D,
    pub config_hash: u64,
    pub seen: u32,
    pub broken_reported: bool,
}

fn hash_joint_2d(c: &JointLink2D) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, v: u64| { *h ^= v; *h = h.wrapping_mul(0x100_0000_01b3); };
    mix(&mut h, c.target.index as u64);
    mix(&mut h, c.target.generation as u64);
    mix(&mut h, c.kind as u64);
    for f in [
        c.anchor_a.x, c.anchor_a.y, c.anchor_b.x, c.anchor_b.y, c.axis.x, c.axis.y,
        c.min_val, c.max_val, c.rest_len, c.spring_hz, c.spring_damp, c.motor_speed,
        c.motor_force, c.break_force,
    ] {
        mix(&mut h, f.to_bits() as u64);
    }
    mix(&mut h, c.limit_on as u64);
    mix(&mut h, c.motor_on as u64);
    mix(&mut h, c.ignore_pair as u64);
    h
}

impl Mechanics2D {
    pub(crate) fn sync_joints(&mut self, world: &mut World, stamp: u32) {
        if world.table(JointLink2D::NAME).is_err() {
            for s in self.joint_slots.drain(..) { self.phys.remove_joint(s.joint_id); }
            return;
        }
        let mut updates: Vec<(Entity, u32, bool)> = Vec::new();
        {
            let (ents, list) = rows::<JointLink2D>(world);
            for (row, c) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let (Some(ba), Some(bb)) = (self.body_of(ea), self.body_of(c.target)) else {
                    continue;
                };
                if ba == bb { continue; }
                let ch = hash_joint_2d(c);
                if let Some(idx) = self.joint_slots.iter().position(|s| s.entity == ea) {
                    self.joint_slots[idx].seen = stamp;
                    if self.joint_slots[idx].config_hash == ch && self.joint_slots[idx].target == c.target {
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
                    if let Some(jid) = self.spawn_joint(ba, bb, c) {
                        let s = &mut self.joint_slots[idx];
                        s.joint_id = jid;
                        s.target = c.target;
                        s.config_hash = ch;
                        s.broken_reported = false;
                        updates.push((ea, 0, false));
                    }
                } else if let Some(jid) = self.spawn_joint(ba, bb, c) {
                    self.joint_slots.push(JointSlot2D {
                        entity: ea, target: c.target, joint_id: jid,
                        config_hash: ch, seen: stamp, broken_reported: false,
                    });
                }
            }
        }
        let mut i = 0;
        while i < self.joint_slots.len() {
            if self.joint_slots[i].seen != stamp {
                self.phys.remove_joint(self.joint_slots[i].joint_id);
                self.joint_slots.swap_remove(i);
            } else { i += 1; }
        }
        if !updates.is_empty() {
            let ev_b = Text(world.texts.put("joint_break").0);
            for (e, val, emit) in updates {
                let _ = world.set(e, JointLink2D::NAME, "broken", &Value::U32(val));
                if emit {
                    let at = match world.get(e, "place", "position") {
                        Ok(Value::Vec3(p)) => p,
                        _ => aero_math::Vec3::ZERO,
                    };
                    world.events.send(Event { kind: ev_b, source: e, target: e, value: 1.0, at });
                }
            }
        }
    }

    fn spawn_joint(&mut self, ba: BodyId2D, bb: BodyId2D, c: &JointLink2D) -> Option<JointId2D> {
        if c.ignore_pair != 0 {
            let g = (ba.index.min(bb.index) + 1) | 0x8000_0000;
            self.phys.set_ignore_group(ba, g);
            self.phys.set_ignore_group(bb, g);
        }
        let lim = c.limit_on != 0;
        let mot = c.motor_on != 0;
        let kind = match c.kind {
            0 => JointKind2D::Fixed {
                ref_angle: self.phys.angle(bb).unwrap_or(0.0) - self.phys.angle(ba).unwrap_or(0.0),
            },
            1 => JointKind2D::Hinge {
                limit_enabled: lim,
                min_angle: c.min_val, max_angle: c.max_val.max(c.min_val),
                motor_enabled: mot, motor_speed: c.motor_speed,
                max_motor_torque: c.motor_force.max(0.0),
            },
            2 => JointKind2D::Slider {
                axis_a: c.axis.normalize_or(aero_math::Vec2::X),
                limit_enabled: lim,
                min_pos: c.min_val, max_pos: c.max_val.max(c.min_val),
                motor_enabled: mot, motor_speed: c.motor_speed,
                max_motor_force: c.motor_force.max(0.0),
            },
            3 => JointKind2D::Distance {
                length: c.rest_len.max(0.0), hertz: 0.0, damping: 0.0,
            },
            4 => JointKind2D::Rope { max_length: c.max_val.max(0.01) },
            _ => JointKind2D::Distance {
                length: c.rest_len.max(0.0),
                hertz: c.spring_hz.max(0.5),
                damping: c.spring_damp.max(0.0),
            },
        };
        let jd = JointDesc2D {
            a: ba, b: bb,
            anchor_a: c.anchor_a, anchor_b: c.anchor_b,
            kind, break_force: c.break_force.max(0.0), break_torque: 0.0,
        };
        self.phys.add_joint(jd).ok()
    }
}
