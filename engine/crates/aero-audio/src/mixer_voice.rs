//! Per-voice state and SIMD-friendly hot loops for panning, ITD, head shadow, sinc, and HRTF.
use crate::dsp::{dot16_slice, sanitize, Biquad, SincTable, SINC_HALF, SINC_TAPS};
use crate::mixer_types::{AudioStream, PlayParams, SoundBuffer, SoundId};
use crate::spatial::{SphericalHrtf, MAX_CHANNELS};

pub const FADE_LEN: usize = 64;
pub const ITD_BUF_LEN: usize = 64;
pub const HRTF_TAPS: usize = 32;

/// Mutable per-voice playback state held entirely inside `Mixer`.
pub struct VoiceState {
    pub active: bool,
    pub virtualized: bool,
    pub stopping: bool,
    pub fade_pos: usize,
    /// Samples from silent to full: [`FADE_LEN`], or more for a voice that lost its place.
    pub fade_len: usize,
    pub fade_dir: f32,
    pub gen: u32,
    pub sound: Option<SoundId>,
    pub stream: Option<Box<dyn AudioStream>>,
    pub cursor: f64,
    pub curr_pitch: f32,
    pub curr_gains: [f32; MAX_CHANNELS],
    pub target_gains: [f32; MAX_CHANNELS],
    pub params: PlayParams,
    pub filter: Biquad,
    pub last_lpf_hz: f32,
    pub shadow_l: f32,
    pub shadow_r: f32,
    pub itd_buf: [f32; ITD_BUF_LEN],
    pub itd_pos: usize,
    pub itd_l: f32,
    pub itd_r: f32,
    pub hrtf_hist: [f32; HRTF_TAPS],
    pub hrtf_pos: usize,
    pub hrtf_l: [f32; HRTF_TAPS],
    pub hrtf_r: [f32; HRTF_TAPS],
    pub last_hrtf_az: f32,
    pub last_hrtf_el: f32,
}

impl VoiceState {
    pub fn empty() -> Self {
        Self {
            active: false,
            virtualized: false,
            stopping: false,
            fade_pos: 0, fade_len: FADE_LEN,
            fade_dir: 1.0,
            gen: 0,
            sound: None,
            stream: None,
            cursor: 0.0,
            curr_pitch: 1.0,
            curr_gains: [0.0; MAX_CHANNELS],
            target_gains: [0.0; MAX_CHANNELS],
            params: PlayParams::default(),
            filter: Biquad::bypass(),
            last_lpf_hz: 20_000.0,
            shadow_l: 0.0,
            shadow_r: 0.0,
            itd_buf: [0.0; ITD_BUF_LEN],
            itd_pos: 0,
            itd_l: 0.0,
            itd_r: 0.0,
            hrtf_hist: [0.0; HRTF_TAPS],
            hrtf_pos: 0,
            hrtf_l: [0.0; HRTF_TAPS],
            hrtf_r: [0.0; HRTF_TAPS],
            last_hrtf_az: 999.0,
            last_hrtf_el: 999.0,
        }
    }
}

#[inline(always)]
pub fn step_fade(v: &mut VoiceState) -> f32 {
    if v.fade_dir > 0.0 {
        if v.fade_pos < v.fade_len {
            v.fade_pos += 1;
        }
    } else if v.fade_pos > 0 {
        v.fade_pos -= 1;
    }
    v.fade_pos as f32 / v.fade_len as f32
}

#[inline(always)]
fn read_itd(buf: &[f32; ITD_BUF_LEN], pos: usize, delay: f32) -> f32 {
    if delay <= 0.001 {
        return buf[pos];
    }
    let d = delay.min((ITD_BUF_LEN - 2) as f32);
    let di = d.floor() as usize;
    let frac = d - di as f32;
    let i0 = (pos + ITD_BUF_LEN - di) & (ITD_BUF_LEN - 1);
    let i1 = (i0 + ITD_BUF_LEN - 1) & (ITD_BUF_LEN - 1);
    buf[i0] + (buf[i1] - buf[i0]) * frac
}

/// Mixes one mono voice sample with ITD delay, far-ear head-shadow LPF, and per-channel gain ramps.
#[inline(always)]
pub fn mix_sample(
    v: &mut VoiceState,
    bus_buf: &mut [f32],
    frame: usize,
    ch: usize,
    x: f32,
    dg: &[f32; MAX_CHANNELS],
    sh_a_l: f32,
    sh_a_r: f32,
) {
    v.itd_buf[v.itd_pos] = x;
    let raw_l = read_itd(&v.itd_buf, v.itd_pos, v.itd_l);
    let raw_r = read_itd(&v.itd_buf, v.itd_pos, v.itd_r);
    v.itd_pos = (v.itd_pos + 1) & (ITD_BUF_LEN - 1);
    v.shadow_l += (raw_l - v.shadow_l) * sh_a_l;
    v.shadow_r += (raw_r - v.shadow_r) * sh_a_r;
    let base = frame * ch;
    for c in 0..ch {
        v.curr_gains[c] += dg[c];
        let s = if c == 0 {
            v.shadow_l
        } else if c == 1 {
            v.shadow_r
        } else {
            x
        };
        bus_buf[base + c] += sanitize(s * v.curr_gains[c], 4.0);
    }
}

/// Mixes one mono sample through a 32-tap analytical spherical-head HRTF FIR pair.
#[inline(always)]
pub fn mix_hrtf_sample(
    v: &mut VoiceState,
    hrtf: &SphericalHrtf,
    az: f32,
    el: f32,
    head_radius: f32,
    bus_buf: &mut [f32],
    frame: usize,
    ch: usize,
    x: f32,
    dg: &[f32; MAX_CHANNELS],
) {
    if (az - v.last_hrtf_az).abs() > 0.035 || (el - v.last_hrtf_el).abs() > 0.035 {
        hrtf.generate_32(az, el, head_radius, &mut v.hrtf_l, &mut v.hrtf_r);
        v.last_hrtf_az = az;
        v.last_hrtf_el = el;
    }
    v.hrtf_hist[v.hrtf_pos] = x;
    let mut ol = 0.0f32;
    let mut or = 0.0f32;
    for k in 0..HRTF_TAPS {
        let s = v.hrtf_hist[(v.hrtf_pos + HRTF_TAPS - k) & (HRTF_TAPS - 1)];
        ol += s * v.hrtf_l[k];
        or += s * v.hrtf_r[k];
    }
    v.hrtf_pos = (v.hrtf_pos + 1) & (HRTF_TAPS - 1);
    let base = frame * ch;
    for c in 0..ch {
        v.curr_gains[c] += dg[c];
        let s = if c == 0 { ol } else if c == 1 { or } else { x };
        bus_buf[base + c] += sanitize(s * v.curr_gains[c], 4.0);
    }
}

/// Hot-path stereo interior loop: Q32.32 cursor, hoisted biquad, precomputed ITD taps, `dot16`.
#[allow(clippy::too_many_arguments)]
pub fn render_interior_stereo(
    v: &mut VoiceState,
    src: &[f32],
    band_table: &[f32],
    bus_buf: &mut [f32],
    frames: usize,
    step: f32,
    dg_l: f32,
    dg_r: f32,
    sh_a_l: f32,
    sh_a_r: f32,
    use_lpf: bool,
) {
    let mut cur_q = (v.cursor * 4_294_967_296.0) as u64;
    let step_q = (step as f64 * 4_294_967_296.0) as u64;
    let (b0, b1, b2, a1, a2, mut z1, mut z2) = v.filter.coeffs();
    let mut gl = v.curr_gains[0];
    let mut gr = v.curr_gains[1];
    let mut sl = v.shadow_l;
    let mut sr = v.shadow_r;
    let mut ipos = v.itd_pos;
    let itd_left = v.itd_l > v.itd_r;
    let itd_d = if itd_left { v.itd_l } else { v.itd_r }.min((ITD_BUF_LEN - 2) as f32);
    let di = itd_d.floor() as usize;
    let dfrac = itd_d - di as f32;
    let mask = ITD_BUF_LEN - 1;
    let src_len = src.len();
    let max_start = src_len.saturating_sub(SINC_TAPS);
    let phase_shift = 32 - 8; // top 8 bits of 32-bit frac give phase in 0..255
    for f in 0..frames {
        let idx = (cur_q >> 32) as usize;
        let phase = ((cur_q as u32) >> phase_shift) as usize;
        let t_off = phase * SINC_TAPS;
        let start = (idx - (SINC_HALF - 1)).min(max_start);
        let raw = dot16_slice(&src[start..], &band_table[t_off..]);
        let x = if use_lpf {
            let y = b0 * raw + z1;
            z1 = b1 * raw - a1 * y + z2;
            z2 = b2 * raw - a2 * y;
            y
        } else {
            raw
        };
        v.itd_buf[ipos] = x;
        let i0 = (ipos + ITD_BUF_LEN - di) & mask;
        let i1 = (i0 + ITD_BUF_LEN - 1) & mask;
        let delayed = v.itd_buf[i0] + (v.itd_buf[i1] - v.itd_buf[i0]) * dfrac;
        let (rl, rr) = if itd_left { (delayed, x) } else { (x, delayed) };
        ipos = (ipos + 1) & mask;
        sl += (rl - sl) * sh_a_l;
        sr += (rr - sr) * sh_a_r;
        gl += dg_l;
        gr += dg_r;
        bus_buf[f * 2] += sl * gl;
        bus_buf[f * 2 + 1] += sr * gr;
        cur_q = cur_q.wrapping_add(step_q);
    }
    use crate::dsp::SINC_PHASES;
    let _ = SINC_PHASES;
    v.cursor = cur_q as f64 / 4_294_967_296.0;
    v.filter.set_state(z1, z2);
    v.curr_gains[0] = gl;
    v.curr_gains[1] = gr;
    v.shadow_l = sl;
    v.shadow_r = sr;
    v.itd_pos = ipos;
}

/// Evaluates all channels of an interleaved multichannel buffer through the windowed-sinc path.
pub fn sample_multich_sinc(
    sinc: &SincTable,
    buf: &SoundBuffer,
    cursor: f64,
    band: usize,
    looping: bool,
    ls: usize,
    le: usize,
    out: &mut [f32; MAX_CHANNELS],
) {
    let sc = buf.channels.clamp(1, MAX_CHANNELS);
    for (c, slot) in out.iter_mut().take(sc).enumerate() {
        *slot = sinc.sample_interleaved_ch(&buf.samples, buf.channels, c, cursor, band, looping, ls, le);
    }
}
