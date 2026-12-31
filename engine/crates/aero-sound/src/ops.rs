//! Internal `SoundSystem` helpers for async file drain, auto Foley, and room reverb blending.
use aero_audio::{Command, DistanceCurve, EffectDesc, PlayParams, SoundId, Voice3D};
use aero_math::{powf, Vec3};
use aero_script::components::Walker;
use aero_script::Component;
use aero_world::{Entity, Value, World};
use crate::file_loader::LoadEvent;
use crate::heard::{classify_direction, HeardSound};
use crate::resolve::{blend_rooms, read_place};
use crate::types::{SoundEntry, BUS_SFX};
use crate::SoundSystem;

impl SoundSystem {
    pub(crate) fn drain_loader(&mut self) {
        let Some(loader) = self.loader.as_mut() else { return };
        let events = loader.poll();
        if !loader.log_lines.is_empty() { self.log_lines.append(&mut loader.log_lines); }
        for evt in events {
            let LoadEvent::Ready { name, buffer, is_reload } = evt else { continue };
            let sr = buffer.sample_rate.max(1000.0);
            let dur = buffer.frames() as f64 / sr as f64;
            if let Some(h) = &mut self.handle {
                let known = self.cache.get(&name).map(|s| s.id);
                let id = match known {
                    Some(id) => h.replace_sound(id, buffer).map(|()| id),
                    None => {
                        self.make_room();
                        let Some(h) = &mut self.handle else { continue };
                        h.register_sound(buffer)
                    }
                };
                if let Ok(id) = id {
                    self.cache.insert(name.clone(), SoundEntry { id, sample_rate: sr, duration_sec: dur, used: self.stamp });
                    if is_reload { self.restart_reloaded_voices(&name, id); }
                }
            } else {
                let id = SoundId(self.cache.len() as u32);
                self.cache.insert(name, SoundEntry { id, sample_rate: sr, duration_sec: dur, used: self.stamp });
            }
        }
    }

    fn restart_reloaded_voices(&mut self, name: &str, id: SoundId) {
        let Some(h) = &mut self.handle else { return };
        for v in self.voices.values_mut() {
            if v.source_name == name && v.active {
                if let Some(old) = v.voice_id.take() { let _ = h.send(Command::Stop { id: old }); }
                let p = PlayParams {
                    bus: v.bus, gain: v.gain, pitch: v.pitch, looping: v.looping, ..PlayParams::default()
                };
                v.voice_id = h.play(id, p).ok();
            }
        }
    }

    pub(crate) fn play_oneshot(
        &mut self, name: &str, pos: Vec3, gain: f32, heard_raw: &mut Vec<HeardSound>, ent: Entity,
    ) {
        self.play_oneshot_reach(name, pos, gain, 1.0, 25.0, heard_raw, ent);
    }

    /// The strongest hits of a tick, as loud as their energy and as deep as what fell is heavy. A collapse has thousands:
    /// what is near a louder one that just sounded isn't heard.
    fn play_hits(&mut self, all: &[aero_game::Hit], tick: u64, heard_raw: &mut Vec<HeardSound>) {
        const SOON: u64 = 7;
        self.recent.retain(|r| r.0 <= tick && tick - r.0 < SOON);
        let mut left = 5usize.min(18usize.saturating_sub(self.recent.len()));
        for h in all {
            if left == 0 { break; }
            if !h.at.is_finite() || !(h.impulse * h.speed).is_finite() { continue; }
            let chance = (tick ^ (h.who.index as u64) << 20).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56;
            let uneven = 0.94 + chance as f32 * (0.12 / 255.0);
            if h.is_step {
                let on = match h.on { "brick" | "glass" => "stone", "flesh" => "dirt", other => other };
                self.play_oneshot_reach(&format!("step_{on}"), h.at, 0.45, uneven, 25.0, heard_raw, h.who);
                continue;
            }
            let energy = h.impulse * h.speed;
            if energy < 0.4 { continue; }
            let is_soft = [h.of, h.on].iter().any(|s| matches!(*s, "dirt" | "flesh"));
            let gain = (0.12 * powf(energy, 0.28) * if is_soft { 0.7 } else { 1.0 }).clamp(0.05, 1.0);
            if self.recent.iter().any(|r| (r.1 - h.at).length_squared() < 2.0 && gain < r.2 * 1.3) { continue; }
            let pitch = (powf(h.impulse / h.speed.max(0.1) / 8.0, -0.12)).clamp(0.55, 1.7) * uneven;
            let reach = 15.0 + 45.0 * gain;
            let rank = |s: &str| ["glass", "metal", "wood", "stone", "brick", "flesh", "dirt", "water"].iter().position(|x| *x == s).unwrap_or(3);
            let (first, second) = if rank(h.of) <= rank(h.on) { (h.of, h.on) } else { (h.on, h.of) };
            let name = |s: &str| match s {
                "brick" => "impact_stone".to_string(),
                "water" => "splash".to_string(),
                other => format!("impact_{other}"),
            };
            self.play_oneshot_reach(&name(first), h.at, gain, pitch, reach, heard_raw, h.who);
            if gain > 0.35 && name(first) != name(second) {
                self.play_oneshot_reach(&name(second), h.at, gain * 0.5, pitch, reach, heard_raw, h.who);
            }
            self.recent.push((tick, h.at, gain));
            left -= 1;
        }
    }

    pub(crate) fn play_oneshot_reach(
        &mut self,
        name: &str,
        pos: Vec3,
        gain: f32,
        pitch: f32,
        reach: f32,
        heard_raw: &mut Vec<HeardSound>,
        ent: Entity,
    ) {
        let Some((sid, _, _)) = self.resolve_sound(name) else { return };
        let dist = (pos - self.cam_pos).length();
        let loud = gain * (1.0 - dist / reach.max(0.1)).clamp(0.0, 1.0);
        if loud > 0.02 {
            heard_raw.push(HeardSound {
                entity: ent, name: name.to_string(),
                direction: classify_direction(self.cam_pos, self.cam_rot, pos),
                distance: dist, loudness: loud, occluded: false,
            });
        }
        if let Some(h) = &mut self.handle {
            let sp = Voice3D {
                position: pos, curve: DistanceCurve::Linear { min_dist: 1.0, max_dist: reach.max(0.1) },
                ..Voice3D::default()
            };
            let p = PlayParams { bus: BUS_SFX, gain, pitch: pitch * self.levels.slow_of(BUS_SFX), spatial: Some(sp), ..PlayParams::default() };
            let _ = h.play(sid, p);
        }
    }

    pub(crate) fn step_auto_sounds(&mut self, world: &World, heard_raw: &mut Vec<HeardSound>) {
        if !self.auto_sounds { return; }
        let mut has_hits = false;
        if world.tick != self.last_event_tick {
            self.last_event_tick = world.tick;
            let known = self.hits.clone();
            let known = known.as_ref().map(|h| h.borrow());
            has_hits = match known.as_ref().and_then(|h| h.of(world.tick)) {
                Some(all) => {
                    self.play_hits(all, world.tick, heard_raw);
                    true
                }
                None => false,
            };
            for ev in world.events.last() {
                let kind = world.texts.get(ev.kind);
                let pos = if ev.at.length_squared() > 1e-6 {
                    ev.at
                } else { read_place(world, ev.target).0 };
                match kind {
                    "hit" if has_hits => {}
                    "hit" | "impact" => {
                        let mat = self.surface_mat.as_ref().map_or("stone", |f| f(pos));
                        let gain = (0.35 + (ev.value.abs() * 0.1).min(0.65)).clamp(0.15, 1.0);
                        self.play_oneshot(&format!("impact_{mat}"), pos, gain, heard_raw, ev.target);
                    }
                    "splash" => {
                        let gain = (0.28 + (ev.value.abs() * 0.10).min(0.72)).clamp(0.15, 1.0);
                        self.play_oneshot_reach("splash", pos, gain, 1.0, 32.0, heard_raw, ev.target);
                    }
                    "rush" => {
                        let gain = (0.17 * aero_math::ln(1.0 + ev.value.abs() * 4.0)).clamp(0.03, 0.9);
                        // Never twice the same, or they would sound like a machine.
                        let pitch = 0.88 + 0.03 * (world.tick * 7 % 9) as f32;
                        self.play_oneshot_reach("rush", pos, gain, pitch, 18.0 + 60.0 * gain, heard_raw, ev.target);
                    }
                    "blast" => {
                        let boost = aero_math::ln(ev.value.max(1.0)) * 0.12;
                        let gain = (0.45 + boost.min(0.55)).clamp(0.35, 1.0);
                        self.play_oneshot_reach("blast", pos, gain, 1.0, 85.0, heard_raw, ev.target);
                    }
                    _ => {}
                }
            }
        }
        if has_hits { return; }
        let Ok(wtbl) = world.table(Walker::NAME) else { return };
        let walkers: Vec<Entity> = wtbl.entities().iter().filter_map(|&id| world.entity(id)).collect();
        for e in walkers {
            let grounded = matches!(world.get(e, Walker::NAME, "grounded"), Ok(Value::U32(1)));
            let (pos, _) = read_place(world, e);
            let entry = self.walk_dist.entry(e.index).or_insert((pos, 0.0));
            let d = pos - entry.0;
            let horiz = (d.x * d.x + d.z * d.z).sqrt();
            entry.0 = pos;
            if grounded && horiz > 1e-4 && horiz < 5.0 {
                entry.1 += horiz;
                if entry.1 >= 0.85 {
                    entry.1 -= 0.85;
                    let mat = self.surface_mat.as_ref().map_or("stone", |f| f(pos));
                    self.play_oneshot(&format!("step_{mat}"), pos, 0.45, heard_raw, e);
                }
            }
        }
    }

    pub(crate) fn update_rooms(&mut self, world: &World) {
        let target = blend_rooms(world, self.cam_pos).unwrap_or((1.0, 1.2, 0.0));
        let changed = (target.0 - self.last_room.0).abs() > 0.05
            || (target.1 - self.last_room.1).abs() > 0.05
            || (target.2 - self.last_room.2).abs() > 0.02;
        if !changed { return; }
        self.last_room = target;
        if let Some(h) = &mut self.handle {
            if target.2 <= 0.01 {
                let _ = h.send(Command::ClearBusEffect { bus: BUS_SFX, slot: 1 });
            } else {
                let _ = h.set_bus_effect(BUS_SFX, 1, &EffectDesc::FdnReverb {
                    size: target.0, rt60_sec: target.1, damping: 0.35, wet: target.2,
                });
            }
        }
    }
}
