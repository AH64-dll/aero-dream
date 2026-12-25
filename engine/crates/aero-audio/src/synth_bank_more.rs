//! Four procedural adaptive music pieces reacting to `intensity` (`0.0..=1.0`).
use crate::mixer_types::SoundBuffer;
use crate::music::{MusicCue, MusicLayer};
use crate::synth::{NoiseGen, NoiseKind, Oscillator, Svf, SvfMode, Waveform};
use aero_math::{cos, exp, sin, TAU};
use std::sync::Arc;

pub const MUSIC_NAMES: [&str; 4] = ["music_calm", "music_explore", "music_combat", "music_boss"];

fn render_stem_pad(sr: f32, dur: f32, notes: &[f32], wave: Waveform, cut: f32, gain: f32) -> Arc<SoundBuffer> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let mut oscs = vec![Oscillator::default(); notes.len()];
    let mut svf = Svf::default();
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let swell = 0.75 + 0.25 * sin(TAU * t);
        let mut s = 0.0f32;
        for (k, &f) in notes.iter().enumerate() {
            s += oscs[k].next(wave, f, sr) / notes.len() as f32;
        }
        *slot = svf.process(s, SvfMode::LowPass, cut, 0.9, sr) * swell * gain;
    }
    seamless_loop(&mut out);
    Arc::new(SoundBuffer::mono(out, sr).with_loop(0, n))
}

fn render_stem_arp(sr: f32, dur: f32, notes: &[f32], rate_hz: f32, wave: Waveform, gain: f32) -> Arc<SoundBuffer> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let mut osc = Oscillator::default();
    let step_len = (sr / rate_hz.max(0.5)) as usize;
    for (i, slot) in out.iter_mut().enumerate() {
        let step = (i / step_len.max(1)) % notes.len();
        let dt = (i % step_len.max(1)) as f32 / sr;
        let env = (1.0 - exp(-dt * 240.0)) * exp(-dt * 8.0);
        *slot = osc.next(wave, notes[step], sr) * env * gain;
    }
    seamless_loop(&mut out);
    Arc::new(SoundBuffer::mono(out, sr).with_loop(0, n))
}

fn render_stem_drums(sr: f32, dur: f32, bpm: f32, seed: u64, gain: f32) -> Arc<SoundBuffer> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut kick, mut noise, mut svf) = (Oscillator::default(), NoiseGen::new(seed), Svf::default());
    let beat = (sr * 60.0 / bpm.max(40.0)) as usize;
    for (i, slot) in out.iter_mut().enumerate() {
        let pos = i % beat.max(1);
        let dt = pos as f32 / sr;
        let is_kick = (i / beat.max(1)) % 2 == 0;
        let s = if is_kick {
            kick.next(Waveform::Sine, 50.0 + 90.0 * exp(-dt * 30.0), sr) * exp(-dt * 12.0)
        } else {
            svf.process(noise.next(NoiseKind::White), SvfMode::HighPass, 1400.0, 1.0, sr) * exp(-dt * 20.0) * 0.7
        };
        *slot = s * gain;
    }
    seamless_loop(&mut out);
    Arc::new(SoundBuffer::mono(out, sr).with_loop(0, n))
}

fn seamless_loop(buf: &mut [f32]) {
    let fade = (buf.len() / 24).clamp(16, 256);
    for i in 0..fade.min(buf.len()) {
        let w = 0.5 - 0.5 * cos(std::f32::consts::PI * i as f32 / fade as f32);
        buf[i] *= w;
        let j = buf.len() - 1 - i;
        buf[j] *= w;
    }
}

/// Builds a 3-layer intensity-adaptive `MusicCue` for one of the 4 named pieces.
pub fn build_music_piece(name: &str, sample_rate: f32) -> Option<(f32, MusicCue)> {
    let sr = sample_rate.clamp(8000.0, 192_000.0);
    let dur = 4.0f32; // 4-second looping bar block
    let (bpm, cue) = match name.trim().to_ascii_lowercase().as_str() {
        "music_calm" | "calm" => (72.0, MusicCue {
            layers: vec![
                MusicLayer::new(render_stem_pad(sr, dur, &[130.81, 196.0, 261.63], Waveform::Sine, 600.0, 0.25), 0.0, 1.0),
                MusicLayer::new(render_stem_arp(sr, dur, &[523.25, 659.25, 783.99, 659.25], 1.5, Waveform::Triangle, 0.16), 0.35, 1.0),
                MusicLayer::new(render_stem_pad(sr, dur, &[329.63, 392.0, 493.88], Waveform::Triangle, 1400.0, 0.20), 0.65, 1.0),
            ],
        }),
        "music_explore" | "explore" => (96.0, MusicCue {
            layers: vec![
                MusicLayer::new(render_stem_pad(sr, dur, &[110.0, 164.81, 220.0], Waveform::Triangle, 700.0, 0.26), 0.0, 1.0),
                MusicLayer::new(render_stem_arp(sr, dur, &[220.0, 261.63, 329.63, 392.0], 3.0, Waveform::Triangle, 0.20), 0.30, 1.0),
                MusicLayer::new(render_stem_drums(sr, dur, 96.0, 11, 0.24), 0.60, 1.0),
            ],
        }),
        "music_combat" | "combat" => (132.0, MusicCue {
            layers: vec![
                MusicLayer::new(render_stem_pad(sr, dur, &[98.0, 146.83, 196.0], Waveform::Saw, 800.0, 0.24), 0.0, 1.0),
                MusicLayer::new(render_stem_drums(sr, dur, 132.0, 23, 0.38), 0.25, 1.0),
                MusicLayer::new(render_stem_arp(sr, dur, &[196.0, 233.08, 293.66, 233.08], 6.0, Waveform::Saw, 0.22), 0.55, 1.0),
            ],
        }),
        "music_boss" | "boss" => (152.0, MusicCue {
            layers: vec![
                MusicLayer::new(render_stem_pad(sr, dur, &[82.41, 123.47, 164.81], Waveform::Saw, 950.0, 0.28), 0.0, 1.0),
                MusicLayer::new(render_stem_drums(sr, dur, 152.0, 37, 0.44), 0.20, 1.0),
                MusicLayer::new(render_stem_arp(sr, dur, &[164.81, 174.61, 246.94, 155.56], 8.0, Waveform::Square, 0.20), 0.50, 1.0),
            ],
        }),
        _ => return None,
    };
    Some((bpm, cue))
}
