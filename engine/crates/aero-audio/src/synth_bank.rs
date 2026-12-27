//! Procedural sound-effect bank (34 layered effects) plus signal measurement helpers.
use crate::dsp::{amp_to_db, FftPlan};
use crate::synth::{Adsr, NoiseGen, NoiseKind, Oscillator, Svf, SvfMode, Waveform};
use aero_math::{cos, exp, ln, powf, sin, Rng, TAU};

/// All 37 built-in synthesized effect names supported by `render_effect_by_name`.
pub const EFFECT_NAMES: [&str; 37] = [
    "step_grass", "step_stone", "step_wood", "step_dirt", "step_metal", "step_water",
    "impact_wood", "impact_stone", "impact_metal", "impact_glass", "impact_flesh", "impact_dirt",
    "door_open", "door_close", "coin", "jump", "land", "shot", "explosion", "blast", "laser",
    "engine", "water", "splash", "rush", "wind", "rain", "fire", "birds", "whoosh", "magic_cast",
    "magic_shimmer", "ui_click", "ui_hover", "ui_confirm", "ui_error", "ui_open",
];

fn normalize_peak(buf: &mut [f32], target_peak: f32) {
    let peak = buf.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    if peak > 1e-5 {
        let g = (target_peak / peak).min(4.0);
        for s in buf.iter_mut() {
            *s = (*s * g).clamp(-0.98, 0.98);
        }
    }
    // Short cosine fade-in/out (2 ms) guarantees zero start/end clicks.
    let fade = (buf.len() / 20).clamp(4, 96);
    for i in 0..fade.min(buf.len()) {
        let w = 0.5 - 0.5 * cos(std::f32::consts::PI * i as f32 / fade as f32);
        buf[i] *= w;
        let j = buf.len() - 1 - i;
        buf[j] *= w;
    }
}

/// Renders one of the 34 named sound effects deterministically at `sample_rate`.
pub fn render_effect_by_name(name: &str, sample_rate: f32, seed: u64) -> Option<Vec<f32>> {
    let sr = sample_rate.clamp(8000.0, 192_000.0);
    let key = name.trim().to_ascii_lowercase();
    let canonical = match key.as_str() {
        "step" | "footstep" | "footsteps" => "step_stone",
        "impact" | "hit" => "impact_stone",
        "magic" => "magic_cast",
        "click" => "ui_click",
        "confirm" => "ui_confirm",
        "error" => "ui_error",
        "door" => "door_open",
        other => other,
    };
    let mut pcm = match canonical {
        "step_grass" => noise_burst(sr, 0.14, NoiseKind::Pink, SvfMode::BandPass, 1400.0, 2600.0, 1.1, 0.006, 0.07, seed),
        "step_stone" => impact_body(sr, 0.11, 150.0, 52.0, 0.65, 2200.0, 420.0, 0.45, seed),
        "step_wood" => impact_body(sr, 0.13, 190.0, 88.0, 0.8, 1200.0, 320.0, 0.35, seed),
        "step_dirt" => noise_burst(sr, 0.14, NoiseKind::Brown, SvfMode::LowPass, 1100.0, 280.0, 1.3, 0.004, 0.08, seed),
        "step_metal" => metallic(sr, 0.18, 420.0, &[1.0, 2.76, 4.07], 0.25, seed),
        "step_water" => water_step(sr, 0.22, seed),
        "impact_wood" => impact_body(sr, 0.20, 240.0, 95.0, 0.85, 1600.0, 300.0, 0.4, seed),
        "impact_stone" => impact_body(sr, 0.24, 140.0, 40.0, 0.7, 2600.0, 250.0, 0.65, seed),
        "impact_metal" => metallic(sr, 0.45, 310.0, &[1.0, 2.02, 2.76, 4.07, 5.43], 0.3, seed),
        "impact_glass" => metallic(sr, 0.38, 1650.0, &[1.0, 1.63, 2.38, 3.19, 4.71], 0.55, seed),
        "impact_flesh" => impact_body(sr, 0.15, 125.0, 48.0, 0.9, 600.0, 160.0, 0.3, seed),
        "impact_dirt" => noise_burst(sr, 0.22, NoiseKind::Brown, SvfMode::LowPass, 900.0, 180.0, 1.0, 0.002, 0.14, seed),
        "door_open" => door_sound(sr, true, seed),
        "door_close" => door_sound(sr, false, seed),
        "coin" => chime_pair(sr, 0.35, 987.77, 1318.51, 0.07),
        "jump" => sweep_tone(sr, 0.18, Waveform::Triangle, 160.0, 440.0, 0.005, 0.08),
        "land" => impact_body(sr, 0.18, 120.0, 38.0, 0.8, 900.0, 180.0, 0.5, seed),
        "shot" => gunshot(sr, 0.32, seed),
        "explosion" => explosion(sr, 0.95, seed),
        "blast" => blast_sound(sr, 1.35, seed),
        "laser" => laser(sr, 0.28),
        "engine" => engine_loop(sr, 1.0, seed),
        "water" => water_amb(sr, 1.5, seed),
        "splash" => splash_sound(sr, 0.55, seed),
        "rush" => rush_sound(sr, 1.0, seed),
        "wind" => wind_amb(sr, 1.5, seed),
        "rain" => noise_burst(sr, 1.5, NoiseKind::White, SvfMode::BandPass, 3400.0, 3900.0, 0.8, 0.08, 1.3, seed),
        "fire" => fire_amb(sr, 1.5, seed),
        "birds" => birds(sr, 1.2, seed),
        "whoosh" => noise_burst(sr, 0.45, NoiseKind::Pink, SvfMode::BandPass, 260.0, 2400.0, 2.8, 0.14, 0.25, seed),
        "magic_cast" => magic(sr, 0.65, 330.0, 990.0, seed),
        "magic_shimmer" => magic(sr, 0.85, 880.0, 1320.0, seed ^ 55),
        "ui_click" => chime_pair(sr, 0.055, 1600.0, 900.0, 0.012),
        "ui_hover" => sweep_tone(sr, 0.045, Waveform::Sine, 700.0, 920.0, 0.004, 0.025),
        "ui_confirm" => chime_pair(sr, 0.24, 523.25, 783.99, 0.06),
        "ui_error" => chime_pair(sr, 0.26, 220.0, 164.81, 0.09),
        "ui_open" => chime_pair(sr, 0.20, 440.0, 659.25, 0.05),
        _ => return None,
    };
    normalize_peak(&mut pcm, 0.72);
    Some(pcm)
}

fn impact_body(
    sr: f32, dur: f32, f0: f32, f1: f32, tone_mix: f32, cut0: f32, cut1: f32, n_mix: f32, seed: u64,
) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut osc, mut noise, mut svf) = (Oscillator::default(), NoiseGen::new(seed), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let f = f0 * powf((f1 / f0).max(0.05), t);
        let env_t = exp(-t * 14.0);
        let env_n = exp(-t * 22.0);
        let tone = osc.next(Waveform::Sine, f, sr) * env_t * tone_mix;
        let ns = svf.process(noise.next(NoiseKind::Pink), SvfMode::LowPass, cut0 + (cut1 - cut0) * t, 1.4, sr)
            * env_n * n_mix;
        *slot = tone + ns;
    }
    out
}

fn noise_burst(
    sr: f32, dur: f32, kind: NoiseKind, mode: SvfMode, c0: f32, c1: f32, q: f32, att: f32, dec: f32, seed: u64,
) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut noise, mut svf) = (NoiseGen::new(seed), Svf::default());
    let mut env = Adsr::new(att, dec, 0.4, (dur * 0.2).max(0.01));
    env.trigger();
    let gate = (n as f32 * 0.78) as usize;
    for (i, slot) in out.iter_mut().enumerate() {
        if i == gate { env.release_gate(); }
        let t = i as f32 / n.max(1) as f32;
        let cut = c0 + (c1 - c0) * t;
        *slot = svf.process(noise.next(kind), mode, cut, q, sr) * env.next(sr);
    }
    out
}

fn metallic(sr: f32, dur: f32, base: f32, ratios: &[f32], noise_amt: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let mut oscs = vec![Oscillator::default(); ratios.len()];
    let (mut noise, mut svf) = (NoiseGen::new(seed), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let mut s = 0.0f32;
        for (k, &r) in ratios.iter().enumerate() {
            let decay = exp(-t * (5.0 + k as f32 * 2.5));
            s += oscs[k].next(Waveform::Sine, base * r, sr) * decay / ratios.len() as f32;
        }
        let clink = svf.process(noise.next(NoiseKind::White), SvfMode::HighPass, 2800.0, 1.5, sr)
            * exp(-t * 40.0) * noise_amt;
        *slot = s + clink;
    }
    out
}

fn water_step(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let mut out = impact_body(sr, dur, 180.0, 65.0, 0.35, 1800.0, 450.0, 0.55, seed);
    let mut rng = Rng::new(seed ^ 71);
    let mut svf = Svf::default();
    let mut noise = NoiseGen::new(seed ^ 19);
    let n_len = out.len().max(1) as f32;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n_len;
        let bub = sin(TAU * (480.0 + t * 520.0 + rng.range(-15.0, 15.0)) * (i as f32 / sr));
        let spray = svf.process(noise.next(NoiseKind::White), SvfMode::BandPass, 1600.0 + 1800.0 * t, 2.2, sr);
        *slot += (bub * 0.25 + spray * 0.55) * exp(-t * 9.0);
    }
    out
}

fn door_sound(sr: f32, open: bool, seed: u64) -> Vec<f32> {
    if !open {
        return impact_body(sr, 0.26, 135.0, 42.0, 0.85, 1100.0, 220.0, 0.55, seed);
    }
    let n = (0.48 * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut osc, mut svf) = (Oscillator::default(), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let creak_f = 190.0 + 90.0 * sin(TAU * 3.0 * t) + 120.0 * t;
        let mod_amp = (0.5 + 0.5 * sin(TAU * 28.0 * t)) * sin(std::f32::consts::PI * t);
        let s = svf.process(osc.next(Waveform::Saw, creak_f, sr), SvfMode::BandPass, 780.0, 3.2, sr);
        *slot = s * mod_amp;
    }
    out
}

fn chime_pair(sr: f32, dur: f32, f0: f32, f1: f32, split_sec: f32) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let split = (split_sec * sr) as usize;
    let mut out = vec![0.0f32; n];
    let mut osc = Oscillator::default();
    for (i, slot) in out.iter_mut().enumerate() {
        let f = if i < split { f0 } else { f1 };
        let dt = if i < split { i as f32 / sr } else { (i - split) as f32 / sr };
        let env = (1.0 - exp(-dt * 400.0)) * exp(-dt * 11.0);
        *slot = (osc.next(Waveform::Triangle, f, sr) * 0.7 + osc.next(Waveform::Sine, f * 2.0, sr) * 0.25) * env;
    }
    out
}

fn sweep_tone(sr: f32, dur: f32, wave: Waveform, f0: f32, f1: f32, att: f32, rel: f32) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let mut osc = Oscillator::default();
    let mut env = Adsr::new(att, rel, 0.2, rel);
    env.trigger();
    let gate = (n as f32 * 0.65) as usize;
    for (i, slot) in out.iter_mut().enumerate() {
        if i == gate { env.release_gate(); }
        let t = i as f32 / n.max(1) as f32;
        let f = f0 * powf((f1 / f0).max(0.05), t);
        *slot = osc.next(wave, f, sr) * env.next(sr);
    }
    out
}

fn gunshot(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut osc, mut noise, mut svf) = (Oscillator::default(), NoiseGen::new(seed), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let crack = svf.process(noise.next(NoiseKind::White), SvfMode::BandPass, 3200.0 - 2200.0 * t, 0.9, sr)
            * exp(-t * 18.0);
        let punch = osc.next(Waveform::Sine, 200.0 * powf(0.18, t), sr) * exp(-t * 28.0);
        *slot = crack * 0.9 + punch * 0.8;
    }
    out
}

fn explosion(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut osc, mut noise, mut svf) = (Oscillator::default(), NoiseGen::new(seed), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let sub = osc.next(Waveform::Sine, 95.0 * powf(0.25, t), sr) * exp(-t * 4.5);
        let roar = svf.process(noise.next(NoiseKind::Brown), SvfMode::LowPass, 2600.0 * exp(-t * 3.0) + 120.0, 1.2, sr)
            * exp(-t * 3.2);
        *slot = sub * 0.7 + roar * 1.1;
    }
    out
}

fn laser(sr: f32, dur: f32) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut osc, mut m_osc, mut svf) = (Oscillator::default(), Oscillator::default(), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let f = 2200.0 * powf(0.08, t);
        let fm = m_osc.next(Waveform::Sine, f * 1.5, sr) * f * 0.35;
        let raw = osc.next(Waveform::Saw, (f + fm).max(60.0), sr);
        *slot = svf.process(raw, SvfMode::BandPass, f.max(120.0), 3.0, sr) * exp(-t * 4.0);
    }
    out
}

fn engine_loop(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut osc, mut noise, mut svf) = (Oscillator::default(), NoiseGen::new(seed), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let f = 68.0 + 4.0 * sin(TAU * 2.0 * t);
        let s = osc.next(Waveform::Saw, f, sr) * 0.7 + noise.next(NoiseKind::Brown) * 0.3;
        *slot = svf.process(s, SvfMode::LowPass, 380.0 + 80.0 * sin(TAU * 8.0 * t), 2.0, sr);
    }
    out
}

fn water_amb(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut noise, mut svf) = (NoiseGen::new(seed), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let cut = 1000.0 + 600.0 * sin(TAU * 1.7 * t) + 250.0 * sin(TAU * 4.3 * t);
        *slot = svf.process(noise.next(NoiseKind::Pink), SvfMode::BandPass, cut, 1.8, sr);
    }
    out
}

fn wind_amb(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut noise, mut svf) = (NoiseGen::new(seed), Svf::default());
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / sr;
        let cut = 420.0 + 260.0 * sin(TAU * 0.65 * t);
        *slot = svf.process(noise.next(NoiseKind::Pink), SvfMode::BandPass, cut, 3.6, sr);
    }
    out
}

fn fire_amb(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut noise, mut svf) = (NoiseGen::new(seed), Svf::default());
    let mut rng = Rng::new(seed ^ 9);
    for slot in out.iter_mut() {
        let crackle = if rng.range(0.0, 1.0) > 0.996 { rng.range(0.4, 1.0) } else { 0.0 };
        let rumble = svf.process(noise.next(NoiseKind::Brown), SvfMode::LowPass, 650.0, 1.4, sr);
        *slot = rumble * 0.8 + crackle * 0.7;
    }
    out
}

fn birds(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let mut osc = Oscillator::default();
    let mut rng = Rng::new(seed);
    let chirps = [0.08f32, 0.24, 0.52, 0.72, 0.90];
    for &start_s in &chirps {
        let s0 = (start_s * sr) as usize;
        let len = (0.11 * sr) as usize;
        let f_base = rng.range(2400.0, 4200.0);
        for k in 0..len {
            let idx = s0 + k;
            if idx >= n { break; }
            let t = k as f32 / len as f32;
            let f = f_base + sin(TAU * 2.0 * t) * 700.0 + t * 500.0;
            let env = sin(std::f32::consts::PI * t);
            out[idx] += osc.next(Waveform::Sine, f, sr) * env * 0.65;
        }
    }
    out
}

/// A second of falling water that grows and fades, so that several in a row are one steady roar.
fn rush_sound(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let (mut ns, mut low, mut high) = (NoiseGen::new(seed), Svf::default(), Svf::default());
    let mut rng = Rng::new(seed ^ 0x8A11);
    let mut out: Vec<f32> = (0..n).map(|i| {
        let t = i as f32 / n.max(1) as f32;
        let noise = ns.next(NoiseKind::White);
        let body = low.process(noise, SvfMode::LowPass, 520.0, 0.7, sr);
        let hiss = high.process(noise, SvfMode::BandPass, 2600.0, 0.6, sr);
        let env = 0.5 - 0.5 * aero_math::cos(TAU * t);
        (body * 1.1 + hiss * 0.42) * env
    }).collect();
    // Drops that hit by themselves.
    for _ in 0..26 {
        let (start, len) = ((rng.range(0.1, 0.85) * n as f32) as usize, (0.012 * sr) as usize);
        let (f, loud) = (rng.range(500.0, 1900.0), rng.range(0.05, 0.16));
        for k in 0..len.min(n - start) {
            let t = k as f32 / len as f32;
            out[start + k] += sin(TAU * f * (1.0 + 0.5 * t) * k as f32 / sr) * (1.0 - t) * (1.0 - t) * loud;
        }
    }
    out
}

fn splash_sound(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut ns, mut svf, mut osc) = (NoiseGen::new(seed), Svf::default(), Oscillator::default());
    let mut rng = Rng::new(seed ^ 0x51A5);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let spray_env = (t / 0.04).min(1.0) * exp(-t * 5.2);
        let cut = 3400.0 * exp(-t * 2.2) + 450.0;
        let spray = svf.process(ns.next(NoiseKind::White), SvfMode::BandPass, cut, 1.3, sr) * spray_env;
        let plunge = osc.next(Waveform::Sine, 45.0 + 75.0 * exp(-t * 14.0), sr) * exp(-t * 12.0) * 0.45;
        *slot = spray * 0.9 + plunge;
    }
    for _ in 0..5 {
        let s0 = (rng.range(0.06, 0.36) * sr) as usize;
        let len = (0.045 * sr) as usize;
        let f0 = rng.range(280.0, 620.0);
        for k in 0..len {
            let idx = s0 + k;
            if idx >= n { break; }
            let u = k as f32 / len as f32;
            let env = sin(std::f32::consts::PI * u) * 0.25;
            out[idx] += osc.next(Waveform::Sine, f0 * (1.0 + u * 1.1), sr) * env;
        }
    }
    out
}

fn blast_sound(sr: f32, dur: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut ns1, mut ns2, mut lp, mut hp, mut osc) = (
        NoiseGen::new(seed), NoiseGen::new(seed ^ 0xB1A5), Svf::default(), Svf::default(), Oscillator::default(),
    );
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let f = 24.0 + 72.0 * exp(-t * 9.0);
        let sub = osc.next(Waveform::Sine, f, sr) * exp(-t * 3.8) * 1.15;
        let crack = hp.process(ns1.next(NoiseKind::Pink), SvfMode::BandPass, 650.0, 1.2, sr)
            * exp(-t * 24.0);
        let cut = 780.0 * exp(-t * 2.8) + 95.0;
        let roar = lp.process(ns2.next(NoiseKind::Brown), SvfMode::LowPass, cut, 1.1, sr) * exp(-t * 2.4);
        let raw = sub + crack * 0.45 + roar * 0.95;
        // Soft overflow-safe limiter curve preserving bass punch.
        let e = exp(-2.0 * raw.abs());
        *slot = raw.signum() * (1.0 - e) / (1.0 + e);
    }
    out
}

fn magic(sr: f32, dur: f32, f0: f32, f1: f32, seed: u64) -> Vec<f32> {
    let n = (dur * sr) as usize;
    let mut out = vec![0.0f32; n];
    let (mut o1, mut o2, mut ns, mut svf) = (
        Oscillator::default(), Oscillator::default(), NoiseGen::new(seed), Svf::default(),
    );
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / n.max(1) as f32;
        let f = f0 * powf((f1 / f0).max(0.1), t);
        let fm = o2.next(Waveform::Sine, f * 2.5, sr) * f * 0.9 * (1.0 - t * 0.4);
        let tone = o1.next(Waveform::Sine, (f + fm).max(50.0), sr);
        let airy = svf.process(ns.next(NoiseKind::Pink), SvfMode::BandPass, 800.0 + 3000.0 * t, 3.0, sr);
        let env = sin(std::f32::consts::PI * t);
        *slot = (tone * 0.65 + airy * 0.45) * env;
    }
    out
}

/// Simplified BS.1770 integrated loudness (LUFS) approximation on mono PCM.
pub fn measure_lufs_mono(pcm: &[f32], sample_rate: f32) -> f32 {
    if pcm.is_empty() { return -120.0; }
    let mut hp = crate::dsp::Biquad::bypass();
    hp.configure(crate::dsp::FilterKind::HighPass, sample_rate, 60.0, 0.707, 0.0);
    let mut hs = crate::dsp::Biquad::bypass();
    hs.configure(crate::dsp::FilterKind::HighShelf, sample_rate, 1600.0, 0.707, 4.0);
    let mut sum_sq = 0.0f64;
    for &s in pcm {
        let y = hs.process(hp.process(s)) as f64;
        sum_sq += y * y;
    }
    let mean_sq = (sum_sq / pcm.len() as f64).max(1e-12);
    -0.691 + 10.0 * (ln(mean_sq as f32) / ln(10.0))
}

pub fn measure_peak_db(pcm: &[f32]) -> f32 {
    amp_to_db(pcm.iter().fold(0.0f32, |m, &s| m.max(s.abs())))
}

pub fn max_sample_step(pcm: &[f32]) -> f32 {
    let mut best = 0.0f32;
    for w in pcm.windows(2) {
        best = best.max((w[1] - w[0]).abs());
    }
    best
}

/// Spectral energy centroid in Hz via radix-2 FFT.
pub fn measure_centroid_hz(pcm: &[f32], sample_rate: f32) -> f32 {
    let n = pcm.len().next_power_of_two().clamp(64, 4096);
    let Some(plan) = FftPlan::new(n) else { return 0.0 };
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for i in 0..n.min(pcm.len()) { re[i] = pcm[i]; }
    plan.transform(&mut re, &mut im, false);
    let mut num = 0.0f32;
    let mut den = 0.0f32;
    for k in 1..n / 2 {
        let mag = (re[k] * re[k] + im[k] * im[k]).sqrt();
        let hz = k as f32 * sample_rate / n as f32;
        num += mag * hz;
        den += mag;
    }
    if den > 1e-6 { num / den } else { 0.0 }
}
