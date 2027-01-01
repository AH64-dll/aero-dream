//! World audio system bridging `Sound`, `Place`, `Camera`, `Room`, `Body`, and `Walker` to `Mixer`.
//! Never mutates `World`: headless mode is silent and leaves world bytes bit-identical.
pub mod file_loader;
pub mod heard;
mod levels;
mod ops;
pub mod resolve;
pub mod save;
pub mod types;

use aero_audio::synth_bank::EFFECT_NAMES;
use aero_audio::{
    AudioError, Command, DistanceCurve, EffectDesc, Listener, MixerHandle, MusicCue,
    MusicDirector, PlayParams, Quantize, SoundBuffer, SoundCone, SoundId, Voice3D,
};
use aero_game::{Around, System};
use aero_math::{Affine, Quat, Vec3};
use aero_script::abi::RayAsk;
use aero_script::components::Sound;
use aero_script::Component;
use aero_world::{Entity, Value, World};
use file_loader::AsyncAudioLoader;
pub use heard::{classify_direction, filter_top_heard, HeardSound, MAX_HEARD};
pub use resolve::builtin_synth;
use resolve::{infer_bus, pick_camera, read_meta, read_place, read_velocity};
use save::{decode_state, encode_state, SavedMusic, SavedVoice};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
pub use types::*;

pub struct SoundSystem {
    handle: Option<MixerHandle>,
    sample_rate: f32,
    sources: Option<Box<dyn SoundSource>>,
    loader: Option<AsyncAudioLoader>,
    surface_mat: Option<SurfaceMat>,
    /// Built-in sounds that another thread has made, for their first use.
    made: Arc<Mutex<BTreeMap<String, SoundBuffer>>>,
    cache: BTreeMap<String, SoundEntry>,
    voices: BTreeMap<u32, TrackedVoice>,
    walk_dist: BTreeMap<u32, (Vec3, f32)>,
    heard: Vec<HeardSound>,
    last_room: (f32, f32, f32),
    last_event_tick: u64,
    music_intensity: f32,
    music_cue: Option<usize>,
    music_cursor_sample: u64,
    music_clock_sample: u64,
    music_bpm: f32,
    stamp: u32,
    cam_pos: Vec3,
    /// Whose ears these are.
    listener: Entity,
    cam_rot: Quat,
    seed: u64,
    auto_sounds: bool,
    levels: levels::Levels,
    /// What physics says was hit, instead of its bare events.
    hits: Option<aero_game::Hits>,
    /// Hits that were just heard: when, where and how loud.
    recent: Vec<(u64, Vec3, f32)>,
    pub log_lines: Vec<String>,
    /// Names that are neither files nor built in. Each is told once.
    unknown: std::collections::BTreeSet<String>,
    next: NextMixer,
}

/// A mixer that the sounds move to with the next tick, or `None` in it for silence. So a game can get a window and lose
/// it again while it runs, and what plays goes on from where it is.
pub type NextMixer = std::rc::Rc<std::cell::RefCell<Option<Option<MixerHandle>>>>;

impl SoundSystem {
    pub fn headless(sample_rate: f32) -> Self {
        Self {
            handle: None, sample_rate: sample_rate.max(8000.0), sources: None, loader: None,
            surface_mat: None, made: Arc::default(), cache: BTreeMap::new(), voices: BTreeMap::new(),
            walk_dist: BTreeMap::new(), heard: Vec::new(), last_room: (1.0, 1.2, 0.0),
            last_event_tick: u64::MAX, music_intensity: 0.5, music_cue: None,
            music_cursor_sample: 0, music_clock_sample: 0, music_bpm: 120.0, stamp: 0,
            cam_pos: Vec3::ZERO, listener: Entity::NONE, cam_rot: Quat::IDENTITY, seed: 1, auto_sounds: true, levels: Default::default(), hits: None, recent: Vec::new(),
            log_lines: Vec::new(),
            unknown: Default::default(),
            next: Default::default(),
        }
    }

    /// Where the program puts another mixer, from `create_mixer`.
    pub fn next_mixer(&self) -> NextMixer { self.next.clone() }

    fn move_to_next(&mut self) {
        let Some(handle) = self.next.borrow_mut().take() else { return };
        self.handle = handle;
        // The new one knows none of the sounds yet. Voices without an ID begin again at their place.
        self.cache.clear();
        for voice in self.voices.values_mut() {
            (voice.voice_id, voice.mixer_confirmed) = (None, false);
        }
        self.levels = Default::default();
        self.last_room = (1.0, 1.2, 0.0);
        let _ = self.install_speech_ducking();
    }

    pub fn with_handle(handle: MixerHandle, sample_rate: f32) -> Self {
        let mut s = Self::headless(sample_rate);
        s.handle = Some(handle);
        s
    }

    pub fn set_asset_folder(&mut self, dir: impl Into<PathBuf>) {
        self.loader = Some(AsyncAudioLoader::new(dir));
    }

    /// Making a sound takes some milliseconds, which a tick doesn't have. One that is needed before its turn is made
    /// at once, and is the same.
    pub fn make_builtins(&self) {
        let (made, rate, seed) = (self.made.clone(), self.sample_rate, self.seed);
        let work = move || {
            for name in EFFECT_NAMES {
                // The game has ended.
                if Arc::strong_count(&made) == 1 {
                    return;
                }
                if let Some(sound) = builtin_synth(name, rate, seed_of(seed, name)) {
                    made.lock().unwrap().insert(name.to_string(), sound);
                }
            }
        };
        // Without a thread they are made when they are needed.
        let _ = std::thread::Builder::new().name("sounds".into()).spawn(work);
    }

    pub fn set_source_loader(&mut self, loader: Box<dyn SoundSource>) { self.sources = Some(loader); }
    pub fn set_surface_material(&mut self, f: SurfaceMat) { self.surface_mat = Some(f); }
    pub fn set_hits(&mut self, hits: aero_game::Hits) { self.hits = Some(hits); }
    pub fn set_auto_sounds(&mut self, enabled: bool) { self.auto_sounds = enabled; }

    pub fn install_speech_ducking(&mut self) -> Result<(), AudioError> {
        let Some(h) = &mut self.handle else { return Ok(()) };
        let duck = EffectDesc::Compressor {
            threshold_db: -26.0, ratio: 8.0, attack_ms: 4.0,
            release_ms: 140.0, makeup_db: 0.0, sidechain_bus: Some(BUS_SPEECH),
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
        for c in cues { dir.add_cue(c); }
        if let Some(c) = self.music_cue {
            dir.restore_state(
                Some(c), self.music_cursor_sample, self.music_clock_sample, self.music_intensity,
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

    pub fn set_music_param(&mut self, intensity: f32) {
        self.music_intensity = intensity.clamp(0.0, 1.0);
        if let Some(h) = &mut self.handle {
            let _ = h.send(Command::MusicIntensity(self.music_intensity));
        }
    }

    pub fn bus_meter(&self, bus: usize) -> (f32, f32) {
        self.handle.as_ref().map_or((0.0, 0.0), |h| h.bus_meter(bus))
    }

    pub fn voice_cursor_sec(&self, entity: Entity) -> Option<f64> {
        let v = self.voices.get(&entity.index)?;
        if v.entity == entity { Some(v.cursor_sec) } else { None }
    }

    pub fn active_room_reverb(&self) -> (f32, f32, f32) { self.last_room }
    pub fn heard_events(&self) -> &[HeardSound] { &self.heard }
    pub fn heard_labels(&self) -> Vec<String> {
        self.heard.iter().map(|h| format!("heard: {}", h.summary())).collect()
    }

    fn resolve_sound(&mut self, name: &str) -> Option<(SoundId, f32, f64)> {
        if let Some(entry) = self.cache.get_mut(name) {
            entry.used = self.stamp;
            return Some((entry.id, entry.sample_rate, entry.duration_sec));
        }
        if let Some(buf) = self.sources.as_ref().and_then(|s| s.load(name)) {
            return self.register_cached(name, buf);
        }
        let made = self.made.lock().unwrap().remove(name);
        if let Some(buf) = made.or_else(|| builtin_synth(name, self.sample_rate, seed_of(self.seed, name))) {
            return self.register_cached(name, buf);
        }
        if AsyncAudioLoader::is_file_name(name) {
            if let Some(loader) = self.loader.as_mut() {
                loader.request(name);
            }
        } else if self.unknown.insert(name.to_string()) {
            let near = aero_world::closest(name, EFFECT_NAMES.iter().copied()).map(|n| format!(", did you mean '{n}'")).unwrap_or_default();
            self.log_lines.push(format!("no sound '{name}'{near}. It is a .wav or .ogg in the game's folder, or one of: {}", EFFECT_NAMES.join(" ")));
        }
        None
    }

    fn register_cached(&mut self, name: &str, buf: SoundBuffer) -> Option<(SoundId, f32, f64)> {
        let sr = buf.sample_rate.max(1000.0);
        let dur = buf.frames() as f64 / sr as f64;
        let id = if self.handle.is_some() {
            self.make_room();
            self.handle.as_mut()?.register_sound(buf).ok()?
        } else {
            SoundId(self.cache.len() as u32)
        };
        self.cache.insert(name.to_string(), SoundEntry { id, sample_rate: sr, duration_sec: dur, used: self.stamp });
        Some((id, sr, dur))
    }

    /// The mixer holds a thousand sounds. Before that, those go that nothing has asked for since they ended.
    pub(crate) fn make_room(&mut self) {
        const MOST: usize = aero_audio::MAX_SOUNDS - 64;
        if self.cache.len() < MOST {
            return;
        }
        let Some(h) = &mut self.handle else { return };
        let mut old: Vec<(u32, String)> = self.cache.iter().map(|(name, s)| (self.stamp.wrapping_sub(s.used), name, s))
            // Slowed down it takes longer, but not ten times.
            .filter(|(ago, _, s)| *ago as f64 > 120.0 + s.duration_sec * 600.0)
            .map(|(ago, name, _)| (ago, name.clone())).collect();
        old.sort_unstable_by(|a, b| b.cmp(a));
        for (_, name) in old.into_iter().take(MOST / 4) {
            if let Some(s) = self.cache.remove(&name) {
                let _ = h.unregister_sound(s.id);
            }
        }
    }

    fn reset_all(&mut self) {
        if let Some(h) = &mut self.handle {
            for v in self.voices.values() {
                if let Some(vid) = v.voice_id { let _ = h.send(Command::Stop { id: vid }); }
            }
            let _ = h.send(Command::ClearBusEffect { bus: BUS_SFX, slot: 1 });
            let _ = h.send(Command::MusicIntensity(0.5));
        }
        self.voices.clear();
        self.walk_dist.clear();
        self.recent.clear();
        self.heard.clear();
        self.log_lines.clear();
        self.last_room = (1.0, 1.2, 0.0);
        self.last_event_tick = u64::MAX;
        self.music_cue = None;
        self.music_cursor_sample = 0;
        self.music_clock_sample = 0;
        self.music_intensity = 0.5;
        if let Some(l) = &mut self.loader { l.clear_state(); }
    }
}

impl System for SoundSystem {
    fn name(&self) -> &'static str { "sound" }

    fn heard(&self, _: &World, out: &mut Vec<String>) {
        out.extend(self.heard.iter().map(HeardSound::summary));
    }

    fn troubles(&mut self, world: &World) -> Vec<String> {
        self.move_to_next();
        // Asks for new ones now, not when they are first heard.
        let mut names: Vec<&str> = aero_script::rows::<Sound>(world).1.iter().map(|s| world.texts.get(s.source)).collect();
        names.sort_unstable();
        names.dedup();
        for name in names.into_iter().filter(|n| !n.is_empty()) {
            self.resolve_sound(name);
        }
        self.drain_loader();
        std::mem::take(&mut self.log_lines)
    }

    fn counts(&self) -> String {
        match self.handle.as_ref().map(|h| h.stolen_and_dropped()) {
            Some((stolen, dropped)) if stolen + dropped > 0 => {
                format!("sound: too many at once, {stolen} ended early for others and {dropped} found no place")
            }
            _ => String::new(),
        }
    }

    fn waits(&mut self, world: &World) {
        self.move_to_next();
        self.hold(world);
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let dt = around.dt;
        self.move_to_next();
        self.go_on(world);
        self.stamp = self.stamp.wrapping_add(1).max(1);
        self.drain_loader();
        if let Some(h) = &mut self.handle { h.collect_garbage(); }
        let step_dt = if dt.is_finite() && dt > 0.0 { dt as f64 } else { 0.0 };
        let (cam_pos, cam_rot) = pick_camera(world);
        self.cam_pos = cam_pos;
        self.listener = player(world);
        self.cam_rot = cam_rot;
        if let Some(h) = &mut self.handle {
            let listener = Listener {
                transform: Affine { position: cam_pos, rotation: cam_rot, scale: Vec3::ONE },
                ..Listener::default()
            };
            let _ = h.send(Command::SetListener { listener });
        }
        self.update_rooms(world);
        if self.music_cue.is_some() {
            let ds = (step_dt * self.sample_rate as f64).round() as u64;
            self.music_cursor_sample = self.music_cursor_sample.wrapping_add(ds);
            self.music_clock_sample = self.music_clock_sample.wrapping_add(ds);
        }

        let mut heard_raw = Vec::new();
        self.step_auto_sounds(world, &mut heard_raw);
        // Their own steps tell a player nothing (never suppress `Entity::NONE` events or blasts).
        heard_raw.retain(|h: &HeardSound| {
            self.listener.is_none() || h.entity != self.listener || !h.name.starts_with("step_")
        });

        let Ok(tbl) = world.table(Sound::NAME) else {
            self.heard = filter_top_heard(heard_raw);
            return;
        };
        let entities: Vec<Entity> = tbl.entities().iter().filter_map(|&id| world.entity(id)).collect();
        for e in entities {
            let source_name = match world.get(e, Sound::NAME, "source") {
                Ok(Value::Text(t)) => world.texts.get(t).to_string(),
                _ => String::new(),
            };
            if source_name.is_empty() { continue; }
            let volume = match world.get(e, Sound::NAME, "volume") {
                Ok(Value::F32(v)) => v.clamp(0.0, 4.0), _ => 1.0,
            };
            let pitch = match world.get(e, Sound::NAME, "pitch") {
                Ok(Value::F32(v)) => v.clamp(0.1, 8.0), _ => 1.0,
            };
            let looping = matches!(world.get(e, Sound::NAME, "looping"), Ok(Value::U32(1)));
            let reach = match world.get(e, Sound::NAME, "reach") {
                Ok(Value::F32(v)) => v.max(0.0), _ => 30.0,
            };
            let play = match world.get(e, Sound::NAME, "play") { Ok(Value::U32(v)) => v, _ => 0 };
            let (pos, rot) = read_place(world, e);
            let (meta_bus, hrtf, priority) = read_meta(world, e);
            let bus = infer_bus(&source_name, reach, meta_bus);
            let Some((sound_id, buf_sr, dur_sec)) = self.resolve_sound(&source_name) else { continue };

            let prev = self.voices.get(&e.index);
            let same_entity = prev.is_some_and(|p| p.entity == e);
            let vel = read_velocity(world, e).unwrap_or_else(|| {
                let pos_ok = same_entity && step_dt > 1e-5;
                if let (true, Some(pp)) = (pos_ok, prev.and_then(|p| p.prev_pos)) {
                    (pos - pp) / (step_dt as f32)
                } else { Vec3::ZERO }
            });
            let delta = pos - cam_pos;
            let dist = delta.length();
            let occluded = reach > 0.0 && dist > 0.1 && {
                let ask = RayAsk { from: cam_pos, direction: delta / dist, reach: dist, ignore: self.listener };
                around.ray(&ask).is_some_and(|hit| hit.entity != e && hit.distance < dist - 0.05)
            };
            let spatial = (reach > 0.0).then(|| Voice3D {
                position: pos, rotation: rot, velocity: vel,
                curve: DistanceCurve::Linear { min_dist: 1.0, max_dist: reach },
                cone: SoundCone::default(), occlusion: if occluded { 0.85 } else { 0.0 },
                ..Voice3D::default()
            });

            let rising = if same_entity {
                let p = prev.unwrap();
                play > p.last_play || source_name != p.source_name
            } else { play > 0 };
            let resume = same_entity
                && prev.is_some_and(|p| p.active && p.voice_id.is_none() && p.cursor_sec > 0.0);

            let mut tv = if same_entity {
                self.voices.remove(&e.index).unwrap()
            } else {
                TrackedVoice {
                    entity: e, source_name: source_name.clone(), voice_id: None, last_play: play,
                    cursor_sec: 0.0, duration_sec: dur_sec.max(0.01), sample_rate: buf_sr,
                    looping, bus, gain: volume, pitch, reach, active: false, mixer_confirmed: false,
                    prev_pos: Some(pos), seen_stamp: self.stamp,
                }
            };
            tv.source_name = source_name.clone(); tv.last_play = play; tv.looping = looping;
            tv.bus = bus; tv.gain = volume; tv.pitch = pitch; tv.reach = reach;
            tv.duration_sec = dur_sec.max(0.01); tv.sample_rate = buf_sr;
            tv.prev_pos = Some(pos); tv.seen_stamp = self.stamp;

            if rising || resume {
                let start_sec = if rising { 0.0 } else { tv.cursor_sec };
                let start_frame = (start_sec * buf_sr as f64).round() as usize;
                tv.cursor_sec = start_sec; tv.active = true; tv.mixer_confirmed = false;
                if let Some(h) = &mut self.handle {
                    if let Some(old) = tv.voice_id.take() { let _ = h.send(Command::Stop { id: old }); }
                    let params = PlayParams {
                        bus, gain: volume, pitch: pitch * self.levels.slow_of(bus), pan: 0.0, priority,
                        looping, start_frame, hrtf, spatial: spatial.clone(),
                    };
                    // One that lost its place goes on where it is by now, when there is room for it.
                    tv.voice_id = if rising { h.play(sound_id, params) } else { h.play_again(sound_id, params) }.ok();
                }
            } else if tv.active {
                if let (Some(h), Some(vid)) = (&mut self.handle, tv.voice_id) {
                    if let Some(cur) = h.voice_cursor(vid) {
                        tv.mixer_confirmed = true;
                        tv.cursor_sec = cur as f64 / buf_sr as f64;
                    } else if tv.mixer_confirmed && tv.looping {
                        // Another took its place. It goes on unheard until there is one for it.
                        tv.voice_id = None;
                    } else if tv.mixer_confirmed {
                        tv.active = false;
                        tv.voice_id = None;
                        tv.cursor_sec = tv.duration_sec;
                    }
                    if tv.active {
                        let _ = h.send(Command::SetGain { id: vid, gain: volume });
                        let _ = h.send(Command::SetPitch { id: vid, pitch: pitch * self.levels.slow_of(bus) });
                        let _ = h.send(Command::SetHrtf { id: vid, hrtf });
                        if let Some(sp) = spatial {
                            let _ = h.send(Command::SetSpatial { id: vid, spatial: sp });
                        }
                    }
                }
            }

            if tv.active {
                let loud = if reach <= 0.0 { volume } else {
                    volume * (1.0 - dist / reach).clamp(0.0, 1.0) * if occluded { 0.35 } else { 1.0 }
                };
                let dir = if reach <= 0.0 {
                    "here"
                } else { classify_direction(cam_pos, cam_rot, pos) };
                if loud > 0.02 {
                    heard_raw.push(HeardSound {
                        entity: e, name: source_name, direction: dir, distance: dist,
                        loudness: loud, occluded,
                    });
                }
                if self.handle.is_none() || tv.voice_id.is_none() {
                    tv.cursor_sec += step_dt * pitch as f64;
                    if tv.looping {
                        tv.cursor_sec = tv.cursor_sec.rem_euclid(tv.duration_sec.max(0.01));
                    } else if tv.cursor_sec >= tv.duration_sec {
                        tv.active = false;
                        tv.cursor_sec = tv.duration_sec;
                    }
                }
            }
            self.voices.insert(e.index, tv);
        }

        let stamp = self.stamp;
        let handle = &mut self.handle;
        self.voices.retain(|_, v| {
            if v.seen_stamp == stamp { true } else {
                if let (Some(h), Some(vid)) = (handle.as_mut(), v.voice_id.take()) {
                    let _ = h.send(Command::Stop { id: vid });
                }
                false
            }
        });
        self.heard = filter_top_heard(heard_raw);
    }

    fn save(&self) -> Vec<u8> {
        let voices: Vec<SavedVoice> = self.voices.values().map(|v| {
            let live_sec = self.handle.as_ref()
                .and_then(|h| v.voice_id.and_then(|id| h.voice_cursor(id)))
                .map_or(v.cursor_sec, |f| f as f64 / v.sample_rate.max(1.0) as f64);
            SavedVoice {
                entity: v.entity, source_name: v.source_name.clone(), last_play: v.last_play,
                cursor_sec: live_sec, duration_sec: v.duration_sec, looping: v.looping,
                bus: v.bus, gain: v.gain, pitch: v.pitch, reach: v.reach, active: v.active,
            }
        }).collect();
        let music = SavedMusic {
            active_cue: self.music_cue, cursor_sample: self.music_cursor_sample,
            clock_sample: self.music_clock_sample, intensity: self.music_intensity,
        };
        encode_state(&voices, &music)
    }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        if bytes.is_empty() {
            self.reset_all();
            return Ok(());
        }
        let (saved, music) = decode_state(bytes)?;
        self.reset_all();
        self.music_cue = music.active_cue;
        self.music_cursor_sample = music.cursor_sample;
        self.music_clock_sample = music.clock_sample;
        self.music_intensity = music.intensity;
        if let Some(h) = &mut self.handle {
            let _ = h.send(Command::MusicIntensity(self.music_intensity));
        }
        for s in saved {
            self.voices.insert(s.entity.index, TrackedVoice {
                entity: s.entity, source_name: s.source_name, voice_id: None,
                last_play: s.last_play, cursor_sec: s.cursor_sec, duration_sec: s.duration_sec,
                sample_rate: self.sample_rate, looping: s.looping, bus: s.bus,
                gain: s.gain, pitch: s.pitch, reach: s.reach, active: s.active,
                mixer_confirmed: false, prev_pos: None, seen_stamp: 0,
            });
        }
        Ok(())
    }
}

fn seed_of(seed: u64, name: &str) -> u64 { seed.wrapping_add(name.len() as u64) }

fn player(world: &World) -> Entity {
    aero_script::figure_of(world, world.me).unwrap_or(Entity::NONE)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_extra;
