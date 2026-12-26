//! Built-in 34-effect synthesizer bank resolver, room blending, velocity and surface helpers.
use aero_audio::synth_bank::render_effect_by_name;
use aero_audio::SoundBuffer;
use aero_math::{Quat, Vec3};
use aero_script::components::{Body, Camera, Place, Walker};
use aero_script::{row_of, Component};
use aero_world::{Entity, Value, World};
use crate::{Room, SoundMeta, BUS_AMBIENCE, BUS_MUSIC, BUS_SFX, BUS_SPEECH, BUS_UI};

/// Resolves any of the 34 built-in procedural effects (plus aliases) via `aero_audio::synth_bank`.
pub fn builtin_synth(name: &str, sample_rate: f32, seed: u64) -> Option<SoundBuffer> {
    let pcm = render_effect_by_name(name, sample_rate, seed)?;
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
    } else if matches!(low.as_str(), "wind" | "rain" | "fire" | "water" | "birds") {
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
        let rank = match world.get(e, Camera::NAME, "rank") { Ok(Value::I32(v)) => v, _ => 0 };
        if best.is_none_or(|b| rank > b.0) {
            let (pos, rot) = read_place(world, e);
            best = Some((rank, pos, rot));
        }
    }
    best.map_or((Vec3::ZERO, Quat::IDENTITY), |b| (b.1, b.2))
}

/// Where it is in the world. What hangs on something else has its place in the space of that.
pub(crate) fn read_place(world: &World, e: Entity) -> (Vec3, Quat) {
    let part = |e: Entity| {
        let p = row_of::<Place>(world, e.index).filter(|_| world.is_alive(e))?;
        Some((p.position, p.rotation, p.scale, p.parent))
    };
    let Some((mut at, mut turn, _, mut parent)) = part(e) else { return (Vec3::ZERO, Quat::IDENTITY) };
    // Nobody nests deeper, but somebody may make a ring.
    for _ in 0..32 {
        let Some(up) = part(parent) else { break };
        at = up.0 + up.1 * (up.2 * at);
        turn = up.1 * turn;
        parent = up.3;
    }
    (at, turn)
}

/// Reads entity velocity from `Body`, then `Walker`, otherwise `None` (caller uses pos delta).
pub(crate) fn read_velocity(world: &World, e: Entity) -> Option<Vec3> {
    if let Ok(Value::Vec3(v)) = world.get(e, Body::NAME, "velocity") {
        return Some(v);
    }
    if let Ok(Value::Vec3(v)) = world.get(e, Walker::NAME, "velocity") {
        return Some(v);
    }
    None
}

pub(crate) fn read_meta(world: &World, e: Entity) -> (Option<usize>, bool, u8) {
    let bus = match world.get(e, SoundMeta::NAME, "bus") { Ok(Value::U32(v)) => Some(v as usize), _ => None };
    let hrtf = matches!(world.get(e, SoundMeta::NAME, "hrtf"), Ok(Value::U32(1)));
    let prio = match world.get(e, SoundMeta::NAME, "priority") {
        Ok(Value::U32(v)) => v.min(255) as u8,
        _ => 128,
    };
    (bus, hrtf, prio)
}

/// Computes blended `(size, rt60_sec, wet)` across all `Room` boxes relative to `cam_pos`.
pub(crate) fn blend_rooms(world: &World, cam_pos: Vec3) -> Option<(f32, f32, f32)> {
    let Ok(tbl) = world.table(Room::NAME) else { return None };
    let mut sum_w = 0.0f32;
    let mut size_acc = 0.0f32;
    let mut decay_acc = 0.0f32;
    let mut wet_acc = 0.0f32;
    for &eid in tbl.entities() {
        let Some(e) = world.entity(eid) else { continue };
        let (pos, _) = read_place(world, e);
        let half = match world.get(e, Room::NAME, "half") {
            Ok(Value::Vec3(v)) => Vec3::new(v.x.max(0.2), v.y.max(0.2), v.z.max(0.2)),
            _ => Vec3::splat(5.0),
        };
        let d = (cam_pos - pos).abs() - half;
        let outside = Vec3::new(d.x.max(0.0), d.y.max(0.0), d.z.max(0.0)).length();
        let fade = (1.0 - outside / 3.0).clamp(0.0, 1.0);
        if fade <= 1e-4 { continue; }
        let sz = match world.get(e, Room::NAME, "reverb_size") { Ok(Value::F32(v)) => v, _ => 1.0 };
        let wet = match world.get(e, Room::NAME, "wetness") { Ok(Value::F32(v)) => v, _ => 0.25 };
        let dec = match world.get(e, Room::NAME, "decay") { Ok(Value::F32(v)) => v, _ => 1.2 };
        sum_w += fade;
        size_acc += sz * fade;
        decay_acc += dec * fade;
        wet_acc += wet * fade;
    }
    if sum_w <= 1e-4 {
        return None;
    }
    let norm = sum_w.max(1.0);
    Some((
        (size_acc / sum_w).clamp(0.25, 4.0),
        (decay_acc / sum_w).clamp(0.1, 10.0),
        (wet_acc / norm).clamp(0.0, 0.9),
    ))
}
