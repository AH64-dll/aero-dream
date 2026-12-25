//! Binary save/load serialization for `SoundSystem` active voices, cursors, and music timeline.
use aero_world::bytes::{put, put_text, Reader};
use aero_world::Entity;

const MAGIC: &[u8; 4] = b"ASND";
const VERSION: u32 = 1;

/// Persisted playback state for one entity's `Sound` component.
#[derive(Clone, Debug)]
pub struct SavedVoice {
    pub entity: Entity,
    pub source_name: String,
    pub last_play: u32,
    pub cursor_sec: f64,
    pub duration_sec: f64,
    pub looping: bool,
    pub bus: usize,
    pub gain: f32,
    pub pitch: f32,
    pub reach: f32,
    pub active: bool,
}

/// Persisted interactive music state.
#[derive(Clone, Debug)]
pub struct SavedMusic {
    pub active_cue: Option<usize>,
    pub cursor_sample: u64,
    pub clock_sample: u64,
    pub intensity: f32,
}

fn put_u64(out: &mut Vec<u8>, v: u64) {
    put(out, v as u32);
    put(out, (v >> 32) as u32);
}

fn put_f32(out: &mut Vec<u8>, v: f32) {
    put(out, v.to_bits());
}

fn read_f32(r: &mut Reader<'_>) -> Result<f32, String> {
    let v = f32::from_bits(r.u32()?);
    if v.is_finite() { Ok(v) } else { Ok(0.0) }
}

pub fn encode_state(voices: &[SavedVoice], music: &SavedMusic) -> Vec<u8> {
    let mut w = Vec::with_capacity(32 + voices.len() * 64);
    w.extend_from_slice(MAGIC);
    put(&mut w, VERSION);
    put(&mut w, match music.active_cue {
        Some(c) => c as u32 + 1,
        None => 0,
    });
    put_u64(&mut w, music.cursor_sample);
    put_u64(&mut w, music.clock_sample);
    put_f32(&mut w, music.intensity);
    put(&mut w, voices.len() as u32);
    for v in voices {
        put(&mut w, v.entity.index);
        put(&mut w, v.entity.generation);
        put_text(&mut w, &v.source_name);
        put(&mut w, v.last_play);
        put_f32(&mut w, v.cursor_sec as f32);
        put_f32(&mut w, v.duration_sec as f32);
        put(&mut w, u32::from(v.looping));
        put(&mut w, v.bus as u32);
        put_f32(&mut w, v.gain);
        put_f32(&mut w, v.pitch);
        put_f32(&mut w, v.reach);
        put(&mut w, u32::from(v.active));
    }
    w
}

pub fn decode_state(bytes: &[u8]) -> Result<(Vec<SavedVoice>, SavedMusic), String> {
    if bytes.is_empty() {
        return Ok((
            Vec::new(),
            SavedMusic { active_cue: None, cursor_sample: 0, clock_sample: 0, intensity: 0.5 },
        ));
    }
    let mut r = Reader::new(bytes);
    let magic = r.take(4)?;
    if magic != MAGIC {
        return Err("invalid aero-sound save magic".into());
    }
    let ver = r.u32()?;
    if ver != VERSION {
        return Err(format!("unsupported aero-sound save version {ver}"));
    }
    let cue_raw = r.u32()?;
    let music = SavedMusic {
        active_cue: if cue_raw == 0 { None } else { Some((cue_raw - 1) as usize) },
        cursor_sample: r.u64()?,
        clock_sample: r.u64()?,
        intensity: read_f32(&mut r)?.clamp(0.0, 1.0),
    };
    let count = r.count(44)?.min(4096);
    let mut voices = Vec::with_capacity(count);
    for _ in 0..count {
        let index = r.u32()?;
        let generation = r.u32()?;
        let source_name = r.text()?;
        let last_play = r.u32()?;
        let cursor_sec = read_f32(&mut r)?.max(0.0) as f64;
        let duration_sec = read_f32(&mut r)?.max(0.01) as f64;
        let looping = r.u32()? != 0;
        let bus = (r.u32()? as usize).min(5);
        let gain = read_f32(&mut r)?.max(0.0);
        let pitch = read_f32(&mut r)?.clamp(0.05, 8.0);
        let reach = read_f32(&mut r)?.max(0.0);
        let active = r.u32()? != 0;
        voices.push(SavedVoice {
            entity: Entity { index, generation },
            source_name,
            last_play,
            cursor_sec,
            duration_sec,
            looping,
            bus,
            gain,
            pitch,
            reach,
            active,
        });
    }
    Ok((voices, music))
}
