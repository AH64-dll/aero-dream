//! Lock-free, zero-allocation audio mixer with voice pooling, virtual voices, buses, and streams.
use crate::dsp::{dot16, sanitize, Biquad, FilterKind, SincTable, SINC_HALF, SINC_TAPS};
use crate::mixer_types::{
    AudioError, AudioStream, BusDesc, Command, MixerHandle, PlayParams, Retired, SoundBuffer,
    SoundId, VoiceId, MAX_BUSES, MAX_SENDS, MAX_SOUNDS, MAX_VOICES,
};
use crate::ring::{spsc_ring, SpscConsumer, SpscProducer};
use crate::spatial::{ChannelLayout, Listener, MAX_CHANNELS};
use std::sync::Arc;

const FADE_LEN: usize = 64;
const ITD_RING: usize = 64;

struct VoiceState {
    active: bool,
    virtualized: bool,
    stopping: bool,
    fade_pos: usize,
    fade_dir: f32,
    gen: u32,
    sound: Option<SoundId>,
    stream: Option<Box<dyn AudioStream>>,
    cursor: f64,
    params: PlayParams,
    curr_gains: [f32; MAX_CHANNELS],
    target_gains: [f32; MAX_CHANNELS],
    curr_pitch: f32,
    filter: Biquad,
    last_lpf_hz: f32,
    shadow_l: f32,
    shadow_r: f32,
    itd_buf: [f32; ITD_RING],
    itd_write: usize,
    itd_l: f32,
    itd_r: f32,
}

impl VoiceState {
    fn empty() -> Self {
        Self {
            active: false, virtualized: false, stopping: false, fade_pos: 0, fade_dir: 1.0,
            gen: 0, sound: None, stream: None, cursor: 0.0, params: PlayParams::default(),
            curr_gains: [0.0; MAX_CHANNELS], target_gains: [0.0; MAX_CHANNELS], curr_pitch: 1.0,
            filter: Biquad::bypass(), last_lpf_hz: 20_000.0, shadow_l: 0.0, shadow_r: 0.0,
            itd_buf: [0.0; ITD_RING], itd_write: 0, itd_l: 0.0, itd_r: 0.0,
        }
    }
}

struct BusState {
    parent: usize,
    gain: f32,
    curr_gain: f32,
    muted: bool,
    sends: [(usize, f32); MAX_SENDS],
    send_count: usize,
    buf: Vec<f32>,
}

/// Real-time audio mixer; `render()` never allocates, locks, or waits.
pub struct Mixer {
    sample_rate: f32,
    layout: ChannelLayout,
    block_size: usize,
    max_active: usize,
    virtual_threshold: f32,
    sinc: SincTable,
    rx: SpscConsumer<Command>,
    retired_tx: SpscProducer<Retired>,
    sounds: Vec<Option<Arc<SoundBuffer>>>,
    voices: Vec<VoiceState>,
    buses: Vec<BusState>,
    listener: Listener,
    stream_scratch: Vec<f32>,
}

impl Mixer {
    /// Creates a mixer and its control handle with validated bus topology.
    pub fn new(
        sample_rate: f32,
        layout: ChannelLayout,
        max_active_voices: usize,
        block_size: usize,
        bus_descs: &[BusDesc],
    ) -> Result<(Self, MixerHandle), AudioError> {
        let sr = sample_rate.clamp(8000.0, 192_000.0);
        let blk = block_size.clamp(16, 1024);
        let active_cap = max_active_voices.clamp(1, MAX_VOICES);
        let ch = layout.channels();
        let mut buses = Vec::new();
        if bus_descs.is_empty() {
            buses.push(BusState {
                parent: usize::MAX, gain: 1.0, curr_gain: 1.0, muted: false,
                sends: [(0, 0.0); MAX_SENDS], send_count: 0, buf: vec![0.0; blk * ch],
            });
        } else {
            if bus_descs.len() > MAX_BUSES {
                return Err(AudioError::new(format!("too many buses: {}", bus_descs.len())));
            }
            for (i, d) in bus_descs.iter().enumerate() {
                if d.parent != usize::MAX && d.parent >= i {
                    return Err(AudioError::new(format!("bus {i} parent {} must precede it", d.parent)));
                }
                if d.sends.len() > MAX_SENDS {
                    return Err(AudioError::new(format!("bus {i} exceeds {MAX_SENDS} sends")));
                }
                let mut sends = [(0usize, 0.0f32); MAX_SENDS];
                for (si, &(dst, amt)) in d.sends.iter().enumerate() {
                    if dst >= bus_descs.len() || dst == i {
                        return Err(AudioError::new(format!("bus {i} invalid send target {dst}")));
                    }
                    sends[si] = (dst, amt);
                }
                buses.push(BusState {
                    parent: d.parent, gain: d.gain.max(0.0), curr_gain: d.gain.max(0.0),
                    muted: false, sends, send_count: d.sends.len(), buf: vec![0.0; blk * ch],
                });
            }
        }
        let (tx, rx) = spsc_ring(1024);
        let (retired_tx, retired_rx) = spsc_ring(256);
        let mut voices = Vec::with_capacity(active_cap);
        for _ in 0..active_cap { voices.push(VoiceState::empty()); }
        let mixer = Self {
            sample_rate: sr, layout, block_size: blk, max_active: active_cap,
            virtual_threshold: 0.0005, sinc: SincTable::default(), rx, retired_tx,
            sounds: vec![None; MAX_SOUNDS], voices, buses,
            listener: Listener::default(), stream_scratch: vec![0.0; blk],
        };
        let handle = MixerHandle {
            tx, retired_rx, slot_gens: vec![0; active_cap], next_slot: 0, next_sound: 0, sample_rate: sr,
        };
        Ok((mixer, handle))
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active && !v.virtualized).count()
    }

    /// Renders `out` (interleaved `layout.channels()` samples per frame) with zero allocation.
    pub fn render(&mut self, out: &mut [f32]) {
        let ch = self.layout.channels();
        let total = out.len() / ch;
        let mut done = 0usize;
        while done < total {
            let chunk = (total - done).min(self.block_size);
            self.drain_commands();
            self.render_block(chunk, &mut out[done * ch..(done + chunk) * ch]);
            done += chunk;
        }
    }

    fn drain_commands(&mut self) {
        while let Some(cmd) = self.rx.pop() {
            match cmd {
                Command::RegisterSound { slot, buffer } => {
                    if let Some(old) = self.sounds.get_mut(slot as usize).and_then(|s| s.take()) {
                        let _ = self.retired_tx.push(Retired::Sound(old));
                    }
                    if let Some(s) = self.sounds.get_mut(slot as usize) { *s = Some(buffer); }
                }
                Command::UnregisterSound { slot } => {
                    if let Some(old) = self.sounds.get_mut(slot as usize).and_then(|s| s.take()) {
                        let _ = self.retired_tx.push(Retired::Sound(old));
                    }
                }
                Command::Play { id, sound, params } => self.start_voice(id, Some(sound), None, params),
                Command::PlayStream { id, stream, params } => {
                    self.start_voice(id, None, Some(stream), params);
                }
                Command::Stop { id } => {
                    if let Some(v) = self.find_voice_mut(id) { v.stopping = true; v.fade_dir = -1.0; }
                }
                Command::Seek { id, frame } => {
                    if let Some(v) = self.find_voice_mut(id) {
                        v.cursor = frame as f64; v.fade_pos = 0; v.fade_dir = 1.0;
                    }
                }
                Command::SetGain { id, gain } => {
                    if let Some(v) = self.find_voice_mut(id) { v.params.gain = gain.max(0.0); }
                }
                Command::SetPitch { id, pitch } => {
                    if let Some(v) = self.find_voice_mut(id) { v.params.pitch = pitch.clamp(0.05, 8.0); }
                }
                Command::SetPan { id, pan } => {
                    if let Some(v) = self.find_voice_mut(id) { v.params.pan = pan.clamp(-1.0, 1.0); }
                }
                Command::SetSpatial { id, spatial } => {
                    if let Some(v) = self.find_voice_mut(id) { v.params.spatial = Some(spatial); }
                }
                Command::SetBusGain { bus, gain } => {
                    if let Some(b) = self.buses.get_mut(bus) { b.gain = gain.max(0.0); }
                }
                Command::SetBusMute { bus, muted } => {
                    if let Some(b) = self.buses.get_mut(bus) { b.muted = muted; }
                }
                Command::SetListener { listener } => self.listener = listener,
            }
        }
    }

    fn find_voice_mut(&mut self, id: VoiceId) -> Option<&mut VoiceState> {
        let v = self.voices.get_mut(id.slot as usize)?;
        if v.active && v.gen == id.gen { Some(v) } else { None }
    }

    fn start_voice(
        &mut self,
        id: VoiceId,
        sound: Option<SoundId>,
        stream: Option<Box<dyn AudioStream>>,
        params: PlayParams,
    ) {
        let v = &mut self.voices[(id.slot as usize) % self.max_active];
        if v.active && v.params.priority > params.priority && !v.stopping && !v.virtualized {
            if let Some(st) = stream { let _ = self.retired_tx.push(Retired::Stream(st)); }
            return;
        }
        if let Some(old_st) = v.stream.take() { let _ = self.retired_tx.push(Retired::Stream(old_st)); }
        v.active = true; v.virtualized = false; v.stopping = false;
        v.fade_pos = 0; v.fade_dir = 1.0; v.gen = id.gen;
        v.sound = sound; v.stream = stream; v.cursor = params.start_frame as f64;
        v.curr_pitch = params.pitch.clamp(0.05, 8.0);
        v.curr_gains = [0.0; MAX_CHANNELS]; v.target_gains = [0.0; MAX_CHANNELS];
        v.params = params; v.filter.reset(); v.last_lpf_hz = 20_000.0;
        v.shadow_l = 0.0; v.shadow_r = 0.0; v.itd_buf.fill(0.0);
    }

    fn render_block(&mut self, frames: usize, out: &mut [f32]) {
        let ch = self.layout.channels();
        let active_len = frames * ch;
        for b in &mut self.buses { b.buf[..active_len].fill(0.0); }
        let sr = self.sample_rate;
        let inv_f = 1.0 / frames.max(1) as f32;
        for vi in 0..self.voices.len() {
            if !self.voices[vi].active { continue; }
            let (target_gains, pitch, lpf_hz, itd_l, itd_r, sh_l, sh_r) = {
                let v = &self.voices[vi];
                if let Some(sp) = &v.params.spatial {
                    let r = self.listener.spatialize(
                        sp.position, sp.rotation, sp.velocity, &sp.curve, &sp.cone,
                        sp.spread, sp.occlusion, sp.obstruction, self.layout, sr,
                    );
                    let mut g = r.gains;
                    for c in &mut g { *c *= v.params.gain; }
                    (g, v.params.pitch * r.doppler_pitch, r.lpf_hz,
                        r.itd_samples_left, r.itd_samples_right, r.shadow_lpf_left, r.shadow_lpf_right)
                } else {
                    let pan = (v.params.pan * 0.5 + 0.5).clamp(0.0, 1.0);
                    let mut g = [0.0f32; MAX_CHANNELS];
                    g[0] = aero_math::cos(pan * aero_math::PI * 0.5) * v.params.gain;
                    if ch > 1 { g[1] = aero_math::sin(pan * aero_math::PI * 0.5) * v.params.gain; }
                    (g, v.params.pitch, 20_000.0, 0.0, 0.0, 20_000.0, 20_000.0)
                }
            };
            let max_g = target_gains.iter().copied().fold(0.0f32, f32::max);
            let v = &mut self.voices[vi];
            v.target_gains = target_gains;
            v.itd_l = itd_l;
            v.itd_r = itd_r;
            if max_g < self.virtual_threshold && !v.stopping {
                v.virtualized = true;
                if let Some(sid) = v.sound {
                    if let Some(Some(buf)) = self.sounds.get(sid.0 as usize) {
                        v.cursor += pitch as f64 * (buf.sample_rate / sr) as f64 * frames as f64;
                        let len = buf.loop_end.saturating_sub(buf.loop_start) as f64;
                        if v.params.looping && len > 0.0 {
                            v.cursor = buf.loop_start as f64
                                + (v.cursor - buf.loop_start as f64).rem_euclid(len);
                        } else if v.cursor >= buf.frames() as f64 {
                            v.active = false;
                        }
                    }
                }
                continue;
            }
            v.virtualized = false;
            let use_lpf = lpf_hz < 19_500.0;
            if use_lpf && (lpf_hz - v.last_lpf_hz).abs() > 2.0 {
                v.filter.configure(FilterKind::LowPass, sr, lpf_hz, 0.707, 0.0);
                v.last_lpf_hz = lpf_hz;
            }
            let bus_idx = v.params.bus.min(self.buses.len() - 1);
            let bus_buf = &mut self.buses[bus_idx].buf[..active_len];
            let sh_a_l = (aero_math::TAU * sh_l / sr).clamp(0.02, 1.0);
            let sh_a_r = (aero_math::TAU * sh_r / sr).clamp(0.02, 1.0);
            let mut dg = [0.0f32; MAX_CHANNELS];
            for c in 0..ch { dg[c] = (v.target_gains[c] - v.curr_gains[c]) * inv_f; }
            if let Some(mut st) = v.stream.take() {
                let n = st.pull(&mut self.stream_scratch[..frames]).min(frames);
                for f in 0..n {
                    let s = sanitize(self.stream_scratch[f], 4.0);
                    let fade = step_fade(v);
                    let x = if use_lpf { v.filter.process(s) } else { s } * fade;
                    mix_sample(v, bus_buf, f, ch, x, &dg, sh_a_l, sh_a_r);
                }
                v.filter.scrub_state();
                if n == 0 && !v.params.looping {
                    let _ = self.retired_tx.push(Retired::Stream(st));
                    v.active = false;
                } else {
                    v.stream = Some(st);
                }
            } else if let Some(sid) = v.sound {
                if let Some(Some(buf)) = self.sounds.get(sid.0 as usize) {
                    let step = (pitch * (buf.sample_rate / sr)).max(0.01);
                    let band = self.sinc.band_for_step(step);
                    let (ls, le) = if v.params.looping && buf.loop_end > buf.loop_start {
                        (buf.loop_start, buf.loop_end)
                    } else { (0, buf.frames()) };
                    let steady = !v.stopping && v.fade_dir > 0.0 && v.fade_pos >= FADE_LEN;
                    let end_cursor = v.cursor + step as f64 * frames as f64;
                    let safe_start = ls + SINC_HALF;
                    let safe_end = le.saturating_sub(SINC_HALF + 1);
                    // Tight branchless stereo interior loop handles the vast majority of frames.
                    if ch == 2 && buf.channels == 1 && steady && v.cursor >= safe_start as f64
                        && end_cursor < safe_end as f64 && le <= buf.samples.len()
                    {
                        render_interior_stereo(
                            v, &buf.samples[..le], self.sinc.band_slice(band),
                            &mut bus_buf[..frames * 2], frames, step, dg[0], dg[1],
                            sh_a_l, sh_a_r, use_lpf,
                        );
                    } else {
                        for f in 0..frames {
                            if !v.params.looping && v.cursor >= buf.frames() as f64 {
                                v.active = false;
                                break;
                            }
                            let raw = if buf.channels == 1 {
                                self.sinc.sample_mono(&buf.samples, v.cursor, band, v.params.looping, ls, le)
                            } else {
                                let idx = (v.cursor.floor() as usize).min(buf.frames().saturating_sub(1));
                                buf.samples[idx * buf.channels]
                            };
                            v.cursor += step as f64;
                            if v.params.looping && le > ls && v.cursor >= le as f64 {
                                v.cursor -= (le - ls) as f64;
                            }
                            let fade = step_fade(v);
                            let x = (if use_lpf { v.filter.process(raw) } else { raw }) * fade;
                            mix_sample(v, bus_buf, f, ch, x, &dg, sh_a_l, sh_a_r);
                            if v.stopping && v.fade_pos == 0 {
                                v.active = false;
                                break;
                            }
                        }
                    }
                    v.filter.scrub_state();
                } else { v.active = false; }
            }
        }
        // Sum buses in reverse topological order with zero heap allocation.
        for bi in (1..self.buses.len()).rev() {
            let gain = if self.buses[bi].muted { 0.0 } else { self.buses[bi].gain };
            let parent = self.buses[bi].parent;
            let (sends, send_count) = (self.buses[bi].sends, self.buses[bi].send_count);
            let src = std::mem::take(&mut self.buses[bi].buf);
            if gain > 0.0 {
                if parent < self.buses.len() {
                    let dst = &mut self.buses[parent].buf[..active_len];
                    for i in 0..active_len { dst[i] += src[i] * gain; }
                }
                for &(target, amount) in &sends[..send_count] {
                    if target < self.buses.len() {
                        let dst = &mut self.buses[target].buf[..active_len];
                        let s = gain * amount;
                        for i in 0..active_len { dst[i] += src[i] * s; }
                    }
                }
            }
            self.buses[bi].buf = src;
        }
        let m_gain = if self.buses[0].muted { 0.0 } else { self.buses[0].gain };
        let dg = (m_gain - self.buses[0].curr_gain) * inv_f;
        let mut curr = self.buses[0].curr_gain;
        {
            let master = &self.buses[0].buf[..active_len];
            for f in 0..frames {
                curr += dg;
                for c in 0..ch {
                    out[f * ch + c] = sanitize(master[f * ch + c] * curr, 4.0);
                }
            }
        }
        self.buses[0].curr_gain = curr;
    }
}

#[allow(clippy::too_many_arguments)]
fn render_interior_stereo(
    v: &mut VoiceState,
    src: &[f32],
    band_raw: &[[f32; SINC_TAPS]],
    bus_s: &mut [f32],
    frames: usize,
    step: f32,
    dgl: f32,
    dgr: f32,
    sh_a_l: f32,
    sh_a_r: f32,
    use_lpf: bool,
) {
    let band = &band_raw[..256];
    let mut cur_fx: u64 = (v.cursor * 4_294_967_296.0) as u64;
    let step_fx: u64 = (step as f64 * 4_294_967_296.0) as u64;
    let (mut gl, mut gr) = (v.curr_gains[0], v.curr_gains[1]);
    let (mut sl, mut sr_s) = (v.shadow_l, v.shadow_r);
    let mut iw = v.itd_write;
    let (b0, b1, b2, a1, a2, mut z1, mut z2) = v.filter.coeffs();
    let itd_left = v.itd_l >= v.itd_r;
    let d_raw = (if itd_left { v.itd_l } else { v.itd_r }).clamp(0.0, (ITD_RING - 2) as f32);
    let di = d_raw.floor() as usize;
    let frac = d_raw - di as f32;
    let itd_buf = &mut v.itd_buf;
    for f in 0..frames {
        let idx = (cur_fx >> 32) as usize;
        let phase = ((cur_fx >> 24) & 255) as usize;
        cur_fx = cur_fx.wrapping_add(step_fx);
        let s0 = idx - (SINC_HALF - 1);
        let raw = dot16(&src[s0..s0 + SINC_TAPS], &band[phase]);
        let x = if use_lpf {
            let y = b0 * raw + z1;
            z1 = b1 * raw - a1 * y + z2;
            z2 = b2 * raw - a2 * y;
            y
        } else {
            raw
        };
        itd_buf[iw] = x;
        let i0 = iw.wrapping_sub(di) & (ITD_RING - 1);
        let i1 = i0.wrapping_sub(1) & (ITD_RING - 1);
        let delayed = itd_buf[i0] + (itd_buf[i1] - itd_buf[i0]) * frac;
        iw = (iw + 1) & (ITD_RING - 1);
        let (dl, dr) = if itd_left { (delayed, x) } else { (x, delayed) };
        sl += (dl - sl) * sh_a_l;
        sr_s += (dr - sr_s) * sh_a_r;
        gl += dgl;
        gr += dgr;
        bus_s[f * 2] += sl * gl;
        bus_s[f * 2 + 1] += sr_s * gr;
    }
    v.filter.set_state(z1, z2);
    v.cursor = cur_fx as f64 * (1.0 / 4_294_967_296.0);
    v.curr_gains[0] = gl;
    v.curr_gains[1] = gr;
    v.shadow_l = sl;
    v.shadow_r = sr_s;
    v.itd_write = iw;
}

#[inline(always)]
fn step_fade(v: &mut VoiceState) -> f32 {
    if v.fade_dir > 0.0 {
        if v.fade_pos < FADE_LEN { v.fade_pos += 1; v.fade_pos as f32 / FADE_LEN as f32 } else { 1.0 }
    } else if v.fade_pos > 0 {
        v.fade_pos -= 1; v.fade_pos as f32 / FADE_LEN as f32
    } else { 0.0 }
}

#[inline(always)]
fn mix_sample(
    v: &mut VoiceState,
    bus: &mut [f32],
    frame: usize,
    ch: usize,
    x: f32,
    dg: &[f32; MAX_CHANNELS],
    sh_a_l: f32,
    sh_a_r: f32,
) {
    v.itd_buf[v.itd_write] = x;
    let dl = read_delay(&v.itd_buf, v.itd_write, v.itd_l);
    let dr = read_delay(&v.itd_buf, v.itd_write, v.itd_r);
    v.itd_write = (v.itd_write + 1) & (ITD_RING - 1);
    v.shadow_l += (dl - v.shadow_l) * sh_a_l;
    v.shadow_r += (dr - v.shadow_r) * sh_a_r;
    for c in 0..ch {
        v.curr_gains[c] += dg[c];
        let s = if c == 0 { v.shadow_l } else if c == 1 { v.shadow_r } else { x };
        bus[frame * ch + c] += s * v.curr_gains[c];
    }
}

#[inline(always)]
fn read_delay(buf: &[f32; ITD_RING], write: usize, delay: f32) -> f32 {
    let d = delay.clamp(0.0, (ITD_RING - 2) as f32);
    let di = d.floor() as usize;
    let frac = d - di as f32;
    let i0 = write.wrapping_sub(di) & (ITD_RING - 1);
    let i1 = i0.wrapping_sub(1) & (ITD_RING - 1);
    buf[i0] + (buf[i1] - buf[i0]) * frac
}
