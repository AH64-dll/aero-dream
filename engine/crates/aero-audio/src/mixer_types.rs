//! Public types, handles, sound buffers, and command messages for `aero-audio`.
use crate::bus_fx::{BusFxInstance, BusMeter, EffectDesc};
use crate::music::{MusicDirector, Quantize};
use crate::ring::{SpscConsumer, SpscProducer};
use crate::spatial::{DistanceCurve, Listener, SoundCone};
use aero_math::{Quat, Vec3};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

pub const MAX_VOICES: usize = 512;
pub const MAX_SOUNDS: usize = 1024;
pub const MAX_BUSES: usize = 16;
pub const MAX_SENDS: usize = 8;

/// Validation error returned when configuring buses, sounds, or mixer handles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioError {
    pub message: String,
}

impl AudioError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { message: msg.into() }
    }
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AudioError {}

/// Handle identifying an active or virtual voice with generation guard against stale ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceId {
    pub slot: u32,
    pub gen: u32,
}

/// Handle identifying a registered `SoundBuffer` slot inside the mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundId(pub u32);

/// Immutable PCM buffer (interleaved channels) shared safely with the audio thread.
#[derive(Clone, Debug)]
pub struct SoundBuffer {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub sample_rate: f32,
    pub loop_start: usize,
    pub loop_end: usize,
}

impl SoundBuffer {
    pub fn mono(samples: Vec<f32>, sample_rate: f32) -> Self {
        let len = samples.len();
        Self { samples, channels: 1, sample_rate: sample_rate.max(1000.0), loop_start: 0, loop_end: len }
    }

    pub fn with_loop(mut self, start: usize, end: usize) -> Self {
        let frames = self.frames();
        self.loop_start = start.min(frames);
        self.loop_end = end.clamp(self.loop_start, frames);
        self
    }

    pub fn frames(&self) -> usize {
        if self.channels == 0 { 0 } else { self.samples.len() / self.channels }
    }
}

/// Pull-callback stream evaluated on the audio thread with zero allocation.
pub trait AudioStream: Send {
    /// Writes up to `out.len()` mono samples into `out` and returns the number written. They are played at the mixer's
    /// own rate and pitch, from beginning to end: made for sounds that are worked out while they play, not for files.
    fn pull(&mut self, out: &mut [f32]) -> usize;
    fn sample_rate(&self) -> f32;
}

/// Spatial configuration attached to a 3D voice.
#[derive(Clone, Debug)]
pub struct Voice3D {
    pub position: Vec3,
    pub rotation: Quat,
    pub velocity: Vec3,
    pub curve: DistanceCurve,
    pub cone: SoundCone,
    pub spread: f32,
    pub occlusion: f32,
    pub obstruction: f32,
}

impl Default for Voice3D {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            velocity: Vec3::ZERO,
            curve: DistanceCurve::default(),
            cone: SoundCone::default(),
            spread: 0.0,
            occlusion: 0.0,
            obstruction: 0.0,
        }
    }
}

/// Parameters submitted when starting a voice.
#[derive(Clone, Debug)]
pub struct PlayParams {
    pub bus: usize,
    pub gain: f32,
    pub pitch: f32,
    pub pan: f32,
    pub priority: u8,
    pub looping: bool,
    pub start_frame: usize,
    pub hrtf: bool,
    pub spatial: Option<Voice3D>,
}

impl Default for PlayParams {
    fn default() -> Self {
        Self {
            bus: 0, gain: 1.0, pitch: 1.0, pan: 0.0, priority: 128,
            looping: false, start_frame: 0, hrtf: false, spatial: None,
        }
    }
}

/// Description of one bus in the mixer DAG (parent must precede child or be `usize::MAX` for master).
#[derive(Clone, Debug)]
pub struct BusDesc {
    pub name: String,
    pub parent: usize,
    pub gain: f32,
    pub sends: Vec<(usize, f32)>,
}

/// Commands transferred from the control thread to the audio thread over the SPSC ring.
pub enum Command {
    RegisterSound { slot: u32, buffer: Arc<SoundBuffer> },
    UnregisterSound { slot: u32 },
    Play { id: VoiceId, sound: SoundId, params: PlayParams },
    PlayStream { id: VoiceId, stream: Box<dyn AudioStream>, params: PlayParams },
    Stop { id: VoiceId },
    Seek { id: VoiceId, frame: usize },
    SetGain { id: VoiceId, gain: f32 },
    SetPitch { id: VoiceId, pitch: f32 },
    SetPan { id: VoiceId, pan: f32 },
    SetSpatial { id: VoiceId, spatial: Voice3D },
    SetHrtf { id: VoiceId, hrtf: bool },
    SetBusGain { bus: usize, gain: f32 },
    SetBusMute { bus: usize, muted: bool },
    /// Voices on these buses, one bit each, become silent and stay where they are until they are let go.
    HoldBuses { held: u32 },
    SetBusEffect { bus: usize, slot: usize, effect: Box<BusFxInstance> },
    ClearBusEffect { bus: usize, slot: usize },
    SetBusEffectBypass { bus: usize, slot: usize, bypassed: bool },
    AttachMusic { bus: usize, music: Box<MusicDirector> },
    MusicQueueCue { cue: usize, quantize: Quantize, fade_sec: f32 },
    MusicIntensity(f32),
    MusicQueueStinger { buffer: Arc<SoundBuffer>, quantize: Quantize, duck_gain: f32 },
    SetListener { listener: Listener },
}

/// Retired resources shipped back off the audio thread so `free()` never runs in `render()`.
pub enum Retired {
    Sound(Arc<SoundBuffer>),
    Stream(Box<dyn AudioStream>),
    Effect(Box<BusFxInstance>),
    Music(Box<MusicDirector>),
}

/// Control-thread endpoint owning the SPSC producer and garbage collector.
pub struct MixerHandle {
    /// What the audio thread last began in each place, and how loud it is there now.
    pub(crate) voice_begun: Arc<[AtomicU32]>,
    pub(crate) voice_loud: Arc<[AtomicU32]>,
    /// Priority and loudness that each voice was asked for with.
    pub(crate) asked: Vec<(u8, f32)>,
    pub(crate) listener: Listener,
    pub(crate) free_sounds: std::collections::VecDeque<u32>,
    pub(crate) stolen: u64,
    pub(crate) dropped: u64,
    pub(crate) tx: SpscProducer<Command>,
    pub(crate) retired_rx: SpscConsumer<Retired>,
    pub(crate) meters: Vec<BusMeter>,
    pub(crate) voice_cursors: Arc<[AtomicU64]>,
    pub(crate) voice_gens: Arc<[AtomicU32]>,
    pub(crate) block_size: usize,
    pub(crate) slot_gens: Vec<u32>,
    pub(crate) next_slot: usize,
    pub(crate) next_sound: usize,
    pub sample_rate: f32,
}

impl MixerHandle {
    /// Reads the live sample frame cursor reported by the audio thread for `id`, if still active.
    pub fn voice_cursor(&self, id: VoiceId) -> Option<u64> {
        let slot = id.slot as usize;
        let gen = self.voice_gens.get(slot)?.load(Ordering::Acquire);
        if gen == id.gen && gen != 0 {
            Some(self.voice_cursors[slot].load(Ordering::Relaxed))
        } else {
            None
        }
    }

    /// Reads latest lock-free `(peak, rms)` meter levels for `bus`.
    pub fn bus_meter(&self, bus: usize) -> (f32, f32) {
        self.meters.get(bus).map_or((0.0, 0.0), |m| m.read())
    }

    /// Builds and sends a bus effect slot without allocating on the audio thread.
    pub fn set_bus_effect(
        &mut self, bus: usize, slot: usize, desc: &EffectDesc,
    ) -> Result<(), AudioError> {
        let fx = BusFxInstance::build(desc, self.sample_rate, self.block_size)
            .ok_or_else(|| AudioError::new("invalid effect descriptor"))?;
        self.send(Command::SetBusEffect { bus, slot, effect: Box::new(fx) })
    }
    /// Frees retired sound buffers and streams off the audio thread.
    pub fn collect_garbage(&mut self) -> usize {
        let mut count = 0;
        while let Some(item) = self.retired_rx.pop() {
            drop(item);
            count += 1;
        }
        count
    }

    pub fn register_sound(&mut self, buffer: SoundBuffer) -> Result<SoundId, AudioError> {
        let slot = match self.free_sounds.front() {
            Some(&slot) => slot,
            None if self.next_sound < MAX_SOUNDS => self.next_sound as u32,
            None => return Err(AudioError::new("sound table full")),
        };
        self.replace_sound(SoundId(slot), buffer)?;
        if self.free_sounds.pop_front().is_none() {
            self.next_sound += 1;
        }
        Ok(SoundId(slot))
    }

    /// Other samples under the same id. What plays it goes on with them.
    pub fn replace_sound(&mut self, id: SoundId, buffer: SoundBuffer) -> Result<(), AudioError> {
        let cmd = Command::RegisterSound { slot: id.0, buffer: Arc::new(buffer) };
        self.tx.push(cmd).map_err(|_| AudioError::new("audio command ring full"))
    }

    /// Its id goes to another sound later. What still plays it ends.
    pub fn unregister_sound(&mut self, id: SoundId) -> Result<(), AudioError> {
        self.send(Command::UnregisterSound { slot: id.0 })?;
        self.free_sounds.push_back(id.0);
        Ok(())
    }

    /// Voices that had to end for others since the beginning, and sounds that found no place.
    pub fn stolen_and_dropped(&self) -> (u64, u64) {
        (self.stolen, self.dropped)
    }

    /// With no place left it takes that of the quietest among the least important, unless all are more important.
    pub fn play(&mut self, sound: SoundId, params: PlayParams) -> Result<VoiceId, AudioError> {
        self.play_if(sound, params, true)
    }

    /// For a sound that lost its place and wants to go on. Takes a place only from one that is clearly quieter, or two would
    /// push each other out again and again.
    pub fn play_again(&mut self, sound: SoundId, params: PlayParams) -> Result<VoiceId, AudioError> {
        self.play_if(sound, params, false)
    }

    fn play_if(&mut self, sound: SoundId, params: PlayParams, is_new: bool) -> Result<VoiceId, AudioError> {
        let id = self.alloc_voice_id(&params, is_new)?;
        self.tx.push(Command::Play { id, sound, params }).map_err(|_| AudioError::new("command ring full"))?;
        Ok(id)
    }

    pub fn play_stream(
        &mut self, stream: Box<dyn AudioStream>, params: PlayParams,
    ) -> Result<VoiceId, AudioError> {
        let id = self.alloc_voice_id(&params, true)?;
        self.tx.push(Command::PlayStream { id, stream, params })
            .map_err(|_| AudioError::new("command ring full"))?;
        Ok(id)
    }

    pub fn send(&mut self, cmd: Command) -> Result<(), AudioError> {
        if let Command::SetListener { listener } = &cmd {
            self.listener = listener.clone();
        }
        self.tx.push(cmd).map_err(|_| AudioError::new("command ring full"))
    }

    fn alloc_voice_id(&mut self, params: &PlayParams, is_new: bool) -> Result<VoiceId, AudioError> {
        let count = self.slot_gens.len();
        let loud = loudness(params, &self.listener);
        // The audio thread has seen the last voice of a free place, and it has ended.
        let is_free = |slot: usize| {
            self.voice_begun[slot].load(Ordering::Acquire) == self.slot_gens[slot] && self.voice_gens[slot].load(Ordering::Acquire) == 0
        };
        let slot = match (0..count).map(|i| (self.next_slot + i) % count).find(|&slot| is_free(slot)) {
            Some(slot) => slot,
            None => {
                let now = |slot: usize| {
                    let has_begun = self.voice_begun[slot].load(Ordering::Acquire) == self.slot_gens[slot];
                    let loud = f32::from_bits(self.voice_loud[slot].load(Ordering::Relaxed));
                    (self.asked[slot].0, if has_begun { loud } else { self.asked[slot].1 })
                };
                let least = (0..count).min_by(|&a, &b| { let (a, b) = (now(a), now(b)); a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)) }).unwrap_or(0);
                let (priority, quiet) = now(least);
                if priority > params.priority || !is_new && (priority == params.priority && loud <= quiet * 1.5) {
                    self.dropped += is_new as u64;
                    return Err(AudioError::new("all voices are taken"));
                }
                self.stolen += 1;
                least
            }
        };
        self.next_slot = (slot + 1) % count;
        self.slot_gens[slot] = self.slot_gens[slot].wrapping_add(1).max(1);
        self.asked[slot] = (params.priority, loud);
        Ok(VoiceId { slot: slot as u32, gen: self.slot_gens[slot] })
    }
}

/// How loud a voice will be, before the audio thread knows it.
fn loudness(params: &PlayParams, listener: &Listener) -> f32 {
    let near = params.spatial.as_ref().map_or(1.0, |s| {
        s.curve.gain((s.position - listener.transform.position).length()) * (1.0 - s.occlusion.clamp(0.0, 1.0) * 0.65)
    });
    params.gain.max(0.0) * near
}
