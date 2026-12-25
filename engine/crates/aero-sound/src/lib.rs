//! World audio system bridging `Sound`, `Place`, and `Camera` components to `aero_audio::Mixer`.
//!
//! Never mutates `World`: in headless/simulated runs without a device, zero audio plays and
//! world bytes remain bit-identical.
pub mod heard;
pub mod resolve;
pub mod save;

use aero_audio::{
    AudioError, BusDesc, ChannelLayout, Command, DistanceCurve, EffectDesc, Listener, Mixer,
    MixerHandle, MusicCue, MusicDirector, PlayParams, Quantize, SoundBuffer, SoundCone, SoundId,
    Voice3D, VoiceId,
};
use aero_game::System;
use aero_jobs::Pool;
use aero_math::{Affine, Quat, Vec3};
use aero_script::component;
use aero_script::components::Sound;
use aero_script::Component;
use aero_world::{Entity, Value, World};
pub use heard::{classify_direction, HeardSound};
pub use resolve::builtin_synth;
use resolve::{infer_bus, pick_camera, read_meta, read_place};
use save::{decode_state, encode_state, SavedMusic, SavedVoice};
use std::collections::BTreeMap;

pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;
pub const BUS_MASTER: usize = 0;
pub const BUS_MUSIC: usize = 1;
pub const BUS_SFX: usize = 2;
pub const BUS_AMBIENCE: usize = 3;
pub const BUS_SPEECH: usize = 4;
pub const BUS_UI: usize = 5;

component! {
    /// Optional per-entity routing metadata layered onto `aero_script::components::Sound`.
    pub struct SoundMeta("sound_meta") {
        /// 1 music, 2 sfx, 3 ambience, 4 speech, 5 ui.
        bus: u32 = 2, 0.0..=5.0;
        hrtf: u32 = 0, 0.0..=1.0;
        priority: u32 = 128, 0.0..=255.0;
    }
}

/// Supplies decoded audio buffers for non-built-in sound names (e.g. `.wav`/`.ogg` assets).
pub trait SoundSource: Send {
    fn load(&self, name: &str) -> Option<SoundBuffer>;
}

/// Ray occlusion callback: `(origin, dir, max_dist) -> Some(hit_dist)` when blocked by geometry.
pub type WallRay = Box<dyn Fn(Vec3, Vec3, f32) -> Option<f32> + Send>;

struct SoundEntry {
    id: SoundId,
    sample_rate: f32,
    duration_sec: f64,
}

struct TrackedVoice {
    entity: Entity,
    source_name: String,
    voice_id: Option<VoiceId>,
    last_play: u32,
    cursor_sec: f64,
    duration_sec: f64,
    sample_rate: f32,
    looping: bool,
    bus: usize,
    gain: f32,
    pitch: f32,
    reach: f32,
    active: bool,
    seen_stamp: u32,
}

/// Builds the standard 6-bus engine mixer graph (speech automatically ducks music/sfx/ambience).
pub fn default_buses() -> Vec<BusDesc> {
    vec![
        BusDesc { name: "master".into(), parent: usize::MAX, gain: 1.0, sends: vec![] },
        BusDesc { name: "music".into(), parent: BUS_MASTER, gain: 0.85, sends: vec![] },
        BusDesc { name: "sfx".into(), parent: BUS_MASTER, gain: 1.0, sends: vec![] },
        BusDesc { name: "ambience".into(), parent: BUS_MASTER, gain: 0.8, sends: vec![] },
        BusDesc { name: "speech".into(), parent: BUS_MASTER, gain: 1.0, sends: vec![] },
        BusDesc { name: "ui".into(), parent: BUS_MASTER, gain: 0.9, sends: vec![] },
    ]
}

/// Returns a fill closure suitable for `aero_window::audio::AudioOut::open(fill)`.
pub fn audio_fill_callback(mut mixer: Mixer) -> Box<dyn FnMut(&mut [f32]) + Send> {
    Box::new(move |out: &mut [f32]| mixer.render(out))
}

/// Creates a live `(SoundSystem, audio_fill)` pair ready to hand the closure to `AudioOut::open`.
pub fn create_audio_pair(
    sample_rate: f32,
) -> Result<(SoundSystem, Box<dyn FnMut(&mut [f32]) + Send>), AudioError> {
    let (mixer, handle) = Mixer::new(sample_rate, ChannelLayout::Stereo, 256, 256, &default_buses())?;
    let mut sys = SoundSystem::with_handle(handle, sample_rate);
    sys.install_speech_ducking()?;
    Ok((sys, audio_fill_callback(mixer)))
}

/// `aero_game::game::System` syncing world entities and camera to `aero_audio::Mixer`.
pub struct SoundSystem {
    handle: Option<MixerHandle>,
    sample_rate: f32,
    sources: Option<Box<dyn SoundSource>>,
    wall_ray: Option<WallRay>,
    cache: BTreeMap<String, SoundEntry>,
    voices: BTreeMap<u32, TrackedVoice>,
    heard: Vec<HeardSound>,
    music_intensity: f32,
    music_cue: Option<usize>,
    music_cursor_sample: u64,
    music_clock_sample: u64,
    music_bpm: f32,
    stamp: u32,
    cam_pos: Vec3,
    cam_rot: Quat,
    seed: u64,
}

impl SoundSystem {
    /// Creates a headless sound system with no audio device (zero output, deterministic state).
    pub fn headless(sample_rate: f32) -> Self {
        Self {
            handle: None, sample_rate: sample_rate.max(8000.0), sources: None, wall_ray: None,
            cache: BTreeMap::new(), voices: BTreeMap::new(), heard: Vec::new(),
            music_intensity: 0.5, music_cue: None, music_cursor_sample: 0,
            music_clock_sample: 0, music_bpm: 120.0, stamp: 0,
            cam_pos: Vec3::ZERO, cam_rot: Quat::IDENTITY, seed: 1,
        }
    }

    pub fn with_handle(handle: MixerHandle, sample_rate: f32) -> Self {
        let mut s = Self::headless(sample_rate);
        s.handle = Some(handle);
        s
    }

    pub fn set_source_loader(&mut self, loader: Box<dyn SoundSource>) {
        self.sources = Some(loader);
    }

    pub fn set_wall_ray(&mut self, ray: WallRay) {
        self.wall_ray = Some(ray);
    }

    pub fn install_speech_ducking(&mut self) -> Result<(), AudioError> {
        let Some(h) = &mut self.handle else { return Ok(()) };
        let duck = EffectDesc::Compressor {
            threshold_db: -26.0,
            ratio: 8.0,
            attack_ms: 4.0,
            release_ms: 140.0,
            makeup_db: 0.0,
            sidechain_bus: Some(BUS_SPEECH),
        };
        h.set_bus_effect(BUS_MUSIC, 0, &duck)?;
        h.set_bus_effect(BUS_SFX, 0, &duck)?;
        h.set_bus_effect(BUS_AMBIENCE, 0, &duck)?;
        Ok(())
    }

    pub fn attach_music_cues(&mut self, cues: Vec<MusicCue>, bpm: f32) -> Result<(), AudioError> {
        self.music_bpm = bpm.clamp(20.0, 300.0);
        let Some(h) = &mut self.handle else { return Ok(()) };
        let mut dir = MusicDirector::new(self.sample_rate, self.music_bpm, 4);
        dir.intensity = self.music_intensity;
        for c in cues {
            dir.add_cue(c);
        }
        if let Some(c) = self.music_cue {
            dir.restore_state(
                Some(c),
                self.music_cursor_sample,
                self.music_clock_sample,
                self.music_intensity,
            );
        }
        h.send(Command::AttachMusic { bus: BUS_MUSIC, music: Box::new(dir) })
    }

    pub fn set_music_cue(&mut self, cue: usize, quantize: Quantize, fade_sec: f32) {
        self.music_cue = Some(cue);
        self.music_cursor_sample = 0;
        if let Some(h) = &mut self.handle {
            let _ = h.send(Command::MusicQueueCue { cue, quantize, fade_sec });
        }
    }

    /// Updates the interactive music parameter (`0.0..=1.0`), blending intensity layers live.
    pub fn set_music_param(&mut self, intensity: f32) {
        self.music_intensity = intensity.clamp(0.0, 1.0);
        if let Some(h) = &mut self.handle {
            let _ = h.send(Command::MusicIntensity(self.music_intensity));
        }
    }

    pub fn bus_meter(&self, bus: usize) -> (f32, f32) {
        self.handle.as_ref().map_or((0.0, 0.0), |h| h.bus_meter(bus))
    }

    /// Sounds audible to the player at the camera during the latest tick.
    pub fn heard_events(&self) -> &[HeardSound] {
        &self.heard
    }

    /// Formatted list (`"heard: footsteps behind"`) for agents.
    pub fn heard_labels(&self) -> Vec<String> {
        self.heard.iter().map(|h| format!("heard: {}", h.summary())).collect()
    }

    fn resolve_sound(&mut self, name: &str) -> Option<(SoundId, f32, f64)> {
        if let Some(entry) = self.cache.get(name) {
            return Some((entry.id, entry.sample_rate, entry.duration_sec));
        }
        let buf = self
            .sources
            .as_ref()
            .and_then(|s| s.load(name))
            .or_else(|| builtin_synth(name, self.sample_rate, self.seed.wrapping_add(name.len() as u64)))?;
        let sr = buf.sample_rate.max(1000.0);
        let dur = buf.frames() as f64 / sr as f64;
        if let Some(h) = &mut self.handle {
            let id = h.register_sound(buf).ok()?;
            self.cache.insert(name.to_string(), SoundEntry { id, sample_rate: sr, duration_sec: dur });
            Some((id, sr, dur))
        } else {
            // Headless mode still tracks cursor duration deterministically without registering PCM.
            let fake = SoundId(self.cache.len() as u32);
            self.cache.insert(name.to_string(), SoundEntry { id: fake, sample_rate: sr, duration_sec: dur });
            Some((fake, sr, dur))
        }
    }

}

impl System for SoundSystem {
    fn name(&self) -> &'static str {
        "sound"
    }

    fn step(&mut self, world: &mut World, _pool: &Pool, dt: f32) {
        self.stamp = self.stamp.wrapping_add(1).max(1);
        self.heard.clear();
        if let Some(h) = &mut self.handle {
            h.collect_garbage();
        }
        let step_dt = if dt.is_finite() && dt > 0.0 { dt as f64 } else { 0.0 };
        let (cam_pos, cam_rot) = pick_camera(world);
        self.cam_pos = cam_pos;
        self.cam_rot = cam_rot;
        if let Some(h) = &mut self.handle {
            let listener = Listener {
                transform: Affine { position: cam_pos, rotation: cam_rot, scale: Vec3::ONE },
                ..Listener::default()
            };
            let _ = h.send(Command::SetListener { listener });
        }
        if self.music_cue.is_some() {
            let ds = (step_dt * self.sample_rate as f64).round() as u64;
            self.music_cursor_sample = self.music_cursor_sample.wrapping_add(ds);
            self.music_clock_sample = self.music_clock_sample.wrapping_add(ds);
        }

        // Snapshot entities with `Sound` so we never borrow `world` mutably (zero writes!).
        let Ok(tbl) = world.table(Sound::NAME) else { return };
        let entities: Vec<Entity> = tbl.entities().iter().filter_map(|&id| world.entity(id)).collect();
        for e in entities {
            let source_name = match world.get(e, Sound::NAME, "source") {
                Ok(Value::Text(t)) => world.texts.get(t).to_string(),
                _ => String::new(),
            };
            if source_name.is_empty() { continue; }
            let volume = match world.get(e, Sound::NAME, "volume") {
                Ok(Value::F32(v)) => v.clamp(0.0, 4.0),
                _ => 1.0,
            };
            let pitch = match world.get(e, Sound::NAME, "pitch") {
                Ok(Value::F32(v)) => v.clamp(0.1, 8.0),
                _ => 1.0,
            };
            let looping = matches!(world.get(e, Sound::NAME, "looping"), Ok(Value::U32(1)));
            let reach = match world.get(e, Sound::NAME, "reach") {
                Ok(Value::F32(v)) => v.max(0.0),
                _ => 30.0,
            };
            let play = match world.get(e, Sound::NAME, "play") {
                Ok(Value::U32(v)) => v,
                _ => 0,
            };
            let (pos, rot) = read_place(world, e);
            let (meta_bus, hrtf, priority) = read_meta(world, e);
            let bus = infer_bus(&source_name, reach, meta_bus);

            let resolved = self.resolve_sound(&source_name);
            let Some((sound_id, buf_sr, dur_sec)) = resolved else { continue };

            // Determine occlusion via optional wall ray callback.
            let delta = pos - cam_pos;
            let dist = delta.length();
            let occluded = if reach > 0.0 && dist > 0.1 {
                self.wall_ray.as_ref().is_some_and(|ray| {
                    ray(cam_pos, delta / dist, dist).is_some_and(|hit| hit < dist - 0.05)
                })
            } else {
                false
            };
            let occ_val = if occluded { 0.85 } else { 0.0 };
            let spatial = if reach > 0.0 {
                Some(Voice3D {
                    position: pos,
                    rotation: rot,
                    curve: DistanceCurve::Linear { min_dist: 1.0, max_dist: reach },
                    cone: SoundCone::default(),
                    occlusion: occ_val,
                    ..Voice3D::default()
                })
            } else {
                None
            };

            let prev = self.voices.get(&e.index);
            let same_entity = prev.is_some_and(|p| p.entity == e);
            let rising = if same_entity {
                let p = prev.unwrap();
                play > p.last_play || source_name != p.source_name
            } else {
                play > 0
            };
            let resume_from_save = same_entity
                && prev.is_some_and(|p| p.active && p.voice_id.is_none() && p.cursor_sec > 0.0);

            let mut tv = if same_entity {
                self.voices.remove(&e.index).unwrap()
            } else {
                TrackedVoice {
                    entity: e, source_name: source_name.clone(), voice_id: None,
                    last_play: play, cursor_sec: 0.0, duration_sec: dur_sec.max(0.01),
                    sample_rate: buf_sr, looping, bus, gain: volume, pitch, reach,
                    active: false, seen_stamp: self.stamp,
                }
            };
            tv.source_name = source_name.clone();
            tv.last_play = play;
            tv.looping = looping;
            tv.bus = bus;
            tv.gain = volume;
            tv.pitch = pitch;
            tv.reach = reach;
            tv.duration_sec = dur_sec.max(0.01);
            tv.sample_rate = buf_sr;
            tv.seen_stamp = self.stamp;

            if rising || resume_from_save {
                let start_sec = if rising { 0.0 } else { tv.cursor_sec };
                let start_frame = (start_sec * buf_sr as f64).round() as usize;
                tv.cursor_sec = start_sec;
                tv.active = true;
                if let Some(h) = &mut self.handle {
                    if let Some(old) = tv.voice_id.take() {
                        let _ = h.send(Command::Stop { id: old });
                    }
                    let params = PlayParams {
                        bus, gain: volume, pitch, pan: 0.0, priority,
                        looping, start_frame, hrtf, spatial: spatial.clone(),
                    };
                    if let Ok(vid) = h.play(sound_id, params) {
                        tv.voice_id = Some(vid);
                    }
                }
            } else if tv.active {
                if let (Some(h), Some(vid)) = (&mut self.handle, tv.voice_id) {
                    let _ = h.send(Command::SetGain { id: vid, gain: volume });
                    let _ = h.send(Command::SetPitch { id: vid, pitch });
                    let _ = h.send(Command::SetHrtf { id: vid, hrtf });
                    if let Some(sp) = spatial {
                        let _ = h.send(Command::SetSpatial { id: vid, spatial: sp });
                    }
                }
            }

            if tv.active {
                let loudness = if reach <= 0.0 {
                    volume
                } else {
                    let atten = (1.0 - (dist / reach)).clamp(0.0, 1.0);
                    let muffle = if occluded { 0.35 } else { 1.0 };
                    volume * atten * muffle
                };
                if loudness > 0.02 {
                    let dir = if reach <= 0.0 {
                        "here"
                    } else {
                        classify_direction(cam_pos, cam_rot, pos)
                    };
                    self.heard.push(HeardSound {
                        entity: e,
                        name: source_name,
                        direction: dir,
                        loudness,
                        occluded,
                    });
                }
                tv.cursor_sec += step_dt * pitch as f64;
                if tv.looping {
                    tv.cursor_sec = tv.cursor_sec.rem_euclid(tv.duration_sec.max(0.01));
                } else if tv.cursor_sec >= tv.duration_sec {
                    tv.active = false;
                    tv.cursor_sec = tv.duration_sec;
                }
            }
            self.voices.insert(e.index, tv);
        }

        // Stop and drop voices whose entities disappeared or lost `Sound`.
        let stamp = self.stamp;
        let handle = &mut self.handle;
        self.voices.retain(|_, v| {
            if v.seen_stamp == stamp {
                true
            } else {
                if let (Some(h), Some(vid)) = (handle.as_mut(), v.voice_id.take()) {
                    let _ = h.send(Command::Stop { id: vid });
                }
                false
            }
        });
    }

    fn save(&self) -> Vec<u8> {
        let voices: Vec<SavedVoice> = self
            .voices
            .values()
            .map(|v| SavedVoice {
                entity: v.entity,
                source_name: v.source_name.clone(),
                last_play: v.last_play,
                cursor_sec: v.cursor_sec,
                duration_sec: v.duration_sec,
                looping: v.looping,
                bus: v.bus,
                gain: v.gain,
                pitch: v.pitch,
                reach: v.reach,
                active: v.active,
            })
            .collect();
        let music = SavedMusic {
            active_cue: self.music_cue,
            cursor_sample: self.music_cursor_sample,
            clock_sample: self.music_clock_sample,
            intensity: self.music_intensity,
        };
        encode_state(&voices, &music)
    }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        let (saved, music) = decode_state(bytes)?;
        if let Some(h) = &mut self.handle {
            for v in self.voices.values() {
                if let Some(vid) = v.voice_id {
                    let _ = h.send(Command::Stop { id: vid });
                }
            }
        }
        self.voices.clear();
        self.music_cue = music.active_cue;
        self.music_cursor_sample = music.cursor_sample;
        self.music_clock_sample = music.clock_sample;
        self.music_intensity = music.intensity;
        if let Some(h) = &mut self.handle {
            let _ = h.send(Command::MusicIntensity(self.music_intensity));
        }
        for s in saved {
            self.voices.insert(
                s.entity.index,
                TrackedVoice {
                    entity: s.entity,
                    source_name: s.source_name,
                    voice_id: None,
                    last_play: s.last_play,
                    cursor_sec: s.cursor_sec,
                    duration_sec: s.duration_sec,
                    sample_rate: self.sample_rate,
                    looping: s.looping,
                    bus: s.bus,
                    gain: s.gain,
                    pitch: s.pitch,
                    reach: s.reach,
                    active: s.active,
                    seen_stamp: 0,
                },
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
