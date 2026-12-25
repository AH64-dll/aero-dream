//! Interactive music director: beat/bar clock, quantized cue transitions, intensity layers, stingers.
use crate::dsp::sanitize;
use crate::mixer_types::SoundBuffer;
use std::sync::Arc;

/// Musical quantization boundary for cue switches and stingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantize {
    Immediate,
    Beat,
    Bar,
}

/// Sample-accurate musical clock.
#[derive(Clone, Copy, Debug)]
pub struct MusicClock {
    pub sample_rate: f32,
    pub bpm: f32,
    pub beats_per_bar: u32,
    pub current_sample: u64,
}

impl MusicClock {
    pub fn new(sample_rate: f32, bpm: f32, beats_per_bar: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            bpm: bpm.clamp(20.0, 300.0),
            beats_per_bar: beats_per_bar.max(1),
            current_sample: 0,
        }
    }

    pub fn samples_per_beat(&self) -> f64 {
        (self.sample_rate as f64) * 60.0 / (self.bpm.max(1.0) as f64)
    }

    pub fn beat(&self) -> f64 {
        self.current_sample as f64 / self.samples_per_beat()
    }

    pub fn bar(&self) -> f64 {
        self.beat() / self.beats_per_bar as f64
    }

    /// Returns the next sample strictly ahead on `quantize` (except `Immediate`).
    pub fn next_quantized_sample(&self, sample: u64, quantize: Quantize) -> u64 {
        match quantize {
            Quantize::Immediate => sample,
            Quantize::Beat => {
                let spb = self.samples_per_beat();
                let next_beat = (sample as f64 / spb).floor() + 1.0;
                (next_beat * spb).round() as u64
            }
            Quantize::Bar => {
                let spbar = self.samples_per_beat() * self.beats_per_bar as f64;
                let next_bar = (sample as f64 / spbar).floor() + 1.0;
                (next_bar * spbar).round() as u64
            }
        }
    }
}

/// One looping stem inside a `MusicCue`, active over an intensity range `[min, max]`.
#[derive(Clone, Debug)]
pub struct MusicLayer {
    pub buffer: Arc<SoundBuffer>,
    pub min_intensity: f32,
    pub max_intensity: f32,
    pub gain: f32,
    pub fade_width: f32,
}

impl MusicLayer {
    pub fn new(buffer: Arc<SoundBuffer>, min_intensity: f32, max_intensity: f32) -> Self {
        Self {
            buffer,
            min_intensity: min_intensity.clamp(0.0, 1.0),
            max_intensity: max_intensity.clamp(0.0, 1.0),
            gain: 1.0,
            fade_width: 0.15,
        }
    }

    pub fn weight(&self, intensity: f32) -> f32 {
        let i = intensity.clamp(0.0, 1.0);
        if i >= self.min_intensity && i <= self.max_intensity {
            return self.gain;
        }
        let w = self.fade_width.max(1e-4);
        if i < self.min_intensity {
            (1.0 - (self.min_intensity - i) / w).clamp(0.0, 1.0) * self.gain
        } else {
            (1.0 - (i - self.max_intensity) / w).clamp(0.0, 1.0) * self.gain
        }
    }
}

/// Set of vertically layered stems sharing one timeline.
#[derive(Clone, Debug, Default)]
pub struct MusicCue {
    pub layers: Vec<MusicLayer>,
}

struct PendingCue {
    cue: usize,
    start_sample: u64,
    fade_samples: u64,
}

struct ActiveStinger {
    buffer: Arc<SoundBuffer>,
    start_sample: u64,
    cursor: usize,
    duck_gain: f32,
}

/// Interactive music playback engine rendering directly into a mixer bus.
pub struct MusicDirector {
    pub clock: MusicClock,
    pub intensity: f32,
    cues: Vec<MusicCue>,
    active_cue: Option<usize>,
    active_cursor: u64,
    outgoing_cue: Option<usize>,
    outgoing_cursor: u64,
    fade_pos: u64,
    fade_len: u64,
    pending_cue: Option<PendingCue>,
    stingers: Vec<ActiveStinger>,
    retired_stingers: Vec<Arc<SoundBuffer>>,
}

impl MusicDirector {
    pub fn new(sample_rate: f32, bpm: f32, beats_per_bar: u32) -> Self {
        Self {
            clock: MusicClock::new(sample_rate, bpm, beats_per_bar),
            intensity: 0.5,
            cues: Vec::new(),
            active_cue: None,
            active_cursor: 0,
            outgoing_cue: None,
            outgoing_cursor: 0,
            fade_pos: 0,
            fade_len: 0,
            pending_cue: None,
            stingers: Vec::new(),
            retired_stingers: Vec::new(),
        }
    }

    pub fn add_cue(&mut self, cue: MusicCue) -> usize {
        let id = self.cues.len();
        self.cues.push(cue);
        id
    }

    pub fn active_cue(&self) -> Option<usize> {
        self.active_cue
    }

    pub fn cursor_sample(&self) -> u64 {
        self.active_cursor
    }

    pub fn restore_state(
        &mut self, cue: Option<usize>, active_cursor: u64, clock_sample: u64, intensity: f32,
    ) {
        self.active_cue = cue.filter(|&c| c < self.cues.len());
        self.active_cursor = active_cursor;
        self.clock.current_sample = clock_sample;
        self.intensity = intensity.clamp(0.0, 1.0);
        self.outgoing_cue = None;
        self.pending_cue = None;
        self.fade_len = 0;
        self.fade_pos = 0;
    }

    pub fn queue_cue(&mut self, cue: usize, quantize: Quantize, fade_sec: f32) {
        if cue >= self.cues.len() { return; }
        let start = self.clock.next_quantized_sample(self.clock.current_sample, quantize);
        let fade_samples = (fade_sec.max(0.0) * self.clock.sample_rate).round() as u64;
        if quantize == Quantize::Immediate && start <= self.clock.current_sample {
            self.switch_to(cue, fade_samples);
            self.pending_cue = None;
        } else {
            self.pending_cue = Some(PendingCue { cue, start_sample: start, fade_samples });
        }
    }

    pub fn queue_stinger(&mut self, buffer: Arc<SoundBuffer>, quantize: Quantize, duck_gain: f32) {
        let start = self.clock.next_quantized_sample(self.clock.current_sample, quantize);
        self.stingers.push(ActiveStinger {
            buffer,
            start_sample: start,
            cursor: 0,
            duck_gain: duck_gain.clamp(0.0, 1.0),
        });
    }

    /// Drops retired stinger buffers off the audio thread.
    pub fn collect_garbage(&mut self) -> usize {
        let n = self.retired_stingers.len();
        self.retired_stingers.clear();
        n
    }

    fn switch_to(&mut self, cue: usize, fade_samples: u64) {
        if self.active_cue.is_some() && fade_samples > 0 {
            self.outgoing_cue = self.active_cue;
            self.outgoing_cursor = self.active_cursor;
            self.fade_len = fade_samples;
            self.fade_pos = 0;
        } else {
            self.outgoing_cue = None;
            self.fade_len = 0;
            self.fade_pos = 0;
        }
        self.active_cue = Some(cue);
        self.active_cursor = 0;
    }

    fn sample_cue(cue: &MusicCue, cursor: u64, intensity: f32) -> (f32, f32) {
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for layer in &cue.layers {
            let w = layer.weight(intensity);
            if w <= 1e-5 { continue; }
            let buf = &layer.buffer;
            let frames = buf.frames();
            if frames == 0 { continue; }
            let idx = (cursor as usize) % frames;
            let ch = buf.channels;
            let sl = sanitize(buf.samples[idx * ch], 4.0) * w;
            let sr = if ch > 1 { sanitize(buf.samples[idx * ch + 1], 4.0) * w } else { sl };
            l += sl;
            r += sr;
        }
        (l, r)
    }

    /// Adds interleaved stereo music frames into `out` (zero heap allocations on steady playback).
    pub fn render_stereo(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        for f in 0..frames {
            if let Some(p) = &self.pending_cue {
                if self.clock.current_sample >= p.start_sample {
                    let (cue, fade) = (p.cue, p.fade_samples);
                    self.pending_cue = None;
                    self.switch_to(cue, fade);
                }
            }
            let (mut l, mut r) = if let Some(ci) = self.active_cue {
                Self::sample_cue(&self.cues[ci], self.active_cursor, self.intensity)
            } else {
                (0.0, 0.0)
            };
            if self.fade_len > 0 {
                let t = (self.fade_pos as f32 / self.fade_len as f32).clamp(0.0, 1.0);
                l *= t;
                r *= t;
                if let Some(oi) = self.outgoing_cue {
                    let (ol, or) = Self::sample_cue(&self.cues[oi], self.outgoing_cursor, self.intensity);
                    let inv = 1.0 - t;
                    l += ol * inv;
                    r += or * inv;
                }
                self.outgoing_cursor = self.outgoing_cursor.wrapping_add(1);
                self.fade_pos += 1;
                if self.fade_pos >= self.fade_len {
                    self.outgoing_cue = None;
                    self.fade_len = 0;
                }
            }
            if self.active_cue.is_some() {
                self.active_cursor = self.active_cursor.wrapping_add(1);
            }

            let mut duck = 1.0f32;
            let mut st_l = 0.0f32;
            let mut st_r = 0.0f32;
            let mut i = 0;
            while i < self.stingers.len() {
                let active = self.clock.current_sample >= self.stingers[i].start_sample;
                if active {
                    let st = &mut self.stingers[i];
                    let frames_s = st.buffer.frames();
                    if st.cursor < frames_s {
                        let ch = st.buffer.channels.max(1);
                        let sl = sanitize(st.buffer.samples[st.cursor * ch], 4.0);
                        let sr = if ch > 1 {
                            sanitize(st.buffer.samples[st.cursor * ch + 1], 4.0)
                        } else {
                            sl
                        };
                        st_l += sl;
                        st_r += sr;
                        duck = duck.min(st.duck_gain);
                        st.cursor += 1;
                        i += 1;
                    } else {
                        let done = self.stingers.swap_remove(i);
                        // Avoid drop on audio thread by moving finished stinger into retired queue.
                        if self.retired_stingers.len() < self.retired_stingers.capacity() {
                            self.retired_stingers.push(done.buffer);
                        }
                    }
                } else {
                    i += 1;
                }
            }
            out[f * 2] += sanitize(l * duck + st_l, 4.0);
            out[f * 2 + 1] += sanitize(r * duck + st_r, 4.0);
            self.clock.current_sample = self.clock.current_sample.wrapping_add(1);
        }
    }
}
