//! Built-in procedural sound resolver and `SoundSystem` helper routines.
use aero_audio::{SoundBuffer, SynthPreset};
use aero_math::{Quat, Vec3};
use aero_script::components::{Camera, Place};
use aero_script::Component;
use aero_world::{Entity, Value, World};
use crate::{SoundMeta, BUS_AMBIENCE, BUS_MUSIC, BUS_SFX, BUS_SPEECH, BUS_UI};

/// Resolves built-in procedural sound names through `aero_audio::SynthPreset`.
pub fn builtin_synth(name: &str, sample_rate: f32, seed: u64) -> Option<SoundBuffer> {
    let key = name.trim().to_ascii_lowercase();
    let preset = match key.as_str() {
        "step" | "footstep" | "footsteps" => SynthPreset::Footstep,
        "impact" | "hit" => SynthPreset::Impact,
        "whoosh" => SynthPreset::Whoosh,
        "wind" => SynthPreset::Wind,
        "rain" => SynthPreset::Rain,
        "fire" => SynthPreset::Fire,
        "engine" => SynthPreset::Engine,
        "magic" | "magic_cast" => SynthPreset::MagicCast,
        "magic_shimmer" | "shimmer" => SynthPreset::MagicShimmer,
        "ui_click" | "click" => SynthPreset::UiClick,
        "ui_confirm" | "confirm" => SynthPreset::UiConfirm,
        "ui_error" | "error" => SynthPreset::UiError,
        _ => return None,
    };
    let pcm = preset.patch(seed).render_mono(sample_rate);
    let len = pcm.len();
    Some(SoundBuffer::mono(pcm, sample_rate).with_loop(0, len))
}

pub(crate) fn infer_bus(name: &str, reach: f32, meta_bus: Option<usize>) -> usize {
    if let Some(b) = meta_bus {
        return b.min(BUS_UI);
    }
    let low = name.to_ascii_lowercase();
    if low.starts_with("speech:") || low.starts_with("voice:") || low == "speech" {
        BUS_SPEECH
    } else if low.starts_with("ui_") || low == "click" || low == "confirm" || low == "error" {
        BUS_UI
    } else if low.starts_with("music:") || (reach <= 0.0 && low.contains("music")) {
        BUS_MUSIC
    } else if matches!(low.as_str(), "wind" | "rain" | "fire") {
        BUS_AMBIENCE
    } else {
        BUS_SFX
    }
}

pub(crate) fn pick_camera(world: &World) -> (Vec3, Quat) {
    let Ok(cam_tbl) = world.table(Camera::NAME) else { return (Vec3::ZERO, Quat::IDENTITY) };
    let mut best: Option<(i32, Vec3, Quat)> = None;
    for &eid in cam_tbl.entities() {
        let Some(e) = world.entity(eid) else { continue };
        let rank = match world.get(e, Camera::NAME, "rank") {
            Ok(Value::I32(v)) => v,
            _ => 0,
        };
        let pos = match world.get(e, Place::NAME, "position") {
            Ok(Value::Vec3(v)) => v,
            _ => Vec3::ZERO,
        };
        let rot = match world.get(e, Place::NAME, "rotation") {
            Ok(Value::Quat(q)) => q,
            _ => Quat::IDENTITY,
        };
        if best.is_none_or(|b| rank > b.0) {
            best = Some((rank, pos, rot));
        }
    }
    best.map_or((Vec3::ZERO, Quat::IDENTITY), |b| (b.1, b.2))
}

pub(crate) fn read_place(world: &World, e: Entity) -> (Vec3, Quat) {
    let pos = match world.get(e, Place::NAME, "position") {
        Ok(Value::Vec3(v)) => v,
        _ => Vec3::ZERO,
    };
    let rot = match world.get(e, Place::NAME, "rotation") {
        Ok(Value::Quat(q)) => q,
        _ => Quat::IDENTITY,
    };
    (pos, rot)
}

pub(crate) fn read_meta(world: &World, e: Entity) -> (Option<usize>, bool, u8) {
    let bus = match world.get(e, SoundMeta::NAME, "bus") {
        Ok(Value::U32(v)) => Some(v as usize),
        _ => None,
    };
    let hrtf = matches!(world.get(e, SoundMeta::NAME, "hrtf"), Ok(Value::U32(1)));
    let prio = match world.get(e, SoundMeta::NAME, "priority") {
        Ok(Value::U32(v)) => v.min(255) as u8,
        _ => 128,
    };
    (bus, hrtf, prio)
}
