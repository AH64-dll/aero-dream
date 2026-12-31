//! Per-bus effect slots with click-free live crossfading and lock-free peak/RMS meters.
use crate::dsp::{sanitize, Biquad, FilterKind};
use crate::effects::{Chorus, Compressor, Distortion, DistortionMode, Limiter, ParametricEq, StereoDelay};
use crate::reverb::{ConvReverb, FdnReverb};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const MAX_FX_PER_BUS: usize = 8;
pub const FX_XFADE_LEN: usize = 128;

/// Plain-data description of any effect insertable into a mixer bus slot.
#[derive(Clone, Debug)]
pub enum EffectDesc {
    Eq { low_db: f32, low_hz: f32, mid_db: f32, mid_hz: f32, mid_q: f32, high_db: f32, high_hz: f32 },
    Filter { kind: FilterKind, freq_hz: f32, q: f32, gain_db: f32 },
    Compressor {
        threshold_db: f32, ratio: f32, attack_ms: f32,
        release_ms: f32, makeup_db: f32, sidechain_bus: Option<usize>,
    },
    Limiter { ceiling_db: f32, lookahead_ms: f32, release_ms: f32 },
    Delay { delay_l_sec: f32, delay_r_sec: f32, feedback: f32, wet: f32, ping_pong: bool },
    Chorus { rate_hz: f32, depth_ms: f32, wet: f32 },
    Distortion { mode: DistortionMode, drive: f32, mix: f32 },
    FdnReverb { size: f32, rt60_sec: f32, damping: f32, wet: f32 },
    Convolution { ir: Vec<f32>, wet: f32 },
}

enum FxKind {
    Eq(Box<ParametricEq>, Box<ParametricEq>),
    Filter(Biquad, Biquad),
    Compressor(Compressor, Option<usize>),
    Limiter(Limiter),
    Delay(StereoDelay),
    Chorus(Chorus),
    Distortion(Distortion),
    FdnReverb(FdnReverb),
    Convolution(ConvReverb, ConvReverb),
}

/// Built DSP instance owned by a bus slot; never allocated on the audio thread.
pub struct BusFxInstance {
    kind: FxKind,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
}

impl BusFxInstance {
    pub fn build(desc: &EffectDesc, sr: f32, block_size: usize) -> Option<Self> {
        let bs = block_size.max(16).next_power_of_two();
        let kind = match desc {
            EffectDesc::Eq { low_db, low_hz, mid_db, mid_hz, mid_q, high_db, high_hz } => {
                let mut l = Box::new(ParametricEq::new(sr));
                l.set_low_shelf(sr, *low_hz, 0.707, *low_db);
                l.set_mid(sr, 1, *mid_hz, *mid_q, *mid_db);
                l.set_high_shelf(sr, *high_hz, 0.707, *high_db);
                let r = l.clone();
                FxKind::Eq(l, r)
            }
            EffectDesc::Filter { kind, freq_hz, q, gain_db } => {
                let mut l = Biquad::bypass();
                l.configure(*kind, sr, *freq_hz, *q, *gain_db);
                FxKind::Filter(l, l)
            }
            EffectDesc::Compressor {
                threshold_db, ratio, attack_ms, release_ms, makeup_db, sidechain_bus,
            } => {
                let mut c = Compressor::new(sr, *threshold_db, *ratio, *attack_ms, *release_ms);
                c.makeup_db = *makeup_db;
                FxKind::Compressor(c, *sidechain_bus)
            }
            EffectDesc::Limiter { ceiling_db, lookahead_ms, release_ms } => {
                FxKind::Limiter(Limiter::new(sr, *ceiling_db, *lookahead_ms, *release_ms))
            }
            EffectDesc::Delay { delay_l_sec, delay_r_sec, feedback, wet, ping_pong } => {
                let max_d = delay_l_sec.max(*delay_r_sec).max(0.1) + 0.05;
                let mut d = StereoDelay::new(sr, max_d);
                d.set_params(*delay_l_sec, *delay_r_sec, *feedback, *wet, *ping_pong);
                FxKind::Delay(d)
            }
            EffectDesc::Chorus { rate_hz, depth_ms, wet } => {
                FxKind::Chorus(Chorus::new(sr, *rate_hz, *depth_ms, *wet))
            }
            EffectDesc::Distortion { mode, drive, mix } => {
                FxKind::Distortion(Distortion::new(*mode, *drive, *mix))
            }
            EffectDesc::FdnReverb { size, rt60_sec, damping, wet } => {
                let mut r = FdnReverb::new(sr, *size, *rt60_sec);
                r.set_damping(*damping);
                r.wet = wet.clamp(0.0, 1.0);
                FxKind::FdnReverb(r)
            }
            EffectDesc::Convolution { ir, wet } => {
                let mut c0 = ConvReverb::new(ir, bs)?;
                c0.wet = wet.clamp(0.0, 1.0);
                let c1 = c0.clone();
                FxKind::Convolution(c0, c1)
            }
        };
        Some(Self { kind, scratch_l: vec![0.0; bs], scratch_r: vec![0.0; bs] })
    }

    pub fn sidechain_bus(&self) -> Option<usize> {
        match &self.kind {
            FxKind::Compressor(_, sc) => *sc,
            _ => None,
        }
    }

    pub fn process(&mut self, buf: &mut [f32], frames: usize, ch: usize, sc: Option<&[f32]>) {
        if ch == 0 || frames == 0 { return; }
        match &mut self.kind {
            FxKind::Eq(el, er) => {
                for f in 0..frames {
                    let b = f * ch;
                    buf[b] = el.process_sample(buf[b]);
                    if ch > 1 { buf[b + 1] = er.process_sample(buf[b + 1]); }
                }
            }
            FxKind::Filter(fl, fr) => {
                for f in 0..frames {
                    let b = f * ch;
                    buf[b] = sanitize(fl.process(buf[b]), 8.0);
                    if ch > 1 { buf[b + 1] = sanitize(fr.process(buf[b + 1]), 8.0); }
                }
                fl.scrub_state();
                fr.scrub_state();
            }
            FxKind::Compressor(c, _) => {
                for f in 0..frames {
                    let b = f * ch;
                    let (l, r) = (buf[b], if ch > 1 { buf[b + 1] } else { buf[b] });
                    let (sl, sr) = match sc {
                        Some(s) => (s[b], if ch > 1 { s[b + 1] } else { s[b] }),
                        None => (l, r),
                    };
                    let (ol, or) = c.process_stereo(l, r, sl, sr);
                    buf[b] = ol;
                    if ch > 1 { buf[b + 1] = or; }
                }
            }
            FxKind::Limiter(lim) => {
                for f in 0..frames {
                    let b = f * ch;
                    let r = if ch > 1 { buf[b + 1] } else { buf[b] };
                    let (ol, or) = lim.process_stereo(buf[b], r);
                    buf[b] = ol;
                    if ch > 1 { buf[b + 1] = or; }
                }
            }
            FxKind::Delay(d) => {
                for f in 0..frames {
                    let b = f * ch;
                    let r = if ch > 1 { buf[b + 1] } else { buf[b] };
                    let (ol, or) = d.process_stereo(buf[b], r);
                    buf[b] = ol;
                    if ch > 1 { buf[b + 1] = or; }
                }
            }
            FxKind::Chorus(c) => {
                for f in 0..frames {
                    let b = f * ch;
                    let r = if ch > 1 { buf[b + 1] } else { buf[b] };
                    let (ol, or) = c.process_stereo(buf[b], r);
                    buf[b] = ol;
                    if ch > 1 { buf[b + 1] = or; }
                }
            }
            FxKind::Distortion(d) => {
                for f in 0..frames {
                    let b = f * ch;
                    for c in 0..ch {
                        buf[b + c] = d.process_sample(buf[b + c]);
                    }
                }
            }
            FxKind::FdnReverb(rev) => {
                for f in 0..frames {
                    let b = f * ch;
                    let r = if ch > 1 { buf[b + 1] } else { buf[b] };
                    let (ol, or) = rev.process_stereo(buf[b], r);
                    buf[b] = ol;
                    if ch > 1 { buf[b + 1] = or; }
                }
            }
            FxKind::Convolution(cl, cr) => {
                let mut off = 0usize;
                while off < frames {
                    let take = (frames - off).min(self.scratch_l.len());
                    for i in 0..take {
                        let b = (off + i) * ch;
                        self.scratch_l[i] = buf[b];
                        self.scratch_r[i] = if ch > 1 { buf[b + 1] } else { buf[b] };
                    }
                    cl.process_block(&mut self.scratch_l[..take]);
                    cr.process_block(&mut self.scratch_r[..take]);
                    for i in 0..take {
                        let b = (off + i) * ch;
                        buf[b] = self.scratch_l[i];
                        if ch > 1 { buf[b + 1] = self.scratch_r[i]; }
                    }
                    off += take;
                }
            }
        }
    }
}

/// Slot holding one active effect plus a pending replacement crossfaded over `FX_XFADE_LEN` frames.
pub struct BusFxSlot {
    pub active: Option<Box<BusFxInstance>>,
    pending: Option<Box<BusFxInstance>>,
    pending_clear: bool,
    xfade_pos: usize,
    xfading: bool,
    pub bypassed: bool,
}

impl Default for BusFxSlot {
    fn default() -> Self {
        Self {
            active: None,
            pending: None,
            pending_clear: false,
            xfade_pos: 0,
            xfading: false,
            bypassed: false,
        }
    }
}

impl BusFxSlot {
    /// Queues a click-free swap or clear (`None`). Returns any superseded pending instance.
    pub fn queue_replace(&mut self, mut next: Option<Box<BusFxInstance>>) -> Option<Box<BusFxInstance>> {
        // A filter after a filter goes on with what it heard, so that a cutoff can glide in steps without clicks.
        if let (Some(FxKind::Filter(l, r)), Some(FxKind::Filter(next_l, next_r))) = (self.active.as_ref().map(|a| &a.kind), next.as_mut().map(|n| &mut n.kind)) {
            let (_, _, _, _, _, a, b) = l.coeffs();
            next_l.set_state(a, b);
            let (_, _, _, _, _, a, b) = r.coeffs();
            next_r.set_state(a, b);
        }
        let prev = self.pending.take();
        match next {
            Some(fx) => {
                self.pending = Some(fx);
                self.pending_clear = false;
            }
            None => {
                self.pending = None;
                self.pending_clear = true;
            }
        }
        self.xfade_pos = 0;
        self.xfading = true;
        prev
    }

    pub fn process_into(
        &mut self,
        buf: &mut [f32],
        dry_scratch: &mut [f32],
        frames: usize,
        ch: usize,
        sc: Option<&[f32]>,
    ) -> Option<Box<BusFxInstance>> {
        if self.bypassed {
            return None;
        }
        let len = frames * ch;
        if !self.xfading {
            if let Some(fx) = &mut self.active {
                fx.process(buf, frames, ch, sc);
            }
            return None;
        }
        dry_scratch[..len].copy_from_slice(&buf[..len]);
        if let Some(fx) = &mut self.active {
            fx.process(&mut dry_scratch[..len], frames, ch, sc);
        }
        if let Some(next_fx) = &mut self.pending {
            next_fx.process(buf, frames, ch, sc);
        }
        // `dry_scratch` holds old output, `buf` holds new output (or dry signal if clearing).
        for f in 0..frames {
            let t = (self.xfade_pos as f32 / FX_XFADE_LEN as f32).clamp(0.0, 1.0);
            let inv = 1.0 - t;
            let b = f * ch;
            for c in 0..ch {
                buf[b + c] = dry_scratch[b + c] * inv + buf[b + c] * t;
            }
            if self.xfade_pos < FX_XFADE_LEN {
                self.xfade_pos += 1;
            }
        }
        if self.xfade_pos >= FX_XFADE_LEN {
            self.xfading = false;
            self.xfade_pos = 0;
            let next = if self.pending_clear {
                self.pending_clear = false;
                None
            } else {
                self.pending.take()
            };
            std::mem::replace(&mut self.active, next)
        } else {
            None
        }
    }
}

/// Lock-free atomic meter storing peak and RMS levels updated per block on the audio thread.
#[derive(Clone, Default)]
pub struct BusMeter {
    peak_bits: Arc<AtomicU32>,
    rms_bits: Arc<AtomicU32>,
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
        self.peak_bits.store(peak.to_bits(), Ordering::Relaxed);
        self.rms_bits.store(rms.to_bits(), Ordering::Relaxed);
    }

    pub fn read(&self) -> (f32, f32) {
        (
            f32::from_bits(self.peak_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.rms_bits.load(Ordering::Relaxed)),
        )
    }
}
