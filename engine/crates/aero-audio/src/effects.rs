//! Bus audio effects: 5-band parametric EQ, compressor/ducker, lookahead limiter, delay, chorus, drive.
use crate::dsp::{amp_to_db, db_to_amp, sanitize, Biquad, FilterKind};
use aero_math::{exp, ln, sin, TAU};

/// 5-band parametric EQ: low shelf, three peaking mids, high shelf.
#[derive(Clone, Debug)]
pub struct ParametricEq {
    bands: [Biquad; 5],
}

impl ParametricEq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self { bands: [Biquad::bypass(); 5] };
        eq.set_low_shelf(sample_rate, 100.0, 0.707, 0.0);
        eq.set_mid(sample_rate, 0, 350.0, 1.0, 0.0);
        eq.set_mid(sample_rate, 1, 1000.0, 1.0, 0.0);
        eq.set_mid(sample_rate, 2, 3500.0, 1.0, 0.0);
        eq.set_high_shelf(sample_rate, 8000.0, 0.707, 0.0);
        eq
    }

    pub fn set_low_shelf(&mut self, sr: f32, freq_hz: f32, q: f32, gain_db: f32) {
        self.bands[0].configure(FilterKind::LowShelf, sr, freq_hz, q, gain_db);
    }

    pub fn set_mid(&mut self, sr: f32, idx: usize, freq_hz: f32, q: f32, gain_db: f32) {
        if idx < 3 {
            self.bands[1 + idx].configure(FilterKind::Peaking, sr, freq_hz, q, gain_db);
        }
    }

    pub fn set_high_shelf(&mut self, sr: f32, freq_hz: f32, q: f32, gain_db: f32) {
        self.bands[4].configure(FilterKind::HighShelf, sr, freq_hz, q, gain_db);
    }

    pub fn reset(&mut self) {
        for b in &mut self.bands {
            b.reset();
        }
    }

    #[inline(always)]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let mut s = sanitize(x, 8.0);
        for b in &mut self.bands {
            s = b.process(s);
        }
        sanitize(s, 8.0)
    }

    pub fn magnitude(&self, sr: f32, freq_hz: f32) -> f32 {
        let mut m = 1.0f32;
        for b in &self.bands {
            m *= b.magnitude(sr, freq_hz);
        }
        m
    }
}

/// Feed-forward RMS/peak compressor supporting external sidechain detection.
#[derive(Clone, Debug)]
pub struct Compressor {
    pub threshold_db: f32,
    pub ratio: f32,
    pub makeup_db: f32,
    pub knee_db: f32,
    att_coeff: f32,
    rel_coeff: f32,
    env_db: f32,
    gr_db: f32,
}

impl Compressor {
    pub fn new(sr: f32, threshold_db: f32, ratio: f32, attack_ms: f32, release_ms: f32) -> Self {
        let s = sr.max(1000.0);
        Self {
            threshold_db,
            ratio: ratio.max(1.0),
            makeup_db: 0.0,
            knee_db: 3.0,
            att_coeff: 1.0 - exp(-ln(9.0) / ((attack_ms.max(0.1) * 0.001) * s)),
            rel_coeff: 1.0 - exp(-ln(9.0) / ((release_ms.max(1.0) * 0.001) * s)),
            env_db: -120.0,
            gr_db: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.env_db = -120.0;
        self.gr_db = 0.0;
    }

    pub fn current_gain_reduction_db(&self) -> f32 {
        self.gr_db
    }

    fn gain_for_detector(&mut self, det_abs: f32) -> f32 {
        let det_db = amp_to_db(det_abs.max(1e-6));
        let coeff = if det_db > self.env_db { self.att_coeff } else { self.rel_coeff };
        self.env_db += (det_db - self.env_db) * coeff;
        let knee = self.knee_db.max(0.0);
        let over = self.env_db - self.threshold_db;
        let slope = 1.0 - 1.0 / self.ratio.max(1.0);
        let gr = if knee > 0.0 && over > -knee * 0.5 && over < knee * 0.5 {
            let x = over + knee * 0.5;
            -slope * (x * x) / (2.0 * knee)
        } else if over > 0.0 {
            -slope * over
        } else {
            0.0
        };
        self.gr_db = gr;
        db_to_amp(gr + self.makeup_db)
    }

    #[inline(always)]
    pub fn process_sample(&mut self, x: f32, sidechain: f32) -> f32 {
        let g = self.gain_for_detector(sanitize(sidechain, 16.0).abs());
        sanitize(sanitize(x, 16.0) * g, 16.0)
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32, sc_l: f32, sc_r: f32) -> (f32, f32) {
        let det = sanitize(sc_l, 16.0).abs().max(sanitize(sc_r, 16.0).abs());
        let g = self.gain_for_detector(det);
        (sanitize(sanitize(l, 16.0) * g, 16.0), sanitize(sanitize(r, 16.0) * g, 16.0))
    }
}

/// Convenience sidechain ducker (e.g. ducking music/SFX under speech).
#[derive(Clone, Debug)]
pub struct Ducker {
    comp: Compressor,
}

impl Ducker {
    pub fn new(sr: f32, threshold_db: f32, amount_db: f32, attack_ms: f32, release_ms: f32) -> Self {
        let ratio = (1.0 + amount_db.abs() / 3.0).clamp(2.0, 20.0);
        Self { comp: Compressor::new(sr, threshold_db, ratio, attack_ms, release_ms) }
    }

    pub fn process_stereo(&mut self, l: f32, r: f32, key_l: f32, key_r: f32) -> (f32, f32) {
        self.comp.process_stereo(l, r, key_l, key_r)
    }

    pub fn current_gain_reduction_db(&self) -> f32 {
        self.comp.current_gain_reduction_db()
    }
}

/// Lookahead brickwall limiter clamping peaks at or below `ceiling_db` without harsh jumps.
#[derive(Clone, Debug)]
pub struct Limiter {
    ceiling: f32,
    rel_coeff: f32,
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    pos: usize,
    gain: f32,
}

impl Limiter {
    pub fn new(sr: f32, ceiling_db: f32, lookahead_ms: f32, release_ms: f32) -> Self {
        let s = sr.max(1000.0);
        let la = ((lookahead_ms.clamp(0.0, 20.0) * 0.001) * s).round() as usize;
        let len = la.max(1);
        Self {
            ceiling: db_to_amp(ceiling_db).clamp(0.01, 4.0),
            rel_coeff: 1.0 - exp(-ln(10.0) / ((release_ms.max(1.0) * 0.001) * s)),
            delay_l: vec![0.0; len],
            delay_r: vec![0.0; len],
            pos: 0,
            gain: 1.0,
        }
    }

    pub fn lookahead_samples(&self) -> usize {
        self.delay_l.len()
    }

    pub fn reset(&mut self) {
        self.delay_l.fill(0.0);
        self.delay_r.fill(0.0);
        self.pos = 0;
        self.gain = 1.0;
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let in_l = sanitize(l, 16.0);
        let in_r = sanitize(r, 16.0);
        let dl = self.delay_l[self.pos];
        let dr = self.delay_r[self.pos];
        self.delay_l[self.pos] = in_l;
        self.delay_r[self.pos] = in_r;
        self.pos = (self.pos + 1) % self.delay_l.len();

        let peak = in_l.abs().max(in_r.abs());
        let needed = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
        if needed < self.gain {
            // Instant attack on lookahead sample keeps output strictly under ceiling.
            self.gain = needed;
        } else {
            self.gain += (needed - self.gain) * self.rel_coeff;
        }
        let out_l = (dl * self.gain).clamp(-self.ceiling, self.ceiling);
        let out_r = (dr * self.gain).clamp(-self.ceiling, self.ceiling);
        (out_l, out_r)
    }
}

/// Stereo / ping-pong delay line with damped feedback.
#[derive(Clone, Debug)]
pub struct StereoDelay {
    sr: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    pos: usize,
    tap_l: usize,
    tap_r: usize,
    feedback: f32,
    wet: f32,
    ping_pong: bool,
    lp_l: f32,
    lp_r: f32,
}

impl StereoDelay {
    pub fn new(sr: f32, max_delay_sec: f32) -> Self {
        let s = sr.max(1000.0);
        let len = ((max_delay_sec.clamp(0.05, 5.0) * s).ceil() as usize).max(16);
        Self {
            sr: s,
            buf_l: vec![0.0; len],
            buf_r: vec![0.0; len],
            pos: 0,
            tap_l: (len / 4).max(1),
            tap_r: (len / 4).max(1),
            feedback: 0.35,
            wet: 0.25,
            ping_pong: false,
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    pub fn set_params(
        &mut self, delay_l_sec: f32, delay_r_sec: f32, feedback: f32, wet: f32, ping_pong: bool,
    ) {
        let max = self.buf_l.len() - 1;
        self.tap_l = ((delay_l_sec.max(0.001) * self.sr).round() as usize).clamp(1, max);
        self.tap_r = ((delay_r_sec.max(0.001) * self.sr).round() as usize).clamp(1, max);
        self.feedback = feedback.clamp(0.0, 0.95);
        self.wet = wet.clamp(0.0, 1.0);
        self.ping_pong = ping_pong;
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.lp_l = 0.0;
        self.lp_r = 0.0;
        self.pos = 0;
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let len = self.buf_l.len();
        let rl = self.buf_l[(self.pos + len - self.tap_l) % len];
        let rr = self.buf_r[(self.pos + len - self.tap_r) % len];
        self.lp_l += (rl - self.lp_l) * 0.6;
        self.lp_r += (rr - self.lp_r) * 0.6;
        let in_l = sanitize(l, 8.0);
        let in_r = sanitize(r, 8.0);
        if self.ping_pong {
            self.buf_l[self.pos] = sanitize(in_l + self.lp_r * self.feedback, 8.0);
            self.buf_r[self.pos] = sanitize(in_r + self.lp_l * self.feedback, 8.0);
        } else {
            self.buf_l[self.pos] = sanitize(in_l + self.lp_l * self.feedback, 8.0);
            self.buf_r[self.pos] = sanitize(in_r + self.lp_r * self.feedback, 8.0);
        }
        self.pos = (self.pos + 1) % len;
        let dry = 1.0 - self.wet;
        (in_l * dry + rl * self.wet, in_r * dry + rr * self.wet)
    }
}

/// Quadrature-modulated stereo chorus.
#[derive(Clone, Debug)]
pub struct Chorus {
    sr: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    pos: usize,
    phase: f32,
    rate_hz: f32,
    depth_samp: f32,
    base_samp: f32,
    wet: f32,
}

impl Chorus {
    pub fn new(sr: f32, rate_hz: f32, depth_ms: f32, wet: f32) -> Self {
        let s = sr.max(1000.0);
        let max_samp = (0.06 * s).ceil() as usize;
        Self {
            sr: s,
            buf_l: vec![0.0; max_samp.max(64)],
            buf_r: vec![0.0; max_samp.max(64)],
            pos: 0,
            phase: 0.0,
            rate_hz: rate_hz.clamp(0.05, 10.0),
            depth_samp: (depth_ms.clamp(0.1, 12.0) * 0.001 * s),
            base_samp: 0.015 * s,
            wet: wet.clamp(0.0, 1.0),
        }
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.pos = 0;
        self.phase = 0.0;
    }

    fn read_frac(buf: &[f32], pos: usize, delay: f32) -> f32 {
        let len = buf.len();
        let d = delay.clamp(1.0, (len - 2) as f32);
        let di = d.floor() as usize;
        let f = d - di as f32;
        let i0 = (pos + len - di) % len;
        let i1 = (i0 + len - 1) % len;
        buf[i0] + (buf[i1] - buf[i0]) * f
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let in_l = sanitize(l, 8.0);
        let in_r = sanitize(r, 8.0);
        self.buf_l[self.pos] = in_l;
        self.buf_r[self.pos] = in_r;
        let mod_l = sin(TAU * self.phase);
        let mod_r = sin(TAU * (self.phase + 0.25));
        let wl = Self::read_frac(&self.buf_l, self.pos, self.base_samp + mod_l * self.depth_samp);
        let wr = Self::read_frac(&self.buf_r, self.pos, self.base_samp + mod_r * self.depth_samp);
        self.pos = (self.pos + 1) % self.buf_l.len();
        self.phase = (self.phase + self.rate_hz / self.sr) % 1.0;
        let dry = 1.0 - self.wet;
        (in_l * dry + wl * self.wet, in_r * dry + wr * self.wet)
    }
}

/// Waveshaping mode for `Distortion`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistortionMode {
    SoftClip,
    HardClip,
    Wavefold,
    BitCrush,
}

/// Saturation / waveshaping distortion effect.
#[derive(Clone, Copy, Debug)]
pub struct Distortion {
    pub mode: DistortionMode,
    pub drive: f32,
    pub mix: f32,
}

impl Distortion {
    pub fn new(mode: DistortionMode, drive: f32, mix: f32) -> Self {
        Self { mode, drive: drive.clamp(0.1, 40.0), mix: mix.clamp(0.0, 1.0) }
    }

    #[inline(always)]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let inp = sanitize(x, 8.0);
        let d = inp * self.drive;
        let wet = match self.mode {
            DistortionMode::SoftClip => {
                // Overflow-safe tanh using exp(-2|d|).
                let e = exp(-2.0 * d.abs());
                let t = (1.0 - e) / (1.0 + e);
                if d < 0.0 { -t } else { t }
            }
            DistortionMode::HardClip => d.clamp(-1.0, 1.0),
            DistortionMode::Wavefold => sin(d),
            DistortionMode::BitCrush => {
                let levels = (16.0 / self.drive.sqrt()).clamp(2.0, 64.0);
                (inp * levels).round() / levels
            }
        };
        inp + (wet - inp) * self.mix
    }
}
