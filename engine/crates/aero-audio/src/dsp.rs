//! Core audio DSP: Kaiser windowed-sinc resampler, biquad filters, and radix-2 Cooley-Tukey FFT.
use aero_math::{cos, exp, powf, sin, sin_cos, F32x8, PI, TAU};

pub const SINC_TAPS: usize = 16;
pub const SINC_HALF: usize = SINC_TAPS / 2;
pub const SINC_PHASES: usize = 256;

/// Modified Bessel function I0(x) for Kaiser window construction.
fn bessel_i0(x: f32) -> f32 {
    let (mut sum, mut term) = (1.0f32, 1.0f32);
    let q = (x * 0.5) * (x * 0.5);
    for k in 1..20 {
        term *= q / ((k * k) as f32);
        sum += term;
        if term < 1e-8 * sum {
            break;
        }
    }
    sum
}

/// Precomputed 16-tap Kaiser-windowed sinc polyphase bank (two `F32x8` vectors per phase).
#[derive(Clone, Debug)]
pub struct SincTable {
    /// Four cutoff bands (1.0, 0.5, 0.25, 0.125) to suppress aliasing when pitching upward.
    bands: Vec<[f32; SINC_TAPS]>,
}

impl Default for SincTable {
    fn default() -> Self {
        Self::new(7.0)
    }
}

impl SincTable {
    pub fn new(beta: f32) -> Self {
        let mut bands = Vec::with_capacity(4 * SINC_PHASES);
        let denom = bessel_i0(beta);
        let cutoffs = [0.92f32, 0.50, 0.25, 0.125];
        for &cutoff in &cutoffs {
            for p in 0..SINC_PHASES {
                let frac = p as f32 / SINC_PHASES as f32;
                let mut row = [0.0f32; SINC_TAPS];
                let mut sum = 0.0f32;
                for t in 0..SINC_TAPS {
                    let offset = (t as f32 - (SINC_HALF - 1) as f32) - frac;
                    let w_pos = (offset / SINC_HALF as f32).clamp(-1.0, 1.0);
                    let win = bessel_i0(beta * (1.0 - w_pos * w_pos).max(0.0).sqrt()) / denom;
                    let sx = offset * cutoff;
                    let sinc = if sx.abs() < 1e-6 {
                        cutoff
                    } else {
                        cutoff * sin(PI * sx) / (PI * sx)
                    };
                    row[t] = sinc * win;
                    sum += row[t];
                }
                if sum.abs() > 1e-8 {
                    let inv = 1.0 / sum;
                    for v in &mut row {
                        *v *= inv;
                    }
                }
                bands.push(row);
            }
        }
        Self { bands }
    }

    /// Selects the anti-aliasing cutoff band for playback `step` (source samples per output sample).
    #[inline(always)]
    pub fn band_for_step(&self, step: f32) -> usize {
        if step <= 1.15 {
            0
        } else if step <= 2.2 {
            1
        } else if step <= 4.4 {
            2
        } else {
            3
        }
    }

    /// Evaluates one output sample at `cursor` from a mono slice using 2x `F32x8` dot products.
    #[inline(always)]
    pub fn sample_mono(
        &self, src: &[f32], cursor: f64, band: usize, looping: bool, start: usize, end: usize,
    ) -> f32 {
        let len = end.saturating_sub(start);
        if len == 0 || end > src.len() {
            return 0.0;
        }
        let base_f = cursor.floor();
        let frac = (cursor - base_f) as f32;
        let phase = ((frac * SINC_PHASES as f32) as usize).min(SINC_PHASES - 1);
        let coeffs = &self.bands[band * SINC_PHASES + phase];
        let base = base_f as isize;
        let first = base - (SINC_HALF as isize - 1);
        if first >= start as isize && first + SINC_TAPS as isize <= end as isize {
            return dot16(&src[first as usize..first as usize + SINC_TAPS], coeffs);
        }
        let mut tmp = [0.0f32; SINC_TAPS];
        let len_i = len as isize;
        let start_i = start as isize;
        for t in 0..SINC_TAPS {
            let idx = first + t as isize;
            if looping {
                let rel = (idx - start_i).rem_euclid(len_i);
                tmp[t] = src[(start_i + rel) as usize];
            } else if idx >= start_i && idx < end as isize {
                tmp[t] = src[idx as usize];
            }
        }
        dot16(&tmp, coeffs)
    }

    /// Returns the precomputed table slice for one anti-aliasing band (256 x 16 floats).
    #[inline(always)]
    pub fn band_slice(&self, band: usize) -> &[[f32; SINC_TAPS]] {
        let start = band.min(3) * SINC_PHASES;
        &self.bands[start..start + SINC_PHASES]
    }
}

/// Fast 16-tap dot product using two `F32x8` vectors with balanced tree reduction.
#[inline(always)]
pub fn dot16(a: &[f32], c: &[f32; SINC_TAPS]) -> f32 {
    let p = (F32x8::load(&a[..8]) * F32x8::load(&c[..8])
        + F32x8::load(&a[8..16]) * F32x8::load(&c[8..16]))
        .to_array();
    ((p[0] + p[4]) + (p[1] + p[5])) + ((p[2] + p[6]) + (p[3] + p[7]))
}

/// Filter response shape for `Biquad`.
#[derive(Clone, Copy, Debug, PartialEq)]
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

/// Second-order IIR filter in transposed direct form II with NaN and denormal protection.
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

    /// Recomputes RBJ cookbook coefficients without touching filter state (`z1`, `z2`).
    pub fn configure(&mut self, kind: FilterKind, sample_rate: f32, freq_hz: f32, q: f32, gain_db: f32) {
        let sr = sample_rate.max(1000.0);
        let f = freq_hz.clamp(10.0, sr * 0.49);
        let q = q.clamp(0.05, 40.0);
        let w0 = TAU * f / sr;
        let (sin_w, cos_w) = sin_cos(w0);
        let alpha = sin_w / (2.0 * q);
        let a = powf(10.0, gain_db.clamp(-48.0, 48.0) / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::LowPass => {
                let c = 1.0 - cos_w;
                (c * 0.5, c, c * 0.5, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha)
            }
            FilterKind::HighPass => {
                let c = 1.0 + cos_w;
                (c * 0.5, -c, c * 0.5, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha)
            }
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha),
            FilterKind::Notch => (1.0, -2.0 * cos_w, 1.0, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha),
            FilterKind::AllPass => {
                (1.0 - alpha, -2.0 * cos_w, 1.0 + alpha, 1.0 + alpha, -2.0 * cos_w, 1.0 - alpha)
            }
            FilterKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos_w,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w),
                    a * ((a + 1.0) - (a - 1.0) * cos_w - sq),
                    (a + 1.0) + (a - 1.0) * cos_w + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w),
                    (a + 1.0) + (a - 1.0) * cos_w - sq,
                )
            }
            FilterKind::HighShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w),
                    a * ((a + 1.0) + (a - 1.0) * cos_w - sq),
                    (a + 1.0) - (a - 1.0) * cos_w + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w),
                    (a + 1.0) - (a - 1.0) * cos_w - sq,
                )
            }
        };
        let inv = if a0.abs() > 1e-12 { 1.0 / a0 } else { 1.0 };
        self.b0 = b0 * inv;
        self.b1 = b1 * inv;
        self.b2 = b2 * inv;
        self.a1 = a1 * inv;
        self.a2 = a2 * inv;
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline(always)]
    pub fn process(&mut self, input: f32) -> f32 {
        let y = self.b0 * input + self.z1;
        self.z1 = self.b1 * input - self.a1 * y + self.z2;
        self.z2 = self.b2 * input - self.a2 * y;
        y
    }

    #[inline(always)]
    pub fn coeffs(&self) -> (f32, f32, f32, f32, f32, f32, f32) {
        (self.b0, self.b1, self.b2, self.a1, self.a2, self.z1, self.z2)
    }

    #[inline(always)]
    pub fn set_state(&mut self, z1: f32, z2: f32) {
        self.z1 = z1;
        self.z2 = z2;
    }

    /// Flushes denormals and NaNs once per block instead of paying branch costs per sample.
    #[inline(always)]
    pub fn scrub_state(&mut self) {
        if self.z1.abs() < 1e-24 || !self.z1.is_finite() { self.z1 = 0.0; }
        if self.z2.abs() < 1e-24 || !self.z2.is_finite() { self.z2 = 0.0; }
    }

    /// Magnitude response `|H(e^{jw})|` at `freq_hz`.
    pub fn magnitude(&self, sample_rate: f32, freq_hz: f32) -> f32 {
        let w = TAU * freq_hz / sample_rate.max(1.0);
        let (c1, c2) = (cos(w), cos(2.0 * w));
        let (s1, s2) = (sin(w), sin(2.0 * w));
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        ((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-20)).sqrt()
    }
}

/// Precomputed radix-2 Cooley-Tukey FFT plan with zero allocation during transforms.
#[derive(Clone, Debug)]
pub struct FftPlan {
    size: usize,
    bit_rev: Vec<usize>,
    cos_tw: Vec<f32>,
    sin_tw: Vec<f32>,
}

impl FftPlan {
    pub fn new(size: usize) -> Option<Self> {
        if size < 2 || !size.is_power_of_two() || size > 65_536 {
            return None;
        }
        let bits = size.trailing_zeros();
        let mut bit_rev = vec![0usize; size];
        for i in 0..size {
            bit_rev[i] = i.reverse_bits() >> (usize::BITS - bits);
        }
        let mut cos_tw = Vec::with_capacity(size / 2);
        let mut sin_tw = Vec::with_capacity(size / 2);
        for k in 0..(size / 2) {
            let angle = -TAU * k as f32 / size as f32;
            let (s, c) = sin_cos(angle);
            cos_tw.push(c);
            sin_tw.push(s);
        }
        Some(Self { size, bit_rev, cos_tw, sin_tw })
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// In-place forward (`inverse = false`) or normalized inverse (`inverse = true`) FFT.
    pub fn transform(&self, re: &mut [f32], im: &mut [f32], inverse: bool) {
        let n = self.size;
        if re.len() < n || im.len() < n {
            return;
        }
        for i in 0..n {
            let j = self.bit_rev[i];
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { -1.0 } else { 1.0 };
        let mut len = 2usize;
        while len <= n {
            let half = len >> 1;
            let stride = n / len;
            let mut start = 0usize;
            while start < n {
                for k in 0..half {
                    let tw = k * stride;
                    let wr = self.cos_tw[tw];
                    let wi = self.sin_tw[tw] * sign;
                    let i0 = start + k;
                    let i1 = i0 + half;
                    let tr = wr * re[i1] - wi * im[i1];
                    let ti = wr * im[i1] + wi * re[i1];
                    re[i1] = re[i0] - tr;
                    im[i1] = im[i0] - ti;
                    re[i0] += tr;
                    im[i0] += ti;
                }
                start += len;
            }
            len <<= 1;
        }
        if inverse {
            let inv_n = 1.0 / n as f32;
            for i in 0..n {
                re[i] *= inv_n;
                im[i] *= inv_n;
            }
        }
    }
}

/// Converts linear amplitude to decibels, flooring silence at -120 dB.
pub fn amp_to_db(amp: f32) -> f32 {
    if amp > 1e-6 { 20.0 * aero_math::log2(amp) / aero_math::log2(10.0) } else { -120.0 }
}

/// Converts decibels to linear amplitude.
pub fn db_to_amp(db: f32) -> f32 {
    if db <= -120.0 { 0.0 } else { exp(db * (aero_math::ln(10.0) / 20.0)) }
}

/// Returns a finite sample clamped to `[-limit, limit]`; NaN/Inf become 0.
#[inline(always)]
pub fn sanitize(x: f32, limit: f32) -> f32 {
    if x.is_finite() { x.clamp(-limit, limit) } else { 0.0 }
}
