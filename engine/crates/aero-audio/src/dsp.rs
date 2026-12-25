//! Core DSP primitives: sanitization, dB helpers, Kaiser-windowed sinc table, biquads, radix-2 FFT.
use aero_math::{cos, ln, powf, sin, PI, TAU};

pub const SINC_TAPS: usize = 16;
pub const SINC_HALF: usize = 8;
pub const SINC_PHASES: usize = 256;
pub const SINC_BANDS: usize = 4;

/// Clamps non-finite, denormal, or out-of-range samples to `[-limit, limit]`.
#[inline(always)]
pub fn sanitize(x: f32, limit: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-24 {
        0.0
    } else {
        x.clamp(-limit, limit)
    }
}

#[inline(always)]
pub fn db_to_amp(db: f32) -> f32 {
    if !db.is_finite() { 0.0 } else { powf(10.0, db * 0.05) }
}

#[inline(always)]
pub fn amp_to_db(amp: f32) -> f32 {
    let a = if amp.is_finite() { amp.abs().max(1e-6) } else { 1e-6 };
    20.0 * ln(a) / ln(10.0)
}

/// Balanced tree-sum dot product over 16 taps to break serial dependency chains and auto-vectorize.
#[inline(always)]
pub fn dot16(src: &[f32], taps: &[f32; SINC_TAPS]) -> f32 {
    dot16_slice(src, taps)
}

/// Zero-copy balanced tree-sum dot product over two 16-element slices.
#[inline(always)]
pub fn dot16_slice(src: &[f32], taps: &[f32]) -> f32 {
    let s = &src[..SINC_TAPS];
    let t = &taps[..SINC_TAPS];
    let p0 = s[0] * t[0] + s[1] * t[1];
    let p1 = s[2] * t[2] + s[3] * t[3];
    let p2 = s[4] * t[4] + s[5] * t[5];
    let p3 = s[6] * t[6] + s[7] * t[7];
    let p4 = s[8] * t[8] + s[9] * t[9];
    let p5 = s[10] * t[10] + s[11] * t[11];
    let p6 = s[12] * t[12] + s[13] * t[13];
    let p7 = s[14] * t[14] + s[15] * t[15];
    ((p0 + p1) + (p2 + p3)) + ((p4 + p5) + (p6 + p7))
}

/// Modified Bessel function I0 used for Kaiser window design.
fn bessel_i0(x: f32) -> f32 {
    let mut sum = 1.0f32;
    let mut term = 1.0f32;
    let y = x * x * 0.25;
    for k in 1..20 {
        term *= y / (k * k) as f32;
        sum += term;
        if term < sum * 1e-7 {
            break;
        }
    }
    sum
}

/// Multi-band Kaiser-windowed sinc resampling table (anti-aliasing low-pass cutoffs per pitch band).
pub struct SincTable {
    table: Vec<f32>,
}

impl Default for SincTable {
    fn default() -> Self {
        Self::new(6.0)
    }
}

impl SincTable {
    /// Builds `SINC_BANDS` cutoff bands (`1.0`, `0.5`, `0.25`, `0.125`) with `SINC_PHASES` phases each.
    pub fn new(beta: f32) -> Self {
        let cutoffs = [0.95f32, 0.5f32, 0.25f32, 0.125f32];
        let denom = bessel_i0(beta).max(1e-6);
        let half_w = (SINC_TAPS as f32) * 0.5;
        let mut table = vec![0.0f32; SINC_BANDS * SINC_PHASES * SINC_TAPS];
        for (bi, &fc) in cutoffs.iter().enumerate() {
            for pi in 0..SINC_PHASES {
                let frac = pi as f32 / SINC_PHASES as f32;
                let base = (bi * SINC_PHASES + pi) * SINC_TAPS;
                let mut sum = 0.0f32;
                for t in 0..SINC_TAPS {
                    let x = (t as f32 - (SINC_HALF as f32 - 1.0)) - frac;
                    let arg = fc * x;
                    let sinc = if arg.abs() < 1e-6 { fc } else { sin(PI * arg) / (PI * x) };
                    let u = x / half_w;
                    let w = if u.abs() >= 1.0 {
                        0.0
                    } else {
                        bessel_i0(beta * (1.0 - u * u).max(0.0).sqrt()) / denom
                    };
                    let val = sinc * w;
                    table[base + t] = val;
                    sum += val;
                }
                if sum.abs() > 1e-6 {
                    let inv = 1.0 / sum;
                    for t in 0..SINC_TAPS {
                        table[base + t] *= inv;
                    }
                }
            }
        }
        Self { table }
    }

    #[inline(always)]
    pub fn band_for_step(&self, step: f32) -> usize {
        if step <= 1.05 { 0 } else if step <= 2.05 { 1 } else if step <= 4.05 { 2 } else { 3 }
    }

    #[inline(always)]
    pub fn band_slice(&self, band: usize) -> &[f32] {
        let b = band.min(SINC_BANDS - 1);
        let start = b * SINC_PHASES * SINC_TAPS;
        &self.table[start..start + SINC_PHASES * SINC_TAPS]
    }

    /// Evaluates a single mono sample at fractional frame `cursor` using band-limited sinc interpolation.
    pub fn sample_mono(
        &self,
        samples: &[f32],
        cursor: f64,
        band: usize,
        looping: bool,
        loop_start: usize,
        loop_end: usize,
    ) -> f32 {
        let len = samples.len();
        if len == 0 { return 0.0; }
        let idx = cursor.floor() as isize;
        let frac = (cursor - idx as f64).clamp(0.0, 0.999999) as f32;
        let phase = ((frac * SINC_PHASES as f32) as usize).min(SINC_PHASES - 1);
        let b_slice = self.band_slice(band);
        let taps = &b_slice[phase * SINC_TAPS..(phase + 1) * SINC_TAPS];
        let mut acc = 0.0f32;
        let span = loop_end.saturating_sub(loop_start) as isize;
        let mut buf = [0.0f32; SINC_TAPS];
        if idx >= (SINC_HALF as isize - 1) && idx + (SINC_HALF as isize) < len as isize && !looping {
            let start = (idx - (SINC_HALF as isize - 1)) as usize;
            buf.copy_from_slice(&samples[start..start + SINC_TAPS]);
            return sanitize(dot16(&buf, taps.try_into().unwrap()), 4.0);
        }
        for (t, slot) in buf.iter_mut().enumerate() {
            let mut p = idx - (SINC_HALF as isize - 1) + t as isize;
            if looping && span > 0 {
                let rel = (p - loop_start as isize).rem_euclid(span);
                p = loop_start as isize + rel;
            }
            if p >= 0 && (p as usize) < len {
                *slot = sanitize(samples[p as usize], 4.0);
            }
        }
        for t in 0..SINC_TAPS {
            acc += buf[t] * taps[t];
        }
        sanitize(acc, 4.0)
    }

    /// Evaluates one channel from an interleaved buffer using the same sinc phase kernel.
    pub fn sample_interleaved_ch(
        &self,
        samples: &[f32],
        channels: usize,
        ch: usize,
        cursor: f64,
        band: usize,
        looping: bool,
        loop_start: usize,
        loop_end: usize,
    ) -> f32 {
        let frames = if channels == 0 { 0 } else { samples.len() / channels };
        if frames == 0 || ch >= channels { return 0.0; }
        let idx = cursor.floor() as isize;
        let frac = (cursor - idx as f64).clamp(0.0, 0.999999) as f32;
        let phase = ((frac * SINC_PHASES as f32) as usize).min(SINC_PHASES - 1);
        let taps = &self.band_slice(band)[phase * SINC_TAPS..(phase + 1) * SINC_TAPS];
        let span = loop_end.saturating_sub(loop_start) as isize;
        let mut acc = 0.0f32;
        for (t, &w) in taps.iter().enumerate() {
            let mut p = idx - (SINC_HALF as isize - 1) + t as isize;
            if looping && span > 0 {
                p = loop_start as isize + (p - loop_start as isize).rem_euclid(span);
            }
            if p >= 0 && (p as usize) < frames {
                acc += sanitize(samples[(p as usize) * channels + ch], 4.0) * w;
            }
        }
        sanitize(acc, 4.0)
    }
}

/// Robert Bristow-Johnson cookbook biquad filter modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    LowShelf,
    HighShelf,
    Peaking,
    AllPass,
}

/// Direct Form II Transposed biquad filter with denormal scrubbing and analytic frequency response.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::bypass()
    }
}

impl Biquad {
    pub const fn bypass() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    pub fn scrub_state(&mut self) {
        if !self.z1.is_finite() || self.z1.abs() < 1e-24 { self.z1 = 0.0; }
        if !self.z2.is_finite() || self.z2.abs() < 1e-24 { self.z2 = 0.0; }
    }

    pub fn coeffs(&self) -> (f32, f32, f32, f32, f32, f32, f32) {
        (self.b0, self.b1, self.b2, self.a1, self.a2, self.z1, self.z2)
    }

    pub fn set_state(&mut self, z1: f32, z2: f32) {
        self.z1 = z1;
        self.z2 = z2;
    }

    pub fn configure(&mut self, kind: FilterKind, sample_rate: f32, freq_hz: f32, q: f32, gain_db: f32) {
        let sr = sample_rate.max(1000.0);
        let f = freq_hz.clamp(10.0, sr * 0.49);
        let qq = q.clamp(0.1, 30.0);
        let w0 = TAU * f / sr;
        let cw = cos(w0);
        let sw = sin(w0);
        let alpha = sw / (2.0 * qq);
        let a = powf(10.0, gain_db.clamp(-36.0, 36.0) / 40.0);
        let sqa = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::LowPass => (
                (1.0 - cw) * 0.5, 1.0 - cw, (1.0 - cw) * 0.5,
                1.0 + alpha, -2.0 * cw, 1.0 - alpha,
            ),
            FilterKind::HighPass => (
                (1.0 + cw) * 0.5, -(1.0 + cw), (1.0 + cw) * 0.5,
                1.0 + alpha, -2.0 * cw, 1.0 - alpha,
            ),
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            FilterKind::Notch => (1.0, -2.0 * cw, 1.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            FilterKind::Peaking => (
                1.0 + alpha * a, -2.0 * cw, 1.0 - alpha * a,
                1.0 + alpha / a, -2.0 * cw, 1.0 - alpha / a,
            ),
            FilterKind::AllPass => (1.0 - alpha, -2.0 * cw, 1.0 + alpha, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            FilterKind::LowShelf => (
                a * ((a + 1.0) - (a - 1.0) * cw + sqa),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                a * ((a + 1.0) - (a - 1.0) * cw - sqa),
                (a + 1.0) + (a - 1.0) * cw + sqa,
                -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                (a + 1.0) + (a - 1.0) * cw - sqa,
            ),
            FilterKind::HighShelf => (
                a * ((a + 1.0) + (a - 1.0) * cw + sqa),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                a * ((a + 1.0) + (a - 1.0) * cw - sqa),
                (a + 1.0) - (a - 1.0) * cw + sqa,
                2.0 * ((a - 1.0) - (a + 1.0) * cw),
                (a + 1.0) - (a - 1.0) * cw - sqa,
            ),
        };
        let inv = 1.0 / a0.max(1e-8);
        self.b0 = b0 * inv;
        self.b1 = b1 * inv;
        self.b2 = b2 * inv;
        self.a1 = a1 * inv;
        self.a2 = a2 * inv;
    }

    #[inline(always)]
    pub fn process(&mut self, x: f32) -> f32 {
        let inp = if x.is_finite() { x } else { 0.0 };
        let y = self.b0 * inp + self.z1;
        self.z1 = self.b1 * inp - self.a1 * y + self.z2;
        self.z2 = self.b2 * inp - self.a2 * y;
        y
    }

    /// Evaluates exact transfer function magnitude `|H(e^{jw})|` at `freq_hz`.
    pub fn magnitude(&self, sample_rate: f32, freq_hz: f32) -> f32 {
        let w = TAU * freq_hz.clamp(0.0, sample_rate * 0.5) / sample_rate.max(1.0);
        let c1 = cos(w);
        let s1 = -sin(w);
        let c2 = cos(2.0 * w);
        let s2 = -sin(2.0 * w);
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = self.b1 * s1 + self.b2 * s2;
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = self.a1 * s1 + self.a2 * s2;
        ((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-12)).sqrt()
    }
}

/// Precomputed iterative Cooley-Tukey radix-2 complex FFT plan (no allocations during transform).
#[derive(Clone, Debug)]
pub struct FftPlan {
    size: usize,
    bitrev: Vec<usize>,
    tw_cos: Vec<f32>,
    tw_sin: Vec<f32>,
}

impl FftPlan {
    pub fn new(size: usize) -> Option<Self> {
        if size < 2 || !size.is_power_of_two() {
            return None;
        }
        let bits = size.trailing_zeros();
        let mut bitrev = vec![0usize; size];
        for (i, slot) in bitrev.iter_mut().enumerate() {
            *slot = i.reverse_bits() >> (usize::BITS - bits);
        }
        let mut tw_cos = Vec::with_capacity(size);
        let mut tw_sin = Vec::with_capacity(size);
        let mut len = 2usize;
        while len <= size {
            let half = len / 2;
            let step = TAU / len as f32;
            for k in 0..half {
                let ang = step * k as f32;
                tw_cos.push(cos(ang));
                tw_sin.push(sin(ang));
            }
            len <<= 1;
        }
        Some(Self { size, bitrev, tw_cos, tw_sin })
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Computes in-place forward (`inverse = false`) or normalized inverse complex FFT.
    pub fn transform(&self, re: &mut [f32], im: &mut [f32], inverse: bool) {
        let n = self.size;
        if re.len() < n || im.len() < n {
            return;
        }
        for i in 0..n {
            let j = self.bitrev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { 1.0f32 } else { -1.0f32 };
        let mut tw_off = 0usize;
        let mut len = 2usize;
        while len <= n {
            let half = len / 2;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let wr = self.tw_cos[tw_off + k];
                    let wi = sign * self.tw_sin[tw_off + k];
                    let a = start + k;
                    let b = a + half;
                    let tr = wr * re[b] - wi * im[b];
                    let ti = wr * im[b] + wi * re[b];
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            tw_off += half;
            len <<= 1;
        }
        if inverse {
            let inv = 1.0 / n as f32;
            for i in 0..n {
                re[i] *= inv;
                im[i] *= inv;
            }
        }
    }
}
