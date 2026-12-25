//! Bus effects: parametric EQ, compressor, ducking, lookahead limiter, delay, chorus, distortion.
use crate::dsp::{amp_to_db, db_to_amp, sanitize, Biquad, FilterKind};
use aero_math::{exp, ln, sin, TAU};

/// Four-band parametric EQ (low shelf, two peaking mids, high shelf).
#[derive(Clone, Debug)]
pub struct ParametricEq {
    bands: [Biquad; 4],
}

impl ParametricEq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self { bands: [Biquad::bypass(); 4] };
        eq.set_low_shelf(sample_rate, 120.0, 0.7, 0.0);
        eq.set_mid(sample_rate, 1, 500.0, 1.0, 0.0);
        eq.set_mid(sample_rate, 2, 2500.0, 1.0, 0.0);
        eq.set_high_shelf(sample_rate, 8000.0, 0.7, 0.0);
        eq
    }

    pub fn set_low_shelf(&mut self, sr: f32, freq: f32, q: f32, gain_db: f32) {
        self.bands[0].configure(FilterKind::LowShelf, sr, freq, q, gain_db);
    }
    pub fn set_mid(&mut self, sr: f32, band: usize, freq: f32, q: f32, gain_db: f32) {
        if band == 1 || band == 2 {
            self.bands[band].configure(FilterKind::Peaking, sr, freq, q, gain_db);
        }
    }
    pub fn set_high_shelf(&mut self, sr: f32, freq: f32, q: f32, gain_db: f32) {
        self.bands[3].configure(FilterKind::HighShelf, sr, freq, q, gain_db);
    }

    pub fn process(&mut self, mut x: f32) -> f32 {
        for b in &mut self.bands { x = b.process(x); }
        x
    }

    pub fn magnitude(&self, sr: f32, freq: f32) -> f32 {
        let mut m = 1.0f32;
        for b in &self.bands { m *= b.magnitude(sr, freq); }
        m
    }
}

/// Dynamics compressor with soft knee and optional sidechain input for ducking.
#[derive(Clone, Debug)]
pub struct Compressor {
    pub threshold_db: f32,
    pub ratio: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
    attack_c: f32,
    release_c: f32,
    env_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: f32, threshold_db: f32, ratio: f32, attack_ms: f32, release_ms: f32) -> Self {
        let sr = sample_rate.max(1000.0);
        Self {
            threshold_db,
            ratio: ratio.max(1.0),
            knee_db: 4.0,
            makeup_db: 0.0,
            attack_c: exp(-ln(9.0) / (attack_ms.max(0.1) * 0.001 * sr)),
            release_c: exp(-ln(9.0) / (release_ms.max(1.0) * 0.001 * sr)),
            env_db: -120.0,
        }
    }

    pub fn process_sample(&mut self, input: f32, sidechain: f32) -> f32 {
        let det_db = amp_to_db(sidechain.abs());
        let coeff = if det_db > self.env_db { self.attack_c } else { self.release_c };
        self.env_db = coeff * self.env_db + (1.0 - coeff) * det_db;
        let gr_db = self.gain_reduction_db(self.env_db);
        sanitize(input * db_to_amp(gr_db + self.makeup_db), 4.0)
    }

    pub fn current_gain_reduction_db(&self) -> f32 {
        self.gain_reduction_db(self.env_db)
    }

    fn gain_reduction_db(&self, level_db: f32) -> f32 {
        let half_k = self.knee_db.max(0.0) * 0.5;
        let over = level_db - self.threshold_db;
        let slope = 1.0 - 1.0 / self.ratio.max(1.0);
        if over <= -half_k {
            0.0
        } else if over >= half_k || self.knee_db <= 1e-4 {
            -over * slope
        } else {
            let x = over + half_k;
            -slope * (x * x) / (2.0 * self.knee_db)
        }
    }
}

/// Convenience sidechain ducker reducing music/ambience gain whenever dialogue crosses threshold.
#[derive(Clone, Debug)]
pub struct Ducker {
    comp: Compressor,
}

impl Ducker {
    pub fn new(
        sample_rate: f32, threshold_db: f32, reduction_db: f32, attack_ms: f32, release_ms: f32,
    ) -> Self {
        let ratio = (1.0 + reduction_db.abs() * 0.5).clamp(2.0, 20.0);
        Self { comp: Compressor::new(sample_rate, threshold_db, ratio, attack_ms, release_ms) }
    }

    pub fn process_stereo(&mut self, target_l: &mut f32, target_r: &mut f32, key_mono: f32) {
        let g = self.comp.process_sample(1.0, key_mono);
        *target_l *= g;
        *target_r *= g;
    }
}

/// Lookahead peak limiter guaranteeing output stays at or below `ceiling_db`.
#[derive(Clone, Debug)]
pub struct Limiter {
    ceiling: f32,
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    pos: usize,
    gain: f32,
    release_c: f32,
}

impl Limiter {
    pub fn new(sample_rate: f32, ceiling_db: f32, lookahead_ms: f32, release_ms: f32) -> Self {
        let sr = sample_rate.max(1000.0);
        let len = ((lookahead_ms.clamp(0.5, 20.0) * 0.001 * sr).ceil() as usize).max(4);
        Self {
            ceiling: db_to_amp(ceiling_db.min(0.0)),
            delay_l: vec![0.0; len],
            delay_r: vec![0.0; len],
            pos: 0,
            gain: 1.0,
            release_c: exp(-ln(10.0) / (release_ms.max(5.0) * 0.001 * sr)),
        }
    }

    pub fn process_stereo(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let (l, r) = (sanitize(in_l, 8.0), sanitize(in_r, 8.0));
        let out_l = self.delay_l[self.pos];
        let out_r = self.delay_r[self.pos];
        self.delay_l[self.pos] = l;
        self.delay_r[self.pos] = r;
        self.pos = (self.pos + 1) % self.delay_l.len();

        let peak = l.abs().max(r.abs()).max(out_l.abs().max(out_r.abs()));
        let target = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
        if target < self.gain {
            self.gain = target;
        } else {
            self.gain = target + (self.gain - target) * self.release_c;
        }
        (
            (out_l * self.gain).clamp(-self.ceiling, self.ceiling),
            (out_r * self.gain).clamp(-self.ceiling, self.ceiling),
        )
    }
}

/// Stereo feedback delay with damped low-pass in the feedback path.
#[derive(Clone, Debug)]
pub struct StereoDelay {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    pub delay_samples: usize,
    pub feedback: f32,
    pub damping: f32,
    pub wet: f32,
    lp_l: f32,
    lp_r: f32,
}

impl StereoDelay {
    pub fn new(sample_rate: f32, max_delay_sec: f32) -> Self {
        let len = ((max_delay_sec.clamp(0.05, 4.0) * sample_rate.max(1000.0)).ceil() as usize).max(16);
        Self {
            buf_l: vec![0.0; len], buf_r: vec![0.0; len], write: 0,
            delay_samples: (len / 2).max(1), feedback: 0.4, damping: 0.3, wet: 0.3,
            lp_l: 0.0, lp_r: 0.0,
        }
    }

    pub fn process_stereo(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let len = self.buf_l.len();
        let d = self.delay_samples.clamp(1, len - 1);
        let read = (self.write + len - d) % len;
        let dl = self.buf_l[read];
        let dr = self.buf_r[read];
        self.lp_l += (dl - self.lp_l) * (1.0 - self.damping.clamp(0.0, 0.98));
        self.lp_r += (dr - self.lp_r) * (1.0 - self.damping.clamp(0.0, 0.98));
        let fb = self.feedback.clamp(0.0, 0.95);
        self.buf_l[self.write] = sanitize(in_l + self.lp_r * fb, 4.0);
        self.buf_r[self.write] = sanitize(in_r + self.lp_l * fb, 4.0);
        self.write = (self.write + 1) % len;
        let w = self.wet.clamp(0.0, 1.0);
        (in_l * (1.0 - w) + dl * w, in_r * (1.0 - w) + dr * w)
    }
}

/// Quadrature stereo chorus using LFO-modulated interpolated delay lines.
#[derive(Clone, Debug)]
pub struct Chorus {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    phase: f32,
    sample_rate: f32,
    pub rate_hz: f32,
    pub depth_ms: f32,
    pub wet: f32,
}

impl Chorus {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let cap = ((0.06 * sr).ceil() as usize).max(64);
        Self {
            buf_l: vec![0.0; cap], buf_r: vec![0.0; cap], write: 0, phase: 0.0,
            sample_rate: sr, rate_hz: 0.8, depth_ms: 4.0, wet: 0.35,
        }
    }

    pub fn process_stereo(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let cap = self.buf_l.len();
        self.buf_l[self.write] = sanitize(in_l, 4.0);
        self.buf_r[self.write] = sanitize(in_r, 4.0);
        let base = 0.015 * self.sample_rate;
        let depth = self.depth_ms.clamp(0.2, 20.0) * 0.001 * self.sample_rate;
        let dl = base + sin(TAU * self.phase) * depth;
        let dr = base + sin(TAU * (self.phase + 0.25)) * depth;
        let sl = read_frac(&self.buf_l, self.write, dl);
        let sr = read_frac(&self.buf_r, self.write, dr);
        self.write = (self.write + 1) % cap;
        self.phase = (self.phase + self.rate_hz.clamp(0.05, 10.0) / self.sample_rate) % 1.0;
        let w = self.wet.clamp(0.0, 1.0);
        (in_l * (1.0 - w) + sl * w, in_r * (1.0 - w) + sr * w)
    }
}

fn read_frac(buf: &[f32], write: usize, delay: f32) -> f32 {
    let len = buf.len();
    let d = delay.clamp(1.0, (len - 2) as f32);
    let di = d.floor() as usize;
    let frac = d - di as f32;
    let i0 = (write + len - di) % len;
    let i1 = (i0 + len - 1) % len;
    buf[i0] + (buf[i1] - buf[i0]) * frac
}

/// Waveshaping mode for `Distortion`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistortionMode {
    SoftClip,
    HardClip,
    Wavefold,
    BitCrush,
}

/// Distortion effect with drive, mode selection, post-tone filter, and wet mix.
#[derive(Clone, Debug)]
pub struct Distortion {
    pub mode: DistortionMode,
    pub drive: f32,
    pub wet: f32,
    tone: Biquad,
}

impl Distortion {
    pub fn new(mode: DistortionMode, drive: f32, sample_rate: f32, tone_hz: f32) -> Self {
        let mut tone = Biquad::bypass();
        tone.configure(FilterKind::LowPass, sample_rate, tone_hz, 0.707, 0.0);
        Self { mode, drive: drive.max(1.0), wet: 1.0, tone }
    }

    pub fn process(&mut self, input: f32) -> f32 {
        let dry = sanitize(input, 4.0);
        let x = dry * self.drive;
        let shaped = match self.mode {
            DistortionMode::SoftClip => {
                let e2 = exp((2.0 * x).clamp(-16.0, 16.0));
                (e2 - 1.0) / (e2 + 1.0)
            }
            DistortionMode::HardClip => x.clamp(-1.0, 1.0),
            DistortionMode::Wavefold => sin(x),
            DistortionMode::BitCrush => (x * 8.0).round() / 8.0,
        };
        let wet_s = self.tone.process(shaped);
        let w = self.wet.clamp(0.0, 1.0);
        dry * (1.0 - w) + wet_s * w
    }
}
