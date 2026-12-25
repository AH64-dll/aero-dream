//! Algorithmic 8-line Hadamard FDN reverb and uniformly partitioned overlap-save FFT convolution.
use crate::dsp::{sanitize, FftPlan};
use aero_math::powf;

const FDN_LINES: usize = 8;
const FDN_BASE_PRIMES: [usize; FDN_LINES] = [1103, 1327, 1559, 1789, 2063, 2341, 2657, 2971];
const DIFFUSE_PRIMES: [usize; 2] = [223, 359];

/// 8-line Hadamard feedback delay network reverb with input diffusion and damping.
#[derive(Clone, Debug)]
pub struct FdnReverb {
    sr: f32,
    lines: Vec<Vec<f32>>,
    pos: [usize; FDN_LINES],
    lp: [f32; FDN_LINES],
    diff: Vec<Vec<f32>>,
    diff_pos: [usize; 2],
    gains: [f32; FDN_LINES],
    damping: f32,
    pub wet: f32,
    rt60: f32,
}

impl FdnReverb {
    pub fn new(sr: f32, size: f32, rt60_sec: f32) -> Self {
        let s = sr.max(8000.0);
        let scale = (s / 48_000.0) * size.clamp(0.25, 4.0);
        let mut lines = Vec::with_capacity(FDN_LINES);
        for &p in &FDN_BASE_PRIMES {
            lines.push(vec![0.0f32; ((p as f32 * scale).round() as usize).max(64)]);
        }
        let mut diff = Vec::with_capacity(2);
        for &p in &DIFFUSE_PRIMES {
            diff.push(vec![0.0f32; ((p as f32 * (s / 48_000.0)).round() as usize).max(16)]);
        }
        let mut rev = Self {
            sr: s,
            lines,
            pos: [0; FDN_LINES],
            lp: [0.0; FDN_LINES],
            diff,
            diff_pos: [0; 2],
            gains: [0.7; FDN_LINES],
            damping: 0.35,
            wet: 0.35,
            rt60: rt60_sec.clamp(0.05, 12.0),
        };
        rev.update_gains();
        rev
    }

    pub fn set_rt60(&mut self, rt60_sec: f32) {
        self.rt60 = rt60_sec.clamp(0.05, 12.0);
        self.update_gains();
    }

    pub fn set_damping(&mut self, damping: f32) {
        self.damping = damping.clamp(0.0, 0.95);
    }

    fn update_gains(&mut self) {
        // g_i = 10^(-3 * L_i / (sr * rt60)) ensures -60 dB decay after `rt60` seconds.
        let denom = (self.sr * self.rt60.max(0.05)).max(1.0);
        for (i, g) in self.gains.iter_mut().enumerate() {
            let l = self.lines[i].len() as f32;
            *g = powf(10.0, -3.0 * l / denom).clamp(0.0, 0.995);
        }
    }

    pub fn reset(&mut self) {
        for l in &mut self.lines { l.fill(0.0); }
        for d in &mut self.diff { d.fill(0.0); }
        self.pos = [0; FDN_LINES];
        self.diff_pos = [0; 2];
        self.lp = [0.0; FDN_LINES];
    }

    #[inline(always)]
    fn diffuse(buf: &mut [f32], pos: &mut usize, x: f32, coeff: f32) -> f32 {
        let d = buf[*pos];
        let y = -coeff * x + d;
        buf[*pos] = sanitize(x + coeff * y, 8.0);
        *pos = (*pos + 1) % buf.len();
        y
    }

    #[inline(always)]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let in_l = sanitize(l, 8.0);
        let in_r = sanitize(r, 8.0);
        let mono = 0.5 * (in_l + in_r);
        let d0 = Self::diffuse(&mut self.diff[0], &mut self.diff_pos[0], mono, 0.65);
        let diff_in = Self::diffuse(&mut self.diff[1], &mut self.diff_pos[1], d0, 0.65);

        let mut rd = [0.0f32; FDN_LINES];
        let damp = self.damping;
        for i in 0..FDN_LINES {
            let raw = self.lines[i][self.pos[i]];
            self.lp[i] += (raw - self.lp[i]) * (1.0 - damp);
            rd[i] = self.lp[i] * self.gains[i];
        }
        // Fast Walsh-Hadamard orthogonal mixing (scaled by 1/sqrt(8)).
        let mut h = rd;
        for step in [1usize, 2, 4] {
            let mut i = 0;
            while i < FDN_LINES {
                for j in 0..step {
                    let a = h[i + j];
                    let b = h[i + j + step];
                    h[i + j] = a + b;
                    h[i + j + step] = a - b;
                }
                i += step * 2;
            }
        }
        let norm = 1.0 / (FDN_LINES as f32).sqrt();
        let mut out_l = 0.0f32;
        let mut out_r = 0.0f32;
        for i in 0..FDN_LINES {
            let inj = if i % 2 == 0 { diff_in * 0.5 } else { -diff_in * 0.5 };
            self.lines[i][self.pos[i]] = sanitize(h[i] * norm + inj, 8.0);
            self.pos[i] = (self.pos[i] + 1) % self.lines[i].len();
            if i % 2 == 0 { out_l += rd[i]; } else { out_r += rd[i]; }
        }
        let wet_s = 0.5 * self.wet;
        let dry = 1.0 - self.wet;
        (in_l * dry + out_l * wet_s, in_r * dry + out_r * wet_s)
    }
}

/// Uniformly partitioned FFT overlap-save convolver (zero allocations in `process_block`).
#[derive(Clone, Debug)]
pub struct ConvReverb {
    block_size: usize,
    fft_size: usize,
    parts: usize,
    plan: FftPlan,
    ir_re: Vec<Vec<f32>>,
    ir_im: Vec<Vec<f32>>,
    hist_re: Vec<Vec<f32>>,
    hist_im: Vec<Vec<f32>>,
    head: usize,
    input_tail: Vec<f32>,
    tmp_re: Vec<f32>,
    tmp_im: Vec<f32>,
    acc_re: Vec<f32>,
    acc_im: Vec<f32>,
    pub wet: f32,
}

impl ConvReverb {
    pub fn new(ir: &[f32], block_size: usize) -> Option<Self> {
        if ir.is_empty() || block_size < 16 || !block_size.is_power_of_two() {
            return None;
        }
        let fft_size = block_size * 2;
        let plan = FftPlan::new(fft_size)?;
        let parts = ir.len().div_ceil(block_size);
        let mut ir_re = Vec::with_capacity(parts);
        let mut ir_im = Vec::with_capacity(parts);
        for p in 0..parts {
            let mut re = vec![0.0f32; fft_size];
            let mut im = vec![0.0f32; fft_size];
            let s = p * block_size;
            let e = (s + block_size).min(ir.len());
            for (k, &v) in ir[s..e].iter().enumerate() {
                re[k] = sanitize(v, 8.0);
            }
            plan.transform(&mut re, &mut im, false);
            ir_re.push(re);
            ir_im.push(im);
        }
        let hist_re = vec![vec![0.0f32; fft_size]; parts];
        let hist_im = vec![vec![0.0f32; fft_size]; parts];
        Some(Self {
            block_size, fft_size, parts, plan, ir_re, ir_im, hist_re, hist_im, head: 0,
            input_tail: vec![0.0f32; block_size],
            tmp_re: vec![0.0f32; fft_size], tmp_im: vec![0.0f32; fft_size],
            acc_re: vec![0.0f32; fft_size], acc_im: vec![0.0f32; fft_size],
            wet: 0.35,
        })
    }

    pub fn block_size(&self) -> usize {
        self.block_size
    }

    pub fn reset(&mut self) {
        for r in &mut self.hist_re { r.fill(0.0); }
        for i in &mut self.hist_im { i.fill(0.0); }
        self.input_tail.fill(0.0);
        self.head = 0;
    }

    /// Convolves a mono buffer in-place (arbitrary length, internally chunked to `block_size`).
    pub fn process_block(&mut self, buf: &mut [f32]) {
        let bs = self.block_size;
        let mut off = 0usize;
        while off < buf.len() {
            let take = (buf.len() - off).min(bs);
            self.tmp_re[..bs].copy_from_slice(&self.input_tail);
            for i in 0..bs {
                self.tmp_re[bs + i] = if i < take { sanitize(buf[off + i], 8.0) } else { 0.0 };
            }
            self.input_tail.copy_from_slice(&self.tmp_re[bs..bs * 2]);
            self.tmp_im.fill(0.0);
            self.plan.transform(&mut self.tmp_re, &mut self.tmp_im, false);

            self.hist_re[self.head].copy_from_slice(&self.tmp_re);
            self.hist_im[self.head].copy_from_slice(&self.tmp_im);

            self.acc_re.fill(0.0);
            self.acc_im.fill(0.0);
            for p in 0..self.parts {
                let hi = (self.head + self.parts - p) % self.parts;
                let hr = &self.hist_re[hi];
                let hii = &self.hist_im[hi];
                let kr = &self.ir_re[p];
                let ki = &self.ir_im[p];
                for k in 0..self.fft_size {
                    self.acc_re[k] += hr[k] * kr[k] - hii[k] * ki[k];
                    self.acc_im[k] += hr[k] * ki[k] + hii[k] * kr[k];
                }
            }
            self.plan.transform(&mut self.acc_re, &mut self.acc_im, true);
            let dry = 1.0 - self.wet;
            for i in 0..take {
                let x = sanitize(buf[off + i], 8.0);
                // Overlap-save discards the aliased first half `[0..bs)`.
                buf[off + i] = sanitize(x * dry + self.acc_re[bs + i] * self.wet, 8.0);
            }
            self.head = (self.head + 1) % self.parts;
            off += take;
        }
    }
}
