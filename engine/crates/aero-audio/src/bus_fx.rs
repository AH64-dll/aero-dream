//! Plain-data bus effect descriptors, click-free crossfading effect slots, and lock-free meters.
use crate::dsp::{Biquad, FilterKind};
use crate::effects::{Chorus, Compressor, Distortion, DistortionMode, Limiter, ParametricEq, StereoDelay};
use crate::reverb::{ConvReverb, FdnReverb};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const MAX_FX_PER_BUS: usize = 8;
pub const FX_XFADE_LEN: usize = 128;

/// Serializable description of one effect placed in a mixer bus slot.
#[derive(Clone, Debug)]
pub enum EffectDesc {
    Eq {
        low_freq: f32, low_gain_db: f32,
        mid1_freq: f32, mid1_q: f32, mid1_gain_db: f32,
        mid2_freq: f32, mid2_q: f32, mid2_gain_db: f32,
        high_freq: f32, high_gain_db: f32,
    },
    Filter { kind: FilterKind, freq_hz: f32, q: f32, gain_db: f32 },
    Compressor {
        threshold_db: f32, ratio: f32, attack_ms: f32, release_ms: f32,
        makeup_db: f32, sidechain_bus: Option<usize>,
    },
    Limiter { ceiling_db: f32, lookahead_ms: f32, release_ms: f32 },
    Delay { max_delay_sec: f32, delay_sec: f32, feedback: f32, damping: f32, wet: f32 },
    Chorus { rate_hz: f32, depth_ms: f32, wet: f32 },
    Distortion { mode: DistortionMode, drive: f32, tone_hz: f32, wet: f32 },
    FdnReverb { room_size: f32, decay_sec: f32, damping: f32, wet: f32 },
    Convolution { ir: Vec<f32>, wet: f32 },
}

enum DspState {
    Eq(ParametricEq, ParametricEq),
    Filter(Biquad, Biquad),
    Compressor { comp: Compressor, sidechain_bus: Option<usize> },
    Limiter(Limiter),
    Delay(StereoDelay),
    Chorus(Chorus),
    Distortion(Distortion, Distortion),
    FdnReverb(FdnReverb),
    Convolution { left: ConvReverb, right: ConvReverb, scratch_l: Vec<f32>, scratch_r: Vec<f32> },
}

/// Pre-allocated DSP instance constructed on the control thread before sending to the mixer.
pub struct BusFxInstance {
    state: DspState,
}

impl BusFxInstance {
    /// Builds DSP buffers upfront; returns `None` if convolution parameters are invalid.
    pub fn build(desc: &EffectDesc, sample_rate: f32, block_size: usize) -> Option<Self> {
        let sr = sample_rate.max(8000.0);
        let state = match desc {
            EffectDesc::Eq {
                low_freq, low_gain_db, mid1_freq, mid1_q, mid1_gain_db,
                mid2_freq, mid2_q, mid2_gain_db, high_freq, high_gain_db,
            } => {
                let mut eq_l = ParametricEq::new(sr);
                eq_l.set_low_shelf(sr, *low_freq, 0.707, *low_gain_db);
                eq_l.set_mid(sr, 1, *mid1_freq, *mid1_q, *mid1_gain_db);
                eq_l.set_mid(sr, 2, *mid2_freq, *mid2_q, *mid2_gain_db);
                eq_l.set_high_shelf(sr, *high_freq, 0.707, *high_gain_db);
                let eq_r = eq_l.clone();
                DspState::Eq(eq_l, eq_r)
            }
            EffectDesc::Filter { kind, freq_hz, q, gain_db } => {
                let (mut l, mut r) = (Biquad::bypass(), Biquad::bypass());
                l.configure(*kind, sr, *freq_hz, *q, *gain_db);
                r.configure(*kind, sr, *freq_hz, *q, *gain_db);
                DspState::Filter(l, r)
            }
            EffectDesc::Compressor {
                threshold_db, ratio, attack_ms, release_ms, makeup_db, sidechain_bus,
            } => {
                let mut comp = Compressor::new(sr, *threshold_db, *ratio, *attack_ms, *release_ms);
                comp.makeup_db = *makeup_db;
                DspState::Compressor { comp, sidechain_bus: *sidechain_bus }
            }
            EffectDesc::Limiter { ceiling_db, lookahead_ms, release_ms } => {
                DspState::Limiter(Limiter::new(sr, *ceiling_db, *lookahead_ms, *release_ms))
            }
            EffectDesc::Delay { max_delay_sec, delay_sec, feedback, damping, wet } => {
                let mut d = StereoDelay::new(sr, *max_delay_sec);
                d.delay_samples = (delay_sec.max(0.001) * sr) as usize;
                d.feedback = *feedback;
                d.damping = *damping;
                d.wet = *wet;
                DspState::Delay(d)
            }
            EffectDesc::Chorus { rate_hz, depth_ms, wet } => {
                let mut c = Chorus::new(sr);
                c.rate_hz = *rate_hz;
                c.depth_ms = *depth_ms;
                c.wet = *wet;
                DspState::Chorus(c)
            }
            EffectDesc::Distortion { mode, drive, tone_hz, wet } => {
                let mut dl = Distortion::new(*mode, *drive, sr, *tone_hz);
                let mut dr = Distortion::new(*mode, *drive, sr, *tone_hz);
                dl.wet = *wet;
                dr.wet = *wet;
                DspState::Distortion(dl, dr)
            }
            EffectDesc::FdnReverb { room_size, decay_sec, damping, wet } => {
                let mut r = FdnReverb::new(sr, *room_size, *decay_sec);
                r.damping = *damping;
                r.wet = *wet;
                DspState::FdnReverb(r)
            }
            EffectDesc::Convolution { ir, wet } => {
                let blk = block_size.max(32).next_power_of_two();
                let mut left = ConvReverb::new(ir, blk)?;
                let mut right = ConvReverb::new(ir, blk)?;
                left.wet = *wet;
                right.wet = *wet;
                DspState::Convolution {
                    left, right, scratch_l: vec![0.0; blk], scratch_r: vec![0.0; blk],
                }
            }
        };
        Some(Self { state })
    }

    /// Processes `frames` interleaved stereo/multichannel samples (L/R processed, extras dry).
    /// Reads optional sidechain key from `sidechain_buf`. Zero heap allocation.
    pub fn process(&mut self, buf: &mut [f32], frames: usize, ch: usize, sidechain: Option<&[f32]>) {
        match &mut self.state {
            DspState::Eq(eq_l, eq_r) => {
                for f in 0..frames {
                    buf[f * ch] = eq_l.process(buf[f * ch]);
                    if ch > 1 { buf[f * ch + 1] = eq_r.process(buf[f * ch + 1]); }
                }
            }
            DspState::Filter(l, r) => {
                for f in 0..frames {
                    buf[f * ch] = l.process(buf[f * ch]);
                    if ch > 1 { buf[f * ch + 1] = r.process(buf[f * ch + 1]); }
                }
                l.scrub_state();
                r.scrub_state();
            }
            DspState::Compressor { comp, sidechain_bus } => {
                let use_sc = sidechain_bus.is_some() && sidechain.is_some();
                for f in 0..frames {
                    let key = if use_sc {
                        let sc = sidechain.unwrap();
                        if ch > 1 { (sc[f * ch].abs()).max(sc[f * ch + 1].abs()) } else { sc[f * ch].abs() }
                    } else if ch > 1 {
                        buf[f * ch].abs().max(buf[f * ch + 1].abs())
                    } else {
                        buf[f * ch].abs()
                    };
                    let g = comp.process_sample(1.0, key);
                    for c in 0..ch { buf[f * ch + c] *= g; }
                }
            }
            DspState::Limiter(lim) => {
                for f in 0..frames {
                    let l = buf[f * ch];
                    let r = if ch > 1 { buf[f * ch + 1] } else { l };
                    let (ol, or) = lim.process_stereo(l, r);
                    buf[f * ch] = ol;
                    if ch > 1 { buf[f * ch + 1] = or; }
                }
            }
            DspState::Delay(d) => {
                for f in 0..frames {
                    let l = buf[f * ch];
                    let r = if ch > 1 { buf[f * ch + 1] } else { l };
                    let (ol, or) = d.process_stereo(l, r);
                    buf[f * ch] = ol;
                    if ch > 1 { buf[f * ch + 1] = or; }
                }
            }
            DspState::Chorus(c) => {
                for f in 0..frames {
                    let l = buf[f * ch];
                    let r = if ch > 1 { buf[f * ch + 1] } else { l };
                    let (ol, or) = c.process_stereo(l, r);
                    buf[f * ch] = ol;
                    if ch > 1 { buf[f * ch + 1] = or; }
                }
            }
            DspState::Distortion(dl, dr) => {
                for f in 0..frames {
                    buf[f * ch] = dl.process(buf[f * ch]);
                    if ch > 1 { buf[f * ch + 1] = dr.process(buf[f * ch + 1]); }
                }
            }
            DspState::FdnReverb(rv) => {
                for f in 0..frames {
                    let l = buf[f * ch];
                    let r = if ch > 1 { buf[f * ch + 1] } else { l };
                    let (ol, or) = rv.process_stereo(l, r);
                    buf[f * ch] = ol;
                    if ch > 1 { buf[f * ch + 1] = or; }
                }
            }
            DspState::Convolution { left, right, scratch_l, scratch_r } => {
                let b = left.block_size();
                if frames != b {
                    // Process exact block chunks when block size aligns.
                    let mut off = 0;
                    while off + b <= frames {
                        for i in 0..b {
                            scratch_l[i] = buf[(off + i) * ch];
                            scratch_r[i] = if ch > 1 { buf[(off + i) * ch + 1] } else { scratch_l[i] };
                        }
                        left.process_block(&mut scratch_l[..b]);
                        right.process_block(&mut scratch_r[..b]);
                        for i in 0..b {
                            buf[(off + i) * ch] = scratch_l[i];
                            if ch > 1 { buf[(off + i) * ch + 1] = scratch_r[i]; }
                        }
                        off += b;
                    }
                } else {
                    for i in 0..b {
                        scratch_l[i] = buf[i * ch];
                        scratch_r[i] = if ch > 1 { buf[i * ch + 1] } else { scratch_l[i] };
                    }
                    left.process_block(&mut scratch_l[..b]);
                    right.process_block(&mut scratch_r[..b]);
                    for i in 0..b {
                        buf[i * ch] = scratch_l[i];
                        if ch > 1 { buf[i * ch + 1] = scratch_r[i]; }
                    }
                }
            }
        }
    }

    pub fn sidechain_bus(&self) -> Option<usize> {
        match &self.state {
            DspState::Compressor { sidechain_bus, .. } => *sidechain_bus,
            _ => None,
        }
    }
}

/// Atomic peak/RMS meter readable safely from the control thread without locks.
#[derive(Clone, Default)]
pub struct BusMeter {
    pub peak: Arc<AtomicU32>,
    pub rms: Arc<AtomicU32>,
}

impl BusMeter {
    pub fn update(&self, buf: &[f32]) {
        if buf.is_empty() { return; }
        let mut peak = 0.0f32;
        let mut sum_sq = 0.0f32;
        for &s in buf {
            let a = s.abs();
            if a > peak { peak = a; }
            sum_sq += s * s;
        }
        let rms = (sum_sq / buf.len() as f32).sqrt();
        self.peak.store(peak.to_bits(), Ordering::Relaxed);
        self.rms.store(rms.to_bits(), Ordering::Relaxed);
    }

    pub fn read(&self) -> (f32, f32) {
        (f32::from_bits(self.peak.load(Ordering::Relaxed)), f32::from_bits(self.rms.load(Ordering::Relaxed)))
    }
}

/// One bus effect slot supporting click-free wet crossfades when swapped or bypassed live.
pub struct BusFxSlot {
    pub active: Option<Box<BusFxInstance>>,
    pub pending: Option<Box<BusFxInstance>>,
    pub bypassed: bool,
    mix: f32,
    xfade_pos: usize,
    swapping: bool,
}

impl Default for BusFxSlot {
    fn default() -> Self {
        Self { active: None, pending: None, bypassed: false, mix: 1.0, xfade_pos: 0, swapping: false }
    }
}

impl BusFxSlot {
    /// Queues a click-free swap; returns any superseded unstarted instance for off-thread drop.
    pub fn queue_replace(&mut self, next: Option<Box<BusFxInstance>>) -> Option<Box<BusFxInstance>> {
        let displaced = self.pending.take();
        if self.active.is_none() {
            self.active = next;
            self.mix = 0.0;
            self.swapping = false;
        } else {
            self.pending = next;
            self.xfade_pos = 0;
            self.swapping = true;
        }
        displaced
    }

    /// Processes `buf`, returning any finished retired effect instance to free off-thread.
    pub fn process_into(
        &mut self,
        buf: &mut [f32],
        dry: &mut [f32],
        frames: usize,
        ch: usize,
        sidechain: Option<&[f32]>,
    ) -> Option<Box<BusFxInstance>> {
        let len = frames * ch;
        let has_fx = self.active.is_some();
        if !has_fx && !self.swapping {
            return None;
        }
        dry[..len].copy_from_slice(&buf[..len]);
        if let Some(fx) = &mut self.active {
            fx.process(&mut buf[..len], frames, ch, sidechain);
        }
        if self.swapping {
            // Smoothly fade active instance down to dry before swapping in `pending`.
            for f in 0..frames {
                let t = (self.xfade_pos as f32 / FX_XFADE_LEN as f32).clamp(0.0, 1.0);
                let g = 1.0 - t;
                for c in 0..ch {
                    let i = f * ch + c;
                    buf[i] = dry[i] + (buf[i] - dry[i]) * g;
                }
                if self.xfade_pos < FX_XFADE_LEN { self.xfade_pos += 1; }
            }
            if self.xfade_pos >= FX_XFADE_LEN {
                let old = self.active.take();
                self.active = self.pending.take();
                self.swapping = false;
                self.mix = 0.0;
                return old;
            }
            return None;
        }
        let target = if self.bypassed { 0.0 } else { 1.0 };
        if (self.mix - target).abs() < 1e-4 && target == 1.0 {
            return None;
        }
        let step = if target > self.mix { 1.0 / FX_XFADE_LEN as f32 } else { -1.0 / FX_XFADE_LEN as f32 };
        for f in 0..frames {
            self.mix = if step > 0.0 { (self.mix + step).min(target) } else { (self.mix + step).max(target) };
            let m = self.mix;
            for c in 0..ch {
                let i = f * ch + c;
                buf[i] = dry[i] + (buf[i] - dry[i]) * m;
            }
        }
        None
    }
}
