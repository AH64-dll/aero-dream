//! Reverbs: 8-channel Hadamard FDN reverb and uniformly partitioned FFT convolution reverb.
use crate::dsp::{sanitize, FftPlan};
use aero_math::powf;

/// Single-pole low-pass damped delay line used inside the FDN feedback matrix.
#[derive(Clone, Debug)]
struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
    lp: f32,
}

impl DelayLine {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(4)], pos: 0, lp: 0.0 }
    }
    fn read(&self) -> f32 {
        self.buf[self.pos]
    }
    fn write_damped(&mut self, x: f32, damp: f32) {
        self.lp += (x - self.lp) * (1.0 - damp);
        self.buf[self.pos] = sanitize(self.lp, 4.0);
        self.pos += 1;
        if self.pos >= self.buf.len() { self.pos = 0; }
    }
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.lp = 0.0;
    }
}

/// High-density 8-line Hadamard feedback-delay-network reverb with input diffusion allpasses.
#[derive(Clone, Debug)]
pub struct FdnReverb {
    lines: [DelayLine; 8],
    ap1: DelayLine,
    ap2: DelayLine,
    feedback: [f32; 8],
    pub damping: f32,
    pub wet: f32,
    sample_rate: f32,
    decay_sec: f32,
}

impl FdnReverb {
    /// Creates an FDN reverb scaled to `room_size` (`0.2..=2.0`) and `decay_sec` RT60.
    pub fn new(sample_rate: f32, room_size: f32, decay_sec: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let scale = (sr / 48_000.0) * room_size.clamp(0.2, 2.0);
        // Mutually prime lengths suppress metallic ringing modes.
        let base = [1103usize, 1327, 1559, 1789, 2063, 2341, 2657, 2971];
        let lines = [
            DelayLine::new((base[0] as f32 * scale) as usize),
            DelayLine::new((base[1] as f32 * scale) as usize),
            DelayLine::new((base[2] as f32 * scale) as usize),
            DelayLine::new((base[3] as f32 * scale) as usize),
            DelayLine::new((base[4] as f32 * scale) as usize),
            DelayLine::new((base[5] as f32 * scale) as usize),
            DelayLine::new((base[6] as f32 * scale) as usize),
            DelayLine::new((base[7] as f32 * scale) as usize),
        ];
        let mut r = Self {
            lines,
            ap1: DelayLine::new((223.0 * scale) as usize),
            ap2: DelayLine::new((359.0 * scale) as usize),
            feedback: [0.0; 8],
            damping: 0.35,
            wet: 0.3,
            sample_rate: sr,
            decay_sec: decay_sec.clamp(0.1, 20.0),
        };
        r.set_decay(decay_sec);
        r
    }

    pub fn set_decay(&mut self, decay_sec: f32) {
        self.decay_sec = decay_sec.clamp(0.1, 20.0);
        for i in 0..8 {
            let secs = self.lines[i].buf.len() as f32 / self.sample_rate;
            // RT60 (-60 dB) corresponds to amplitude factor 1e-3.
            self.feedback[i] = powf(0.001, secs / self.decay_sec).clamp(0.0, 0.99);
        }
    }

    pub fn reset(&mut self) {
        for l in &mut self.lines { l.reset(); }
        self.ap1.reset();
        self.ap2.reset();
    }

    pub fn process_stereo(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let mut mono = sanitize((in_l + in_r) * 0.5, 4.0);
        mono = allpass(&mut self.ap1, mono, 0.6);
        mono = allpass(&mut self.ap2, mono, 0.55);

        let mut x = [0.0f32; 8];
        for i in 0..8 { x[i] = self.lines[i].read(); }
        // Fast Walsh-Hadamard 8x8 orthogonal mix scaled by 1/sqrt(8).
        let mut y = x;
        for step in [1usize, 2, 4] {
            let mut i = 0;
            while i < 8 {
                for j in i..(i + step) {
                    let (a, b) = (y[j], y[j + step]);
                    y[j] = a + b;
                    y[j + step] = a - b;
                }
                i += step * 2;
            }
        }
        const INV_SQRT8: f32 = 0.353_553_38;
        let damp = self.damping.clamp(0.0, 0.92);
        for i in 0..8 {
            let sign = if i & 1 == 0 { 1.0 } else { -1.0 };
            let next = y[i] * INV_SQRT8 * self.feedback[i] + mono * (0.25 * sign);
            self.lines[i].write_damped(next, damp);
        }
        let wet_l = (x[0] + x[2] - x[4] - x[6]) * 0.5;
        let wet_r = (x[1] - x[3] + x[5] - x[7]) * 0.5;
        let w = self.wet.clamp(0.0, 1.0);
        (sanitize(in_l * (1.0 - w) + wet_l * w, 4.0), sanitize(in_r * (1.0 - w) + wet_r * w, 4.0))
    }
}

fn allpass(line: &mut DelayLine, input: f32, g: f32) -> f32 {
    let d = line.read();
    let v = input + d * g;
    line.write_damped(v, 0.0);
    d - v * g
}

/// Uniformly partitioned overlap-save FFT convolution reverb (zero allocation during processing).
pub struct ConvReverb {
    block: usize,
    fft: FftPlan,
    ir_re: Vec<Vec<f32>>,
    ir_im: Vec<Vec<f32>>,
    fdl_re: Vec<Vec<f32>>,
    fdl_im: Vec<Vec<f32>>,
    fdl_head: usize,
    in_buf: Vec<f32>,
    out_acc_re: Vec<f32>,
    out_acc_im: Vec<f32>,
    work_re: Vec<f32>,
    work_im: Vec<f32>,
    pub wet: f32,
}

impl ConvReverb {
    /// Precomputes partitioned FFT spectra for a mono impulse response `ir`.
    pub fn new(ir: &[f32], block_size: usize) -> Option<Self> {
        let block = block_size.max(32).next_power_of_two();
        let fft_size = block * 2;
        let fft = FftPlan::new(fft_size)?;
        let parts = if ir.is_empty() { 1 } else { (ir.len() + block - 1) / block };
        let mut ir_re = Vec::with_capacity(parts);
        let mut ir_im = Vec::with_capacity(parts);
        for p in 0..parts {
            let mut re = vec![0.0f32; fft_size];
            let mut im = vec![0.0f32; fft_size];
            let start = p * block;
            let end = (start + block).min(ir.len());
            for i in start..end {
                re[i - start] = sanitize(ir[i], 4.0);
            }
            fft.transform(&mut re, &mut im, false);
            ir_re.push(re);
            ir_im.push(im);
        }
        let fdl_re = vec![vec![0.0f32; fft_size]; parts];
        let fdl_im = vec![vec![0.0f32; fft_size]; parts];
        Some(Self {
            block, fft, ir_re, ir_im, fdl_re, fdl_im, fdl_head: 0,
            in_buf: vec![0.0; fft_size],
            out_acc_re: vec![0.0; fft_size],
            out_acc_im: vec![0.0; fft_size],
            work_re: vec![0.0; fft_size],
            work_im: vec![0.0; fft_size],
            wet: 0.35,
        })
    }

    pub fn block_size(&self) -> usize {
        self.block
    }

    /// Convolves exactly `block_size()` mono samples in place with zero heap allocation.
    pub fn process_block(&mut self, samples: &mut [f32]) {
        let b = self.block;
        let n = b * 2;
        if samples.len() < b { return; }
        // Shift previous block into first half of overlap-save buffer.
        self.in_buf.copy_within(b..n, 0);
        for i in 0..b {
            self.in_buf[b + i] = sanitize(samples[i], 4.0);
        }
        let parts = self.ir_re.len();
        self.fdl_head = (self.fdl_head + parts - 1) % parts;
        self.fdl_re[self.fdl_head].copy_from_slice(&self.in_buf);
        self.fdl_im[self.fdl_head].fill(0.0);
        self.fft.transform(&mut self.fdl_re[self.fdl_head], &mut self.fdl_im[self.fdl_head], false);

        self.out_acc_re.fill(0.0);
        self.out_acc_im.fill(0.0);
        for p in 0..parts {
            let slot = (self.fdl_head + p) % parts;
            let xr = &self.fdl_re[slot];
            let xi = &self.fdl_im[slot];
            let hr = &self.ir_re[p];
            let hi = &self.ir_im[p];
            for k in 0..n {
                self.out_acc_re[k] += xr[k] * hr[k] - xi[k] * hi[k];
                self.out_acc_im[k] += xr[k] * hi[k] + xi[k] * hr[k];
            }
        }
        self.work_re.copy_from_slice(&self.out_acc_re);
        self.work_im.copy_from_slice(&self.out_acc_im);
        self.fft.transform(&mut self.work_re, &mut self.work_im, true);
        let w = self.wet.clamp(0.0, 1.0);
        for i in 0..b {
            let dry = samples[i];
            let wet_s = sanitize(self.work_re[b + i], 4.0);
            samples[i] = dry * (1.0 - w) + wet_s * w;
        }
    }
}
