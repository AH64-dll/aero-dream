//! Anti-aliased synthesis: PolyBLEP oscillators, noise, ADSR, SVF, FM, patches, and presets.
use aero_math::{exp, ln, powf, sin, tan, Rng, PI, TAU};

/// Oscillator waveform generated with PolyBLEP anti-aliasing on discontinuities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    Sine,
    Saw,
    Square,
    Triangle,
    Pulse,
}

/// Noise source color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    White,
    Pink,
    Brown,
}

/// PolyBLEP residual suppressing aliasing near phase wraps (0 and `dt`).
#[inline]
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// Band-limited oscillator state.
#[derive(Clone, Copy, Debug)]
pub struct Oscillator {
    pub phase: f32,
    pub pulse_width: f32,
    tri_state: f32,
}

impl Default for Oscillator {
    fn default() -> Self {
        Self { phase: 0.0, pulse_width: 0.5, tri_state: 0.0 }
    }
}

impl Oscillator {
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.tri_state = 0.0;
    }

    pub fn next(&mut self, wave: Waveform, freq_hz: f32, sample_rate: f32) -> f32 {
        let dt = (freq_hz.abs() / sample_rate.max(1.0)).clamp(0.0, 0.49);
        let t = self.phase;
        let out = match wave {
            Waveform::Sine => sin(TAU * t),
            Waveform::Saw => 2.0 * t - 1.0 - poly_blep(t, dt),
            Waveform::Square => {
                let raw = if t < 0.5 { 1.0 } else { -1.0 };
                let t2 = if t + 0.5 >= 1.0 { t - 0.5 } else { t + 0.5 };
                raw + poly_blep(t, dt) - poly_blep(t2, dt)
            }
            Waveform::Pulse => {
                let pw = self.pulse_width.clamp(0.05, 0.95);
                let raw = if t < pw { 1.0 } else { -1.0 };
                let t2 = if t >= pw { t - pw } else { t + 1.0 - pw };
                raw + poly_blep(t, dt) - poly_blep(t2, dt)
            }
            Waveform::Triangle => {
                // Leaky integration of a PolyBLEP square wave yields a smooth band-limited triangle.
                let sq = if t < 0.5 { 1.0 } else { -1.0 };
                let t2 = if t + 0.5 >= 1.0 { t - 0.5 } else { t + 0.5 };
                let bl_sq = sq + poly_blep(t, dt) - poly_blep(t2, dt);
                self.tri_state = dt * 4.0 * bl_sq + (1.0 - dt * 0.01) * self.tri_state;
                self.tri_state.clamp(-1.5, 1.5)
            }
        };
        let next = self.phase + dt;
        self.phase = if next >= 1.0 { next - 1.0 } else { next };
        out
    }
}

/// Deterministic white/pink/brown noise generator.
#[derive(Clone, Copy, Debug)]
pub struct NoiseGen {
    rng: Rng,
    b0: f32,
    b1: f32,
    b2: f32,
    b3: f32,
    b4: f32,
    b5: f32,
    b6: f32,
    brown: f32,
}

impl NoiseGen {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed), b0: 0.0, b1: 0.0, b2: 0.0, b3: 0.0,
            b4: 0.0, b5: 0.0, b6: 0.0, brown: 0.0,
        }
    }

    pub fn next(&mut self, kind: NoiseKind) -> f32 {
        let white = self.rng.range(-1.0, 1.0);
        match kind {
            NoiseKind::White => white,
            NoiseKind::Pink => {
                // Paul Kellet's economy pink filter approximation (-3 dB/octave).
                self.b0 = 0.99886 * self.b0 + white * 0.0555179;
                self.b1 = 0.99332 * self.b1 + white * 0.0750759;
                self.b2 = 0.96900 * self.b2 + white * 0.1538520;
                self.b3 = 0.86650 * self.b3 + white * 0.3104856;
                self.b4 = 0.55000 * self.b4 + white * 0.5329522;
                self.b5 = -0.7616 * self.b5 - white * 0.0168980;
                let pink = self.b0 + self.b1 + self.b2 + self.b3
                    + self.b4 + self.b5 + self.b6 + white * 0.5362;
                self.b6 = white * 0.115926;
                (pink * 0.11).clamp(-1.0, 1.0)
            }
            NoiseKind::Brown => {
                self.brown = ((self.brown + white * 0.04) * 0.995).clamp(-1.0, 1.0);
                (self.brown * 2.5).clamp(-1.0, 1.0)
            }
        }
    }
}

/// Linear/exponential ADSR envelope with click-free retrigger from the current level.
#[derive(Clone, Copy, Debug)]
pub struct Adsr {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    level: f32,
    stage: u8, // 0 idle, 1 attack, 2 decay, 3 sustain, 4 release
}

impl Adsr {
    pub const fn new(attack: f32, decay: f32, sustain: f32, release: f32) -> Self {
        Self { attack, decay, sustain, release, level: 0.0, stage: 0 }
    }

    pub fn trigger(&mut self) {
        self.stage = 1;
    }

    pub fn release_gate(&mut self) {
        if self.stage != 0 {
            self.stage = 4;
        }
    }

    pub fn is_active(&self) -> bool {
        self.stage != 0
    }

    pub fn next(&mut self, sample_rate: f32) -> f32 {
        let sr = sample_rate.max(1.0);
        match self.stage {
            1 => {
                let step = 1.0 / (self.attack.max(0.0005) * sr);
                self.level += step;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = 2;
                }
            }
            2 => {
                let target = self.sustain.clamp(0.0, 1.0);
                let coeff = 1.0 - exp(-ln(1000.0) / (self.decay.max(0.0005) * sr));
                self.level += (target - self.level) * coeff;
                if (self.level - target).abs() < 1e-4 {
                    self.level = target;
                    self.stage = 3;
                }
            }
            3 => {
                self.level = self.sustain.clamp(0.0, 1.0);
            }
            4 => {
                let coeff = 1.0 - exp(-ln(1000.0) / (self.release.max(0.0005) * sr));
                self.level -= self.level * coeff;
                if self.level < 1e-4 {
                    self.level = 0.0;
                    self.stage = 0;
                }
            }
            _ => self.level = 0.0,
        }
        self.level
    }
}

/// Filter mode for Zavalishin trapezoidal state-variable filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvfMode {
    LowPass,
    BandPass,
    HighPass,
}

/// Unconditionally stable resonant SVF (Cytomic topology).
#[derive(Clone, Copy, Debug, Default)]
pub struct Svf {
    ic1eq: f32,
    ic2eq: f32,
}

impl Svf {
    pub fn reset(&mut self) {
        self.ic1eq = 0.0;
        self.ic2eq = 0.0;
    }

    #[inline(always)]
    pub fn process(&mut self, input: f32, mode: SvfMode, cutoff_hz: f32, q: f32, sr: f32) -> f32 {
        let f = cutoff_hz.clamp(20.0, sr * 0.45);
        let g = tan(PI * f / sr.max(1.0));
        let k = 1.0 / q.clamp(0.5, 25.0);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v0 = if input.is_finite() { input } else { 0.0 };
        let v3 = v0 - self.ic2eq;
        let v1 = a1 * self.ic1eq + a2 * v3;
        let v2 = self.ic2eq + a2 * self.ic1eq + a3 * v3;
        self.ic1eq = 2.0 * v1 - self.ic1eq;
        self.ic2eq = 2.0 * v2 - self.ic2eq;
        if self.ic1eq.abs() < 1e-24 || !self.ic1eq.is_finite() { self.ic1eq = 0.0; }
        if self.ic2eq.abs() < 1e-24 || !self.ic2eq.is_finite() { self.ic2eq = 0.0; }
        match mode {
            SvfMode::LowPass => v2,
            SvfMode::BandPass => v1,
            SvfMode::HighPass => v0 - k * v1 - v2,
        }
    }
}

/// Plain-data synthesis patch allowing games to create sounds with zero external audio files.
#[derive(Clone, Debug)]
pub struct SynthPatch {
    pub name: String,
    pub duration: f32,
    pub wave: Waveform,
    pub base_freq: f32,
    pub end_freq: f32,
    pub fm_ratio: f32,
    pub fm_index: f32,
    pub osc_mix: f32,
    pub noise: NoiseKind,
    pub noise_mix: f32,
    pub amp_env: Adsr,
    pub filter_mode: SvfMode,
    pub cutoff_start: f32,
    pub cutoff_end: f32,
    pub resonance: f32,
    pub gain: f32,
    pub seed: u64,
}

impl SynthPatch {
    /// Renders this patch deterministically to a mono `f32` PCM buffer.
    pub fn render_mono(&self, sample_rate: f32) -> Vec<f32> {
        let sr = sample_rate.max(8000.0);
        let frames = ((self.duration.max(0.01) * sr).ceil() as usize).min(sr as usize * 30);
        let mut out = vec![0.0f32; frames];
        let mut osc = Oscillator::default();
        let mut mod_osc = Oscillator::default();
        let mut noise = NoiseGen::new(self.seed);
        let mut env = self.amp_env;
        let mut svf = Svf::default();
        env.trigger();
        let gate_off = ((frames as f32) * 0.7).floor() as usize;
        for (i, sample) in out.iter_mut().enumerate() {
            if i == gate_off {
                env.release_gate();
            }
            let t = i as f32 / frames.max(1) as f32;
            let freq = self.base_freq * powf((self.end_freq.max(1.0) / self.base_freq.max(1.0)).max(1e-4), t);
            let m = if self.fm_index.abs() > 1e-4 {
                mod_osc.next(Waveform::Sine, freq * self.fm_ratio, sr) * self.fm_index * (1.0 - t * 0.5)
            } else {
                0.0
            };
            let o = if self.osc_mix > 0.0 {
                osc.next(self.wave, (freq + m * freq).max(1.0), sr) * self.osc_mix
            } else {
                0.0
            };
            let n = if self.noise_mix > 0.0 { noise.next(self.noise) * self.noise_mix } else { 0.0 };
            let cut = self.cutoff_start + (self.cutoff_end - self.cutoff_start) * t;
            let filt = svf.process(o + n, self.filter_mode, cut, self.resonance, sr);
            let a = env.next(sr);
            *sample = (filt * a * self.gain).clamp(-1.0, 1.0);
        }
        out
    }

    /// Creates a real-time pull stream rendering this patch directly inside `Mixer`.
    pub fn stream(&self, sample_rate: f32) -> SynthStream {
        let sr = sample_rate.max(8000.0);
        let total = ((self.duration.max(0.01) * sr).ceil() as usize).min(sr as usize * 30);
        let mut amp_env = self.amp_env;
        amp_env.trigger();
        SynthStream {
            patch: self.clone(), sr, total, frame: 0, gate_off: ((total as f32) * 0.7).floor() as usize,
            osc: Oscillator::default(), mod_osc: Oscillator::default(),
            noise: NoiseGen::new(self.seed), env: amp_env, svf: Svf::default(),
        }
    }
}

/// Live `AudioStream` adapter allowing `SynthPatch` to play directly through `Mixer`.
pub struct SynthStream {
    patch: SynthPatch,
    sr: f32,
    total: usize,
    frame: usize,
    gate_off: usize,
    osc: Oscillator,
    mod_osc: Oscillator,
    noise: NoiseGen,
    env: Adsr,
    svf: Svf,
}

impl crate::mixer_types::AudioStream for SynthStream {
    fn pull(&mut self, out: &mut [f32]) -> usize {
        let mut written = 0usize;
        for slot in out.iter_mut() {
            if self.frame >= self.total { break; }
            if self.frame == self.gate_off { self.env.release_gate(); }
            let t = self.frame as f32 / self.total.max(1) as f32;
            let p = &self.patch;
            let ratio = (p.end_freq.max(1.0) / p.base_freq.max(1.0)).max(1e-4);
            let freq = p.base_freq * powf(ratio, t);
            let m = if p.fm_index.abs() > 1e-4 {
                self.mod_osc.next(Waveform::Sine, freq * p.fm_ratio, self.sr)
                    * p.fm_index * (1.0 - t * 0.5)
            } else { 0.0 };
            let o = if p.osc_mix > 0.0 {
                self.osc.next(p.wave, (freq + m * freq).max(1.0), self.sr) * p.osc_mix
            } else { 0.0 };
            let n = if p.noise_mix > 0.0 { self.noise.next(p.noise) * p.noise_mix } else { 0.0 };
            let cut = p.cutoff_start + (p.cutoff_end - p.cutoff_start) * t;
            let filt = self.svf.process(o + n, p.filter_mode, cut, p.resonance, self.sr);
            *slot = (filt * self.env.next(self.sr) * p.gain).clamp(-1.0, 1.0);
            self.frame += 1;
            written += 1;
        }
        written
    }

    fn sample_rate(&self) -> f32 { self.sr }
}

/// Built-in procedural sound presets requiring no external asset files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SynthPreset {
    Footstep,
    Impact,
    Whoosh,
    Wind,
    Rain,
    Fire,
    Engine,
    UiClick,
    UiConfirm,
    UiError,
    MagicCast,
    MagicShimmer,
}

impl SynthPreset {
    pub fn patch(self, seed: u64) -> SynthPatch {
        match self {
            Self::Footstep => SynthPatch {
                name: "footstep".into(), duration: 0.14, wave: Waveform::Sine,
                base_freq: 140.0, end_freq: 45.0, fm_ratio: 1.0, fm_index: 0.0, osc_mix: 0.45,
                noise: NoiseKind::Brown, noise_mix: 0.85, amp_env: Adsr::new(0.002, 0.06, 0.0, 0.06),
                filter_mode: SvfMode::LowPass, cutoff_start: 1600.0, cutoff_end: 300.0,
                resonance: 1.2, gain: 0.8, seed,
            },
            Self::Impact => SynthPatch {
                name: "impact".into(), duration: 0.35, wave: Waveform::Triangle,
                base_freq: 180.0, end_freq: 36.0, fm_ratio: 2.3, fm_index: 1.8, osc_mix: 0.75,
                noise: NoiseKind::Pink, noise_mix: 0.65, amp_env: Adsr::new(0.001, 0.15, 0.0, 0.15),
                filter_mode: SvfMode::LowPass, cutoff_start: 4200.0, cutoff_end: 220.0,
                resonance: 1.5, gain: 0.9, seed,
            },
            Self::Whoosh => SynthPatch {
                name: "whoosh".into(), duration: 0.55, wave: Waveform::Sine,
                base_freq: 120.0, end_freq: 90.0, fm_ratio: 1.0, fm_index: 0.0, osc_mix: 0.0,
                noise: NoiseKind::Pink, noise_mix: 1.0, amp_env: Adsr::new(0.18, 0.15, 0.25, 0.2),
                filter_mode: SvfMode::BandPass, cutoff_start: 280.0, cutoff_end: 2600.0,
                resonance: 2.8, gain: 0.9, seed,
            },
            Self::Wind => SynthPatch {
                name: "wind".into(), duration: 2.0, wave: Waveform::Sine,
                base_freq: 60.0, end_freq: 60.0, fm_ratio: 1.0, fm_index: 0.0, osc_mix: 0.0,
                noise: NoiseKind::Pink, noise_mix: 1.0, amp_env: Adsr::new(0.3, 0.4, 0.8, 0.4),
                filter_mode: SvfMode::BandPass, cutoff_start: 350.0, cutoff_end: 700.0,
                resonance: 3.5, gain: 0.65, seed,
            },
            Self::Rain => SynthPatch {
                name: "rain".into(), duration: 2.0, wave: Waveform::Sine,
                base_freq: 60.0, end_freq: 60.0, fm_ratio: 1.0, fm_index: 0.0, osc_mix: 0.0,
                noise: NoiseKind::White, noise_mix: 1.0, amp_env: Adsr::new(0.2, 0.2, 0.85, 0.3),
                filter_mode: SvfMode::BandPass, cutoff_start: 3800.0, cutoff_end: 4200.0,
                resonance: 0.9, gain: 0.35, seed,
            },
            Self::Fire => SynthPatch {
                name: "fire".into(), duration: 2.0, wave: Waveform::Sine,
                base_freq: 55.0, end_freq: 50.0, fm_ratio: 1.0, fm_index: 0.0, osc_mix: 0.0,
                noise: NoiseKind::Brown, noise_mix: 1.0, amp_env: Adsr::new(0.15, 0.3, 0.75, 0.3),
                filter_mode: SvfMode::LowPass, cutoff_start: 900.0, cutoff_end: 650.0,
                resonance: 1.6, gain: 0.75, seed,
            },
            Self::Engine => SynthPatch {
                name: "engine".into(), duration: 1.5, wave: Waveform::Saw,
                base_freq: 62.0, end_freq: 85.0, fm_ratio: 0.5, fm_index: 0.6, osc_mix: 0.85,
                noise: NoiseKind::Brown, noise_mix: 0.25, amp_env: Adsr::new(0.08, 0.1, 0.9, 0.2),
                filter_mode: SvfMode::LowPass, cutoff_start: 420.0, cutoff_end: 780.0,
                resonance: 2.2, gain: 0.55, seed,
            },
            Self::UiClick => SynthPatch {
                name: "ui_click".into(), duration: 0.045, wave: Waveform::Square,
                base_freq: 1400.0, end_freq: 700.0, fm_ratio: 2.0, fm_index: 0.3, osc_mix: 0.8,
                noise: NoiseKind::White, noise_mix: 0.15, amp_env: Adsr::new(0.001, 0.02, 0.0, 0.02),
                filter_mode: SvfMode::HighPass, cutoff_start: 500.0, cutoff_end: 900.0,
                resonance: 0.8, gain: 0.45, seed,
            },
            Self::UiConfirm => SynthPatch {
                name: "ui_confirm".into(), duration: 0.22, wave: Waveform::Triangle,
                base_freq: 523.25, end_freq: 783.99, fm_ratio: 2.0, fm_index: 0.15, osc_mix: 1.0,
                noise: NoiseKind::White, noise_mix: 0.0, amp_env: Adsr::new(0.005, 0.1, 0.2, 0.1),
                filter_mode: SvfMode::LowPass, cutoff_start: 5000.0, cutoff_end: 3000.0,
                resonance: 0.7, gain: 0.5, seed,
            },
            Self::UiError => SynthPatch {
                name: "ui_error".into(), duration: 0.24, wave: Waveform::Saw,
                base_freq: 220.0, end_freq: 146.8, fm_ratio: 1.41, fm_index: 0.5, osc_mix: 1.0,
                noise: NoiseKind::White, noise_mix: 0.0, amp_env: Adsr::new(0.004, 0.12, 0.2, 0.1),
                filter_mode: SvfMode::LowPass, cutoff_start: 1800.0, cutoff_end: 800.0,
                resonance: 1.4, gain: 0.45, seed,
            },
            Self::MagicCast => SynthPatch {
                name: "magic_cast".into(), duration: 0.75, wave: Waveform::Sine,
                base_freq: 330.0, end_freq: 990.0, fm_ratio: 3.01, fm_index: 2.4, osc_mix: 0.85,
                noise: NoiseKind::Pink, noise_mix: 0.25, amp_env: Adsr::new(0.02, 0.25, 0.25, 0.35),
                filter_mode: SvfMode::BandPass, cutoff_start: 600.0, cutoff_end: 4500.0,
                resonance: 4.0, gain: 0.65, seed,
            },
            Self::MagicShimmer => SynthPatch {
                name: "magic_shimmer".into(), duration: 1.0, wave: Waveform::Triangle,
                base_freq: 880.0, end_freq: 1320.0, fm_ratio: 2.5, fm_index: 1.6, osc_mix: 0.9,
                noise: NoiseKind::White, noise_mix: 0.1, amp_env: Adsr::new(0.05, 0.3, 0.35, 0.45),
                filter_mode: SvfMode::HighPass, cutoff_start: 900.0, cutoff_end: 2500.0,
                resonance: 2.5, gain: 0.45, seed,
            },
        }
    }
}
