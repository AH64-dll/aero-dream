//! Public components, routing defaults, and internal voice state for `aero-sound`.
use aero_audio::{AudioError, BusDesc, ChannelLayout, Mixer, SoundBuffer, SoundId, VoiceId};
use aero_math::Vec3;
use aero_script::component;
use aero_world::Entity;
use crate::SoundSystem;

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
        bus: u32 = 2, 0.0..=5.0;
        hrtf: u32 = 0, 0.0..=1.0;
        priority: u32 = 128, 0.0..=255.0;
    }

    /// Acoustic room box driving blended FDN reverb on `BUS_SFX` as the listener enters/exits.
    pub struct Room("room") {
        half: Vec3 = Vec3::splat(5.0), 0.2..=500.0;
        reverb_size: f32 = 1.0, 0.25..=4.0;
        wetness: f32 = 0.25, 0.0..=0.9;
        decay: f32 = 1.2, 0.1..=10.0;
    }
}

pub trait SoundSource: Send {
    fn load(&self, name: &str) -> Option<SoundBuffer>;
}

pub type WallRay = Box<dyn Fn(Vec3, Vec3, f32) -> Option<f32> + Send>;
pub type SurfaceMat = Box<dyn Fn(Vec3) -> &'static str + Send>;

pub(crate) struct SoundEntry {
    pub(crate) id: SoundId,
    pub(crate) sample_rate: f32,
    pub(crate) duration_sec: f64,
}

pub(crate) struct TrackedVoice {
    pub(crate) entity: Entity,
    pub(crate) source_name: String,
    pub(crate) voice_id: Option<VoiceId>,
    pub(crate) last_play: u32,
    pub(crate) cursor_sec: f64,
    pub(crate) duration_sec: f64,
    pub(crate) sample_rate: f32,
    pub(crate) looping: bool,
    pub(crate) bus: usize,
    pub(crate) gain: f32,
    pub(crate) pitch: f32,
    pub(crate) reach: f32,
    pub(crate) active: bool,
    pub(crate) mixer_confirmed: bool,
    pub(crate) prev_pos: Option<Vec3>,
    pub(crate) seen_stamp: u32,
}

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

pub fn audio_fill_callback(mut mixer: Mixer) -> Box<dyn FnMut(&mut [f32]) + Send> {
    Box::new(move |out: &mut [f32]| mixer.render(out))
}

pub fn create_audio_pair(
    sample_rate: f32,
) -> Result<(SoundSystem, Box<dyn FnMut(&mut [f32]) + Send>), AudioError> {
    let (mixer, handle) = Mixer::new(sample_rate, ChannelLayout::Stereo, 256, 256, &default_buses())?;
    let mut sys = SoundSystem::with_handle(handle, sample_rate);
    sys.install_speech_ducking()?;
    Ok((sys, audio_fill_callback(mixer)))
}
