//! Musical timing: beat/bar clock, sample-exact transitions, intensity layers, and stingers.
use crate::mixer_types::SoundBuffer;
use std::sync::Arc;

/// Quantization boundary for sample-exact music switches and stingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantize {
    Immediate,
    Beat,
    Bar,
}

/// Musical transport converting exact sample counts into beats and bars.
#[derive(Clone, Copy, Debug)]
pub struct MusicClock {
    pub sample_rate: f32,
    pub bpm: f32,
    pub beats_per_bar: u32,
    pub sample_pos: u64,
}

impl MusicClock {
    pub fn new(sample_rate: f32, bpm: f32, beats_per_bar: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            bpm: bpm.clamp(20.0, 400.0),
            beats_per_bar: beats_per_bar.max(1),
            sample_pos: 0,
        }
    }

    pub fn samples_per_beat(&self) -> f64 {
        (self.sample_rate as f64 * 60.0) / self.bpm.max(20.0) as f64
    }

    pub fn beat(&self) -> f64 {
        self.sample_pos as f64 / self.samples_per_beat()
    }

    pub fn bar(&self) -> u64 {
        (self.beat() / self.beats_per_bar as f64).floor() as u64
    }

    /// Exact sample position of the next beat or bar boundary at or after `sample_pos`.
    pub fn next_quantized_sample(&self, q: Quantize) -> u64 {
        let spb = self.samples_per_beat();
        match q {
            Quantize::Immediate => self.sample_pos,
            Quantize::Beat => {
                let next_b = (self.sample_pos as f64 / spb).floor() + 1.0;
                (next_b * spb).round() as u64
            }
            Quantize::Bar => {
                let spbar = spb * self.beats_per_bar as f64;
                let next_bar = (self.sample_pos as f64 / spbar).floor() + 1.0;
                (next_bar * spbar).round() as u64
            }
        }
    }
}

/// One loopable stem layer whose gain fades smoothly according to a `[0, 1]` parameter.
#[derive(Clone, Debug)]
pub struct MusicLayer {
    pub buffer: Arc<SoundBuffer>,
    pub fade_in_at: f32,
    pub full_at: f32,
    curr_gain: f32,
}

impl MusicLayer {
    pub fn new(buffer: Arc<SoundBuffer>, fade_in_at: f32, full_at: f32) -> Self {
        Self { buffer, fade_in_at, full_at: full_at.max(fade_in_at + 1e-4), curr_gain: 0.0 }
    }

    pub fn target_gain(&self, intensity: f32) -> f32 {
        ((intensity - self.fade_in_at) / (self.full_at - self.fade_in_at)).clamp(0.0, 1.0)
    }
}

/// Multi-layer interactive music cue.
#[derive(Clone, Debug)]
pub struct MusicCue {
    pub layers: Vec<MusicLayer>,
}

struct PendingTransition {
    cue: usize,
    trigger_sample: u64,
    fade_samples: usize,
}

struct ActiveStinger {
    buffer: Arc<SoundBuffer>,
    trigger_sample: u64,
    cursor: usize,
    duck_gain: f32,
}

/// Sample-exact interactive music director (zero allocation in `render_stereo`).
pub struct MusicDirector {
    pub clock: MusicClock,
    pub cues: Vec<MusicCue>,
    active_cue: Option<usize>,
    prev_cue: Option<usize>,
    cue_cursor: usize,
    prev_cursor: usize,
    fade_pos: usize,
    fade_len: usize,
    pending: Option<PendingTransition>,
    stingers: Vec<ActiveStinger>,
    retired_stingers: Vec<Arc<SoundBuffer>>,
    pub intensity: f32,
}

impl MusicDirector {
    pub fn new(sample_rate: f32, bpm: f32, beats_per_bar: u32) -> Self {
        Self {
            clock: MusicClock::new(sample_rate, bpm, beats_per_bar),
            cues: Vec::new(),
            active_cue: None,
            prev_cue: None,
            cue_cursor: 0,
            prev_cursor: 0,
            fade_pos: 0,
            fade_len: 1,
            pending: None,
            stingers: Vec::with_capacity(8),
            retired_stingers: Vec::with_capacity(8),
            intensity: 0.0,
        }
    }

    /// Frees finished stinger buffers on the control thread so `render_stereo` never calls `free()`.
    pub fn collect_garbage(&mut self) -> usize {
        let n = self.retired_stingers.len();
        self.retired_stingers.clear();
        n
    }

    pub fn add_cue(&mut self, cue: MusicCue) -> usize {
        let id = self.cues.len();
        self.cues.push(cue);
        id
    }

    pub fn queue_cue(&mut self, cue: usize, quantize: Quantize, fade_sec: f32) {
        if cue >= self.cues.len() { return; }
        let trigger_sample = self.clock.next_quantized_sample(quantize);
        let fade_samples = ((fade_sec.max(0.0) * self.clock.sample_rate) as usize).max(1);
        if quantize == Quantize::Immediate && trigger_sample == self.clock.sample_pos {
            self.start_cue(cue, fade_samples);
        } else {
            self.pending = Some(PendingTransition { cue, trigger_sample, fade_samples });
        }
    }

    pub fn queue_stinger(&mut self, buffer: Arc<SoundBuffer>, quantize: Quantize, duck_gain: f32) {
        if self.stingers.len() >= 8 { return; }
        let trigger_sample = self.clock.next_quantized_sample(quantize);
        self.stingers.push(ActiveStinger {
            buffer, trigger_sample, cursor: 0, duck_gain: duck_gain.clamp(0.1, 1.0),
        });
    }

    pub fn active_cue(&self) -> Option<usize> {
        self.active_cue
    }

    fn start_cue(&mut self, cue: usize, fade_samples: usize) {
        self.prev_cue = self.active_cue;
        self.prev_cursor = self.cue_cursor;
        self.active_cue = Some(cue);
        self.cue_cursor = 0;
        self.fade_pos = 0;
        self.fade_len = fade_samples.max(1);
    }

    /// Mixes stereo interleaved output (`frames * 2`) sample-accurately into `out`.
    pub fn render_stereo(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        let smooth = 1.0 / (0.04 * self.clock.sample_rate).max(1.0);
        for f in 0..frames {
            if let Some(p) = &self.pending {
                if self.clock.sample_pos >= p.trigger_sample {
                    let (c, fl) = (p.cue, p.fade_samples);
                    self.pending = None;
                    self.start_cue(c, fl);
                }
            }
            let (mut l, mut r) = (0.0f32, 0.0f32);
            let xfade = if self.fade_pos < self.fade_len {
                self.fade_pos += 1;
                self.fade_pos as f32 / self.fade_len as f32
            } else {
                self.prev_cue = None;
                1.0
            };
            if let Some(ci) = self.prev_cue {
                let (pl, pr) = sample_cue(&mut self.cues[ci], self.prev_cursor, self.intensity, smooth);
                l += pl * (1.0 - xfade);
                r += pr * (1.0 - xfade);
                self.prev_cursor += 1;
            }
            if let Some(ci) = self.active_cue {
                let (cl, cr) = sample_cue(&mut self.cues[ci], self.cue_cursor, self.intensity, smooth);
                l += cl * xfade;
                r += cr * xfade;
                self.cue_cursor += 1;
            }
            let mut duck = 1.0f32;
            let (mut sl, mut sr) = (0.0f32, 0.0f32);
            for st in &mut self.stingers {
                if self.clock.sample_pos < st.trigger_sample || st.cursor >= st.buffer.frames() {
                    continue;
                }
                let s = read_mono_or_stereo(&st.buffer, st.cursor);
                sl += s.0;
                sr += s.1;
                duck = duck.min(st.duck_gain);
                st.cursor += 1;
            }
            let mut si = 0usize;
            while si < self.stingers.len() {
                if self.stingers[si].cursor >= self.stingers[si].buffer.frames() {
                    let done = self.stingers.swap_remove(si);
                    if self.retired_stingers.len() < self.retired_stingers.capacity() {
                        self.retired_stingers.push(done.buffer);
                    }
                } else {
                    si += 1;
                }
            }
            out[f * 2] += l * duck + sl;
            out[f * 2 + 1] += r * duck + sr;
            self.clock.sample_pos += 1;
        }
    }
}

fn sample_cue(cue: &mut MusicCue, cursor: usize, intensity: f32, smooth: f32) -> (f32, f32) {
    let (mut l, mut r) = (0.0f32, 0.0f32);
    for layer in &mut cue.layers {
        let frames = layer.buffer.frames();
        if frames == 0 { continue; }
        let tgt = layer.target_gain(intensity);
        layer.curr_gain += (tgt - layer.curr_gain) * smooth;
        if layer.curr_gain < 1e-4 { continue; }
        let s = read_mono_or_stereo(&layer.buffer, cursor % frames);
        l += s.0 * layer.curr_gain;
        r += s.1 * layer.curr_gain;
    }
    (l, r)
}

fn read_mono_or_stereo(buf: &SoundBuffer, frame: usize) -> (f32, f32) {
    if buf.channels == 1 {
        let s = buf.samples[frame];
        (s, s)
    } else {
        let b = frame * buf.channels;
        (buf.samples[b], buf.samples[b + 1])
    }
}
