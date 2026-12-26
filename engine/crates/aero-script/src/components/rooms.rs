//! How things sound.
use crate::component;
use aero_math::*;

component! {
    /// Optional per-entity routing metadata layered onto `aero_script::components::Sound`.
    pub struct SoundMeta("sound_meta") {
        bus: u32 = 2, 0.0..=5.0;
        hrtf: u32 = 0, 0.0..=1.0;
        priority: u32 = 128, 0.0..=255.0;
    }

    /// How loud each kind of sound is, such as for a settings menu: `slider bind=prefs.loudness.music min=0 max=1`.
    pub struct Loudness("loudness") {
        all: f32 = 1.0, 0.0..=2.0;
        music: f32 = 1.0, 0.0..=2.0;
        effects: f32 = 1.0, 0.0..=2.0;
        /// Wind, rain, birds, water and fire.
        nature: f32 = 1.0, 0.0..=2.0;
        voices: f32 = 1.0, 0.0..=2.0;
        /// Buttons.
        interface: f32 = 1.0, 0.0..=2.0;
    }

    /// Acoustic room box driving blended FDN reverb on `BUS_SFX` as the listener enters/exits.
    pub struct Room("room") {
        half: Vec3 = Vec3::splat(5.0), 0.2..=500.0;
        reverb_size: f32 = 1.0, 0.25..=4.0;
        wetness: f32 = 0.25, 0.0..=0.9;
        decay: f32 = 1.2, 0.1..=10.0;
    }
}
