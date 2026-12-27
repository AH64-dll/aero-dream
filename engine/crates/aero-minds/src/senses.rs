//! Perception systems (`Eyes`, `Ears`, `Noise`, `SenseTag`) with fading memory and events.

use crate::components::{Ears, Eyes, Noise, SenseTag};
use crate::Minds;
use aero_math::Vec3;
use aero_nav::{can_see, hear_intensity, SenseKind, SenseMemory, SightConfig, SoundStimulus};
use aero_script::{rows, Component, Walker};
use aero_world::{Entity, Event, Text, Value, World};

#[derive(Clone, Debug)]
pub(crate) struct EyeSlot {
    pub entity: Entity,
    pub visible: Vec<Entity>,
    pub memory: SenseMemory,
    pub seen: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct EarSlot {
    pub entity: Entity,
    pub memory: SenseMemory,
    pub seen: u32,
}

struct NoisePulse {
    entity: Entity,
    pos: Vec3,
    radius: f32,
    loudness: f32,
    tag: u16,
}

impl Minds {
    /// Emits a one-shot sound stimulus directly from game code for the current tick.
    pub fn emit_sound(&mut self, source: Entity, pos: Vec3, radius: f32, loudness: f32, tag: u16) {
        if pos.is_finite() && radius.is_finite() && radius > 0.0 && loudness.is_finite() && loudness > 0.0 {
            self.queued_sounds.push((source, pos, radius, loudness, tag));
        }
    }

    pub(crate) fn step_senses(&mut self, world: &mut World, dt: f32, stamp: u32, sight: Option<crate::Sight>) {
        let has_eyes = world.table(Eyes::NAME).map(|t| !t.is_empty()).unwrap_or(false);
        let has_ears = world.table(Ears::NAME).map(|t| !t.is_empty()).unwrap_or(false);
        if !has_eyes && !has_ears {
            self.eye_slots.clear();
            self.ear_slots.clear();
            self.queued_sounds.clear();
            return;
        }
        let mut ev_sees_list: Vec<(Entity, Entity, f32, Vec3)> = Vec::new();
        let mut ev_loses_list: Vec<(Entity, Entity, f32, Vec3)> = Vec::new();
        let mut ev_hears_list: Vec<(Entity, Entity, f32, Vec3)> = Vec::new();

        // 1. Eyes: sight cone + raycast occlusion + fading memory.
        if has_eyes {
            let has_tags = world.table(SenseTag::NAME).map(|t| !t.is_empty()).unwrap_or(false);
            let mut candidates: Vec<(Entity, Vec3, u32)> = Vec::new();
            if has_tags {
                let (t_ents, tags) = rows::<SenseTag>(world);
                for (r, tg) in tags.iter().enumerate() {
                    if let (Some(e), Some(p)) = (world.entity(t_ents[r]), aero_script::placed(world, t_ents[r])) {
                        if p.position.is_finite() {
                            candidates.push((e, p.position, tg.bits));
                        }
                    }
                }
            } else {
                // Nobody wants to be told that a guard sees the floor.
                let (w_ents, _) = rows::<Walker>(world);
                for id in w_ents {
                    if let (Some(e), Some(p)) = (world.entity(*id), aero_script::placed(world, *id)) {
                        if p.position.is_finite() {
                            candidates.push((e, p.position, u32::MAX));
                        }
                    }
                }
            }
            candidates.sort_by_key(|c| (c.0.index, c.0.generation));

            let mut eye_writes: Vec<(Entity, Entity, Vec3, u32)> = Vec::new();
            {
                let (e_ents, eyes_list) = rows::<Eyes>(world);
                for (r, ey) in eyes_list.iter().enumerate() {
                    let Some(ea) = world.entity(e_ents[r]) else { continue };
                    let Some(place) = aero_script::placed(world, e_ents[r]) else { continue };
                    let decay = if ey.memory_time > 0.05 { 2.3 / ey.memory_time } else { 100.0 };
                    let idx = if let Some(p) = self.eye_slots.iter().position(|s| s.entity == ea) {
                        self.eye_slots[p].seen = stamp;
                        self.eye_slots[p].memory.decay_rate = decay;
                        p
                    } else {
                        self.eye_slots.push(EyeSlot {
                            entity: ea, visible: Vec::new(),
                            memory: SenseMemory::new(decay, 0.1), seen: stamp,
                        });
                        self.eye_slots.len() - 1
                    };
                    let eye_pos = place.position + Vec3::new(0.0, ey.eye_height, 0.0);
                    let fwd = place.forward();
                    let nav_cfg = SightConfig {
                        range: ey.range.max(0.1),
                        half_fov_h: ey.half_fov.clamp(0.05, aero_math::PI),
                        half_fov_v: ey.half_pitch.clamp(0.05, aero_math::PI * 0.5),
                    };
                    let mut now_visible = Vec::new();
                    for &(ce, cp, bits) in &candidates {
                        if ce == ea || (has_tags && (bits & ey.mask) == 0) {
                            continue;
                        }
                        let target_pt = cp + Vec3::new(0.0, ey.eye_height.min(1.0), 0.0);
                        if can_see(eye_pos, fwd, &nav_cfg, target_pt, |a, b| match sight {
                            Some(sight) => sight(ea, ce, a, b),
                            None => self.segment_visible(a, b),
                        }) {
                            now_visible.push(ce);
                        }
                    }
                    let slot = &mut self.eye_slots[idx];
                    slot.memory.update(dt);
                    for &ve in &now_visible {
                        let vp = candidates.iter().find(|c| c.0 == ve).map(|c| c.1).unwrap_or(Vec3::ZERO);
                        let was_seen = slot.visible.contains(&ve);
                        slot.memory.observe(ve.index, vp, 1.0, SenseKind::Sight);
                        if !was_seen {
                            ev_sees_list.push((ea, ve, (vp - eye_pos).length(), vp));
                        }
                    }
                    for &old_e in &slot.visible {
                        if !now_visible.contains(&old_e) {
                            let lp = slot.memory.entries.iter()
                                .find(|m| m.id == old_e.index)
                                .map(|m| m.last_pos)
                                .unwrap_or(Vec3::ZERO);
                            ev_loses_list.push((ea, old_e, 0.0, lp));
                        }
                    }
                    slot.visible = now_visible;
                    let (best_e, best_p, seeing) = if let Some(be) = slot.memory.best() {
                        let ent = world.entity(be.id).unwrap_or(Entity::NONE);
                        let is_now = slot.visible.contains(&ent) as u32;
                        (ent, be.last_pos, is_now)
                    } else {
                        (Entity::NONE, Vec3::ZERO, 0)
                    };
                    eye_writes.push((ea, best_e, best_p, seeing));
                }
            }
            self.eye_slots.retain(|s| s.seen == stamp);
            for (e, bt, bp, sg) in eye_writes {
                let _ = world.set(e, Eyes::NAME, "best_target", &Value::Entity(bt));
                let _ = world.set(e, Eyes::NAME, "best_pos", &Value::Vec3(bp));
                let _ = world.set(e, Eyes::NAME, "seeing", &Value::U32(sg));
            }
        } else {
            self.eye_slots.clear();
        }

        // 2. Ears + Noise pulses: distance falloff + memory + `hears` event.
        if has_ears {
            let mut pulses = Vec::new();
            for (src, pos, radius, loudness, tag) in self.queued_sounds.drain(..) {
                pulses.push(NoisePulse { entity: src, pos, radius, loudness, tag });
            }
            if world.table(Noise::NAME).is_ok() {
                let (n_ents, noises) = rows::<Noise>(world);
                for (r, nz) in noises.iter().enumerate() {
                    let Some(en) = world.entity(n_ents[r]) else { continue };
                    let Some(p) = aero_script::placed(world, n_ents[r]) else { continue };
                    let prev = self.noise_triggers.get(&en).copied();
                    self.noise_triggers.insert(en, nz.trigger);
                    let fired = match prev {
                        Some(old) => nz.trigger != old,
                        None => nz.trigger != 0,
                    };
                    if fired && nz.radius > 0.0 && nz.loudness > 0.0 && p.position.is_finite() {
                        pulses.push(NoisePulse {
                            entity: en, pos: p.position,
                            radius: nz.radius, loudness: nz.loudness, tag: nz.tag as u16,
                        });
                    }
                }
            }
            let mut ear_writes: Vec<(Entity, Entity, Vec3, f32)> = Vec::new();
            {
                let (er_ents, ears_list) = rows::<Ears>(world);
                for (r, ea_cfg) in ears_list.iter().enumerate() {
                    let Some(ea) = world.entity(er_ents[r]) else { continue };
                    let Some(place) = aero_script::placed(world, er_ents[r]) else { continue };
                    let decay = if ea_cfg.memory_time > 0.05 { 2.3 / ea_cfg.memory_time } else { 100.0 };
                    let idx = if let Some(p) = self.ear_slots.iter().position(|s| s.entity == ea) {
                        self.ear_slots[p].seen = stamp;
                        self.ear_slots[p].memory.decay_rate = decay;
                        p
                    } else {
                        self.ear_slots.push(EarSlot {
                            entity: ea, memory: SenseMemory::new(decay, 0.05), seen: stamp,
                        });
                        self.ear_slots.len() - 1
                    };
                    let slot = &mut self.ear_slots[idx];
                    slot.memory.update(dt);
                    let mult = ea_cfg.range_mult.max(0.0);
                    for pulse in &pulses {
                        if pulse.entity == ea { continue; }
                        let stim = SoundStimulus {
                            source_id: pulse.entity.index,
                            position: pulse.pos,
                            radius: pulse.radius * mult,
                            loudness: pulse.loudness,
                            tag: pulse.tag,
                        };
                        let lvl = hear_intensity(place.position, ea_cfg.threshold, &stim);
                        if lvl > 0.0 {
                            slot.memory.observe(
                                pulse.entity.index, pulse.pos, lvl.min(1.0), SenseKind::Hearing,
                            );
                            ev_hears_list.push((ea, pulse.entity, lvl, pulse.pos));
                        }
                    }
                    let (src, pos, loud) = if let Some(be) = slot.memory.best() {
                        (world.entity(be.id).unwrap_or(Entity::NONE), be.last_pos, be.confidence)
                    } else {
                        (Entity::NONE, Vec3::ZERO, 0.0)
                    };
                    ear_writes.push((ea, src, pos, loud));
                }
            }
            self.ear_slots.retain(|s| s.seen == stamp);
            for (e, src, pos, loud) in ear_writes {
                let _ = world.set(e, Ears::NAME, "last_source", &Value::Entity(src));
                let _ = world.set(e, Ears::NAME, "last_pos", &Value::Vec3(pos));
                let _ = world.set(e, Ears::NAME, "heard_loudness", &Value::F32(loud));
            }
        } else {
            self.ear_slots.clear();
            self.queued_sounds.clear();
        }

        if !ev_sees_list.is_empty() || !ev_loses_list.is_empty() || !ev_hears_list.is_empty() {
            if self.ev_sees == 0 {
                self.ev_sees = world.texts.put("sees").0;
                self.ev_loses = world.texts.put("loses").0;
                self.ev_hears = world.texts.put("hears").0;
            }
            for (src, tgt, dist, at) in ev_sees_list {
                let kind = Text(self.ev_sees);
                world.events.send(Event { kind, source: src, target: tgt, value: dist, at });
            }
            for (src, tgt, age, at) in ev_loses_list {
                let kind = Text(self.ev_loses);
                world.events.send(Event { kind, source: src, target: tgt, value: age, at });
            }
            for (src, tgt, lvl, at) in ev_hears_list {
                let kind = Text(self.ev_hears);
                world.events.send(Event { kind, source: src, target: tgt, value: lvl, at });
            }
        }
    }
}
