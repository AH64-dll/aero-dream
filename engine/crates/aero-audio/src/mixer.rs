//! Lock-free, zero-allocation audio mixer with bus FX, master limiter, meters, HRTF, and music.
use crate::bus_fx::{BusFxInstance, BusFxSlot, BusMeter, EffectDesc, MAX_FX_PER_BUS};
use crate::dsp::{sanitize, FilterKind, SincTable};
use crate::mixer_types::{
    AudioError, AudioStream, BusDesc, Command, MixerHandle, PlayParams, Retired, SoundBuffer,
    SoundId, VoiceId, MAX_BUSES, MAX_SENDS, MAX_SOUNDS, MAX_VOICES,
};
use crate::mixer_voice::{
    mix_hrtf_sample, mix_sample, render_interior_stereo, sample_multich_sinc, step_fade,
    VoiceState, FADE_LEN,
};
use crate::music::MusicDirector;
use crate::ring::{spsc_ring, SpscConsumer, SpscProducer};
use crate::spatial::{ChannelLayout, Listener, SphericalHrtf, MAX_CHANNELS};
use aero_math::{asin, atan2, Vec3};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

/// Places for voices that fade out because another took theirs, and how many samples that takes: 5 ms.
const LEAVING: usize = 16;
const LEAVE_LEN: usize = 240;

struct BusState {
    parent: usize,
    gain: f32,
    curr_gain: f32,
    muted: bool,
    sends: [(usize, f32); MAX_SENDS],
    send_count: usize,
    buf: Vec<f32>,
    fx: Vec<BusFxSlot>,
    meter: BusMeter,
}

/// Real-time audio mixer; `render()` never allocates, locks, or waits.
pub struct Mixer {
    sample_rate: f32,
    layout: ChannelLayout,
    block_size: usize,
    max_active: usize,
    virtual_threshold: f32,
    sinc: SincTable,
    hrtf: SphericalHrtf,
    rx: SpscConsumer<Command>,
    retired_tx: SpscProducer<Retired>,
    sounds: Vec<Option<Arc<SoundBuffer>>>,
    voices: Vec<VoiceState>,
    voice_cursors: Arc<[AtomicU64]>,
    voice_gens: Arc<[AtomicU32]>,
    voice_begun: Arc<[AtomicU32]>,
    voice_loud: Arc<[AtomicU32]>,
    buses: Vec<BusState>,
    music: Option<(usize, Box<MusicDirector>)>,
    listener: Listener,
    held: u32,
    stream_scratch: Vec<f32>,
    fx_dry_scratch: Vec<f32>,
    sc_scratch: Vec<f32>,
}

impl Mixer {
    /// Creates a mixer and its handle. Master bus (0) installs a protective limiter by default.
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
        let mut meters = Vec::new();
        if bus_descs.is_empty() {
            let meter = BusMeter::default();
            meters.push(meter.clone());
            buses.push(make_bus(usize::MAX, 1.0, [(0, 0.0); MAX_SENDS], 0, blk * ch, meter));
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
                let meter = BusMeter::default();
                meters.push(meter.clone());
                buses.push(make_bus(d.parent, d.gain.max(0.0), sends, d.sends.len(), blk * ch, meter));
            }
        }
        // Protect the master bus against clipping by default (replaceable or clearable live).
        let lim = EffectDesc::Limiter { ceiling_db: -0.5, lookahead_ms: 2.0, release_ms: 40.0 };
        if let Some(inst) = BusFxInstance::build(&lim, sr, blk) {
            buses[0].fx[0].active = Some(Box::new(inst));
        }
        let (tx, rx) = spsc_ring(1024);
        let (retired_tx, retired_rx) = spsc_ring(256);
        let mut voices = Vec::with_capacity(active_cap + LEAVING);
        let mut vc = Vec::with_capacity(active_cap);
        let mut vg = Vec::with_capacity(active_cap);
        // Behind the places that have an id, a few where a voice fades out that lost its own.
        voices.extend((0..active_cap + LEAVING).map(|_| VoiceState::empty()));
        for _ in 0..active_cap {
            vc.push(AtomicU64::new(0));
            vg.push(AtomicU32::new(0));
        }
        let voice_cursors: Arc<[AtomicU64]> = vc.into();
        let voice_gens: Arc<[AtomicU32]> = vg.into();
        let zeros = || -> Arc<[AtomicU32]> { (0..active_cap).map(|_| AtomicU32::new(0)).collect() };
        let (voice_begun, voice_loud) = (zeros(), zeros());
        let mixer = Self {
            sample_rate: sr, layout, block_size: blk, max_active: active_cap,
            virtual_threshold: 0.0005, sinc: SincTable::default(),
            hrtf: SphericalHrtf::new(32, sr), rx, retired_tx,
            sounds: vec![None; MAX_SOUNDS], voices,
            voice_cursors: Arc::clone(&voice_cursors), voice_gens: Arc::clone(&voice_gens),
            voice_begun: Arc::clone(&voice_begun), voice_loud: Arc::clone(&voice_loud),
            buses, music: None,
            listener: Listener::default(), held: 0, stream_scratch: vec![0.0; blk],
            fx_dry_scratch: vec![0.0; blk * ch], sc_scratch: vec![0.0; blk * ch],
        };
        let handle = MixerHandle {
            tx, retired_rx, meters, voice_cursors, voice_gens, block_size: blk,
            slot_gens: vec![0; active_cap], next_slot: 0, next_sound: 0, sample_rate: sr,
            voice_begun, voice_loud, asked: vec![(0, 0.0); active_cap], listener: Listener::default(),
            free_sounds: Default::default(), stolen: 0, dropped: 0,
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
                Command::SetHrtf { id, hrtf } => {
                    if let Some(v) = self.find_voice_mut(id) { v.params.hrtf = hrtf; }
                }
                Command::SetBusGain { bus, gain } => {
                    if let Some(b) = self.buses.get_mut(bus) { b.gain = gain.max(0.0); }
                }
                Command::SetBusMute { bus, muted } => {
                    if let Some(b) = self.buses.get_mut(bus) { b.muted = muted; }
                }
                Command::HoldBuses { held } => self.held = held,
                Command::SetBusEffect { bus, slot, effect } => {
                    if let Some(s) = self.buses.get_mut(bus).and_then(|b| b.fx.get_mut(slot)) {
                        if let Some(old) = s.queue_replace(Some(effect)) {
                            let _ = self.retired_tx.push(Retired::Effect(old));
                        }
                    } else {
                        let _ = self.retired_tx.push(Retired::Effect(effect));
                    }
                }
                Command::ClearBusEffect { bus, slot } => {
                    if let Some(s) = self.buses.get_mut(bus).and_then(|b| b.fx.get_mut(slot)) {
                        if let Some(old) = s.queue_replace(None) {
                            let _ = self.retired_tx.push(Retired::Effect(old));
                        }
                    }
                }
                Command::SetBusEffectBypass { bus, slot, bypassed } => {
                    if let Some(s) = self.buses.get_mut(bus).and_then(|b| b.fx.get_mut(slot)) {
                        s.bypassed = bypassed;
                    }
                }
                Command::AttachMusic { bus, music } => {
                    if let Some((_, old)) = self.music.take() {
                        let _ = self.retired_tx.push(Retired::Music(old));
                    }
                    self.music = Some((bus.min(self.buses.len() - 1), music));
                }
                Command::MusicQueueCue { cue, quantize, fade_sec } => {
                    if let Some((_, m)) = &mut self.music { m.queue_cue(cue, quantize, fade_sec); }
                }
                Command::MusicIntensity(val) => {
                    if let Some((_, m)) = &mut self.music { m.intensity = val.clamp(0.0, 1.0); }
                }
                Command::MusicQueueStinger { buffer, quantize, duck_gain } => {
                    if let Some((_, m)) = &mut self.music {
                        m.queue_stinger(buffer, quantize, duck_gain);
                    } else {
                        let _ = self.retired_tx.push(Retired::Sound(buffer));
                    }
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
        &mut self, id: VoiceId, sound: Option<SoundId>,
        stream: Option<Box<dyn AudioStream>>, params: PlayParams,
    ) {
        let slot = (id.slot as usize) % self.max_active;
        // The handle chose this place. Whoever still sounds here leaves it slowly enough to make no click.
        if self.voices[slot].active && !self.voices[slot].virtualized {
            let (places, leaving) = self.voices.split_at_mut(self.max_active);
            if let Some(to) = leaving.iter_mut().find(|v| !v.active) {
                std::mem::swap(&mut places[slot], to);
                if !to.stopping {
                    to.fade_pos = to.fade_pos * LEAVE_LEN / to.fade_len;
                    to.fade_len = LEAVE_LEN;
                }
                to.stopping = true;
                to.fade_dir = -1.0;
                // Nobody's any more.
                to.gen = 0;
            }
        }
        self.voice_gens[slot].store(id.gen, Ordering::Release);
        self.voice_begun[slot].store(id.gen, Ordering::Release);
        let v = &mut self.voices[slot];
        if let Some(old_st) = v.stream.take() { let _ = self.retired_tx.push(Retired::Stream(old_st)); }
        v.active = true; v.virtualized = false; v.stopping = false;
        v.fade_pos = 0; v.fade_len = FADE_LEN; v.fade_dir = 1.0; v.gen = id.gen;
        v.sound = sound; v.stream = stream; v.cursor = params.start_frame as f64;
        v.curr_pitch = params.pitch.clamp(0.05, 8.0);
        v.curr_gains = [0.0; MAX_CHANNELS]; v.target_gains = [0.0; MAX_CHANNELS];
        v.params = params; v.filter.reset(); v.last_lpf_hz = 20_000.0;
        v.shadow_l = 0.0; v.shadow_r = 0.0; v.itd_buf.fill(0.0);
        v.hrtf_hist.fill(0.0); v.hrtf_pos = 0;
        v.last_hrtf_az = 999.0; v.last_hrtf_el = 999.0;
    }

    fn render_block(&mut self, frames: usize, out: &mut [f32]) {
        let ch = self.layout.channels();
        let active_len = frames * ch;
        for b in &mut self.buses { b.buf[..active_len].fill(0.0); }
        let sr = self.sample_rate;
        let inv_f = 1.0 / frames.max(1) as f32;

        // Render attached interactive music director into its target bus.
        if let Some((bus_idx, music)) = &mut self.music {
            let bi = (*bus_idx).min(self.buses.len() - 1);
            if ch == 2 {
                music.render_stereo(&mut self.buses[bi].buf[..active_len]);
            } else {
                let mut tmp_pos = 0;
                while tmp_pos < frames {
                    let take = (frames - tmp_pos).min(self.fx_dry_scratch.len() / 2);
                    let st = &mut self.fx_dry_scratch[..take * 2];
                    st.fill(0.0);
                    music.render_stereo(st);
                    for f in 0..take {
                        self.buses[bi].buf[(tmp_pos + f) * ch] += st[f * 2];
                        self.buses[bi].buf[(tmp_pos + f) * ch + 1] += st[f * 2 + 1];
                    }
                    tmp_pos += take;
                }
            }
        }

        for vi in 0..self.voices.len() {
            let is_place = vi < self.max_active;
            if !self.voices[vi].active {
                if is_place { self.voice_gens[vi].store(0, Ordering::Release); }
                continue;
            }
            if is_place {
                self.voice_cursors[vi].store(self.voices[vi].cursor.max(0.0) as u64, Ordering::Relaxed);
                self.voice_gens[vi].store(self.voices[vi].gen, Ordering::Release);
            }
            let (target_gains, pitch, lpf_hz, itd_l, itd_r, sh_l, sh_r, az, el, is_hrtf) = {
                let v = &self.voices[vi];
                if let Some(sp) = &v.params.spatial {
                    let r = self.listener.spatialize(
                        sp.position, sp.rotation, sp.velocity, &sp.curve, &sp.cone,
                        sp.spread, sp.occlusion, sp.obstruction, self.layout, sr,
                    );
                    let mut g = r.gains;
                    for c in &mut g { *c *= v.params.gain; }
                    let d = (sp.position - self.listener.transform.position).normalize_or(-Vec3::Z);
                    let ld = self.listener.transform.rotation.conjugate() * d;
                    (g, v.params.pitch * r.doppler_pitch, r.lpf_hz, r.itd_samples_left,
                        r.itd_samples_right, r.shadow_lpf_left, r.shadow_lpf_right,
                        atan2(ld.x, -ld.z), asin(ld.y.clamp(-1.0, 1.0)), v.params.hrtf)
                } else {
                    let pan = (v.params.pan * 0.5 + 0.5).clamp(0.0, 1.0);
                    let mut g = [0.0f32; MAX_CHANNELS];
                    g[0] = aero_math::cos(pan * aero_math::PI * 0.5) * v.params.gain;
                    if ch > 1 { g[1] = aero_math::sin(pan * aero_math::PI * 0.5) * v.params.gain; }
                    (g, v.params.pitch, 20_000.0, 0.0, 0.0, 20_000.0, 20_000.0, 0.0, 0.0, false)
                }
            };
            let is_held = self.held >> self.voices[vi].params.bus.min(self.buses.len() - 1) & 1 != 0;
            let target_gains = if is_held { [0.0; MAX_CHANNELS] } else { target_gains };
            let max_g = target_gains.iter().copied().fold(0.0f32, f32::max);
            if is_place { self.voice_loud[vi].store(max_g.to_bits(), Ordering::Relaxed); }
            let v = &mut self.voices[vi];
            let max_curr_g = v.curr_gains.iter().copied().fold(0.0f32, f32::max);
            v.target_gains = target_gains; v.itd_l = itd_l; v.itd_r = itd_r;
            // One block fades out, and then time stands still for it.
            if is_held && max_curr_g <= 1e-6 {
                v.active &= !v.stopping;
                continue;
            }
            // Ramp down to silence before virtualizing so setting gain to 0 never clicks.
            if max_g < self.virtual_threshold && max_curr_g < self.virtual_threshold && !v.stopping && !is_held {
                v.virtualized = true;
                if let Some(sid) = v.sound {
                    if let Some(Some(buf)) = self.sounds.get(sid.0 as usize) {
                        v.cursor += pitch as f64 * (buf.sample_rate / sr) as f64 * frames as f64;
                        let len = buf.loop_end.saturating_sub(buf.loop_start) as f64;
                        if v.params.looping && len > 0.0 {
                            v.cursor = buf.loop_start as f64
                                + (v.cursor - buf.loop_start as f64).rem_euclid(len);
                        } else if v.cursor >= buf.frames() as f64 { v.active = false; }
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
                    let x = if use_lpf { v.filter.process(s) } else { s } * step_fade(v);
                    if is_hrtf {
                        mix_hrtf_sample(
                            v, &self.hrtf, az, el, self.listener.head_radius, bus_buf, f, ch, x, &dg,
                        );
                    } else {
                        mix_sample(v, bus_buf, f, ch, x, &dg, sh_a_l, sh_a_r);
                    }
                }
                v.filter.scrub_state();
                if n == 0 && !v.params.looping {
                    let _ = self.retired_tx.push(Retired::Stream(st));
                    v.active = false;
                } else { v.stream = Some(st); }
            } else if let Some(sid) = v.sound {
                if let Some(Some(buf)) = self.sounds.get(sid.0 as usize) {
                    let step = (pitch * (buf.sample_rate / sr)).max(0.01);
                    let band = self.sinc.band_for_step(step);
                    let (ls, le) = if v.params.looping && buf.loop_end > buf.loop_start {
                        (buf.loop_start, buf.loop_end)
                    } else { (0, buf.frames()) };
                    let steady = !v.stopping && v.fade_dir > 0.0 && v.fade_pos >= FADE_LEN;
                    let end_cur = v.cursor + step as f64 * frames as f64;
                    if ch == 2 && buf.channels == 1 && steady && !is_hrtf
                        && v.cursor >= (ls + 8) as f64 && end_cur < le.saturating_sub(9) as f64
                        && le <= buf.samples.len()
                    {
                        render_interior_stereo(
                            v, &buf.samples[..le], self.sinc.band_slice(band),
                            &mut bus_buf[..frames * 2], frames, step, dg[0], dg[1],
                            sh_a_l, sh_a_r, use_lpf,
                        );
                    } else if buf.channels > 1 {
                        let mut ch_vals = [0.0f32; MAX_CHANNELS];
                        let gain_to = if is_held { 0.0 } else { v.params.gain };
                        let (mut gain_s, step_g) = (v.curr_gains[0], (gain_to - v.curr_gains[0]) * inv_f);
                        let sc = buf.channels.clamp(1, MAX_CHANNELS);
                        for f in 0..frames {
                            if !v.params.looping && v.cursor >= buf.frames() as f64 {
                                v.active = false; break;
                            }
                            sample_multich_sinc(
                                &self.sinc, buf, v.cursor, band, v.params.looping, ls, le, &mut ch_vals,
                            );
                            v.cursor += step as f64;
                            if v.params.looping && le > ls && v.cursor >= le as f64 {
                                v.cursor -= (le - ls) as f64;
                            }
                            gain_s += step_g;
                            let fade = step_fade(v) * gain_s;
                            for c in 0..ch {
                                let s = if c < sc { ch_vals[c] } else { ch_vals[c % sc] };
                                bus_buf[f * ch + c] += sanitize(s * fade, 4.0);
                            }
                            if v.stopping && v.fade_pos == 0 { v.active = false; break; }
                        }
                        v.curr_gains = [gain_to; MAX_CHANNELS];
                    } else {
                        for f in 0..frames {
                            if !v.params.looping && v.cursor >= buf.frames() as f64 {
                                v.active = false; break;
                            }
                            let raw = self.sinc.sample_mono(
                                &buf.samples, v.cursor, band, v.params.looping, ls, le,
                            );
                            v.cursor += step as f64;
                            if v.params.looping && le > ls && v.cursor >= le as f64 {
                                v.cursor -= (le - ls) as f64;
                            }
                            let x = (if use_lpf { v.filter.process(raw) } else { raw }) * step_fade(v);
                            if is_hrtf {
                                mix_hrtf_sample(
                                    v, &self.hrtf, az, el, self.listener.head_radius,
                                    bus_buf, f, ch, x, &dg,
                                );
                            } else {
                                mix_sample(v, bus_buf, f, ch, x, &dg, sh_a_l, sh_a_r);
                            }
                            if v.stopping && v.fade_pos == 0 { v.active = false; break; }
                        }
                    }
                    v.filter.scrub_state();
                } else { v.active = false; }
            }
        }

        // Process bus FX, update meters, and route children -> parents/sends in reverse order.
        for bi in (0..self.buses.len()).rev() {
            for si in 0..MAX_FX_PER_BUS {
                let sc_bus = self.buses[bi].fx[si].active.as_ref().and_then(|fx| fx.sidechain_bus());
                let sc_slice = if let Some(sc_i) = sc_bus {
                    if sc_i < self.buses.len() && sc_i != bi {
                        self.sc_scratch[..active_len].copy_from_slice(&self.buses[sc_i].buf[..active_len]);
                        Some(&self.sc_scratch[..active_len])
                    } else { None }
                } else { None };
                let b = &mut self.buses[bi];
                if let Some(old) = b.fx[si].process_into(
                    &mut b.buf[..active_len], &mut self.fx_dry_scratch[..active_len],
                    frames, ch, sc_slice,
                ) {
                    let _ = self.retired_tx.push(Retired::Effect(old));
                }
            }
            self.buses[bi].meter.update(&self.buses[bi].buf[..active_len]);
            if bi == 0 { continue; }
            // Slowly enough that a slider makes no noise.
            let (from, to) = (self.buses[bi].curr_gain, if self.buses[bi].muted { 0.0 } else { self.buses[bi].gain });
            self.buses[bi].curr_gain = to;
            let step = (to - from) * inv_f;
            let parent = self.buses[bi].parent;
            let (sends, send_count) = (self.buses[bi].sends, self.buses[bi].send_count);
            let src = std::mem::take(&mut self.buses[bi].buf);
            if from > 0.0 || to > 0.0 {
                if parent < self.buses.len() {
                    let dst = &mut self.buses[parent].buf[..active_len];
                    for i in 0..active_len { dst[i] += src[i] * (from + step * (i / ch + 1) as f32); }
                }
                for &(target, amount) in &sends[..send_count] {
                    if target < self.buses.len() {
                        let dst = &mut self.buses[target].buf[..active_len];
                        for i in 0..active_len { dst[i] += src[i] * (from + step * (i / ch + 1) as f32) * amount; }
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

fn make_bus(
    parent: usize, gain: f32, sends: [(usize, f32); MAX_SENDS],
    send_count: usize, buf_len: usize, meter: BusMeter,
) -> BusState {
    let mut fx = Vec::with_capacity(MAX_FX_PER_BUS);
    for _ in 0..MAX_FX_PER_BUS { fx.push(BusFxSlot::default()); }
    BusState {
        parent, gain, curr_gain: gain, muted: false, sends, send_count,
        buf: vec![0.0; buf_len], fx, meter,
    }
}
