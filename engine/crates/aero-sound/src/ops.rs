//! Internal `SoundSystem` helpers for async file drain, auto Foley, and room reverb blending.
use aero_audio::{Command, DistanceCurve, EffectDesc, PlayParams, SoundId, Voice3D};
use aero_math::Vec3;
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
                if let Ok(id) = h.register_sound(buffer) {
                    self.cache.insert(name.clone(), SoundEntry { id, sample_rate: sr, duration_sec: dur });
                    if is_reload { self.restart_reloaded_voices(&name, id); }
                }
            } else {
                let id = SoundId(self.cache.len() as u32);
                self.cache.insert(name, SoundEntry { id, sample_rate: sr, duration_sec: dur });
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
        self.play_oneshot_reach(name, pos, gain, 25.0, heard_raw, ent);
    }

    pub(crate) fn play_oneshot_reach(
        &mut self,
        name: &str,
        pos: Vec3,
        gain: f32,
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
            let p = PlayParams { bus: BUS_SFX, gain, pitch: self.levels.slow_of(BUS_SFX), spatial: Some(sp), ..PlayParams::default() };
            let _ = h.play(sid, p);
        }
    }

    pub(crate) fn step_auto_sounds(&mut self, world: &World, heard_raw: &mut Vec<HeardSound>) {
        if !self.auto_sounds { return; }
        if world.tick != self.last_event_tick {
            self.last_event_tick = world.tick;
            for ev in world.events.last() {
                let kind = world.texts.get(ev.kind);
                let pos = if ev.at.length_squared() > 1e-6 {
                    ev.at
                } else { read_place(world, ev.target).0 };
                match kind {
                    "hit" | "impact" => {
                        let mat = self.surface_mat.as_ref().map_or("stone", |f| f(pos));
                        let gain = (0.35 + (ev.value.abs() * 0.1).min(0.65)).clamp(0.15, 1.0);
                        self.play_oneshot(&format!("impact_{mat}"), pos, gain, heard_raw, ev.target);
                    }
                    "splash" => {
                        let gain = (0.28 + (ev.value.abs() * 0.10).min(0.72)).clamp(0.15, 1.0);
                        self.play_oneshot_reach("splash", pos, gain, 32.0, heard_raw, ev.target);
                    }
                    "blast" => {
                        let boost = aero_math::ln(ev.value.max(1.0)) * 0.12;
                        let gain = (0.45 + boost.min(0.55)).clamp(0.35, 1.0);
                        self.play_oneshot_reach("blast", pos, gain, 85.0, heard_raw, ev.target);
                    }
                    _ => {}
                }
            }
        }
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
