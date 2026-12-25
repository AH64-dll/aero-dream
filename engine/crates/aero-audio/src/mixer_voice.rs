//! Voice rendering helpers: fast stereo interior, multichannel windowed-sinc, and live HRTF FIR.
use crate::dsp::{dot16, Biquad, SincTable, SINC_HALF, SINC_TAPS};
use crate::mixer_types::{AudioStream, PlayParams, SoundBuffer, SoundId};
use crate::spatial::{SphericalHrtf, MAX_CHANNELS};

pub const FADE_LEN: usize = 64;
pub const ITD_RING: usize = 64;
pub const HRTF_TAPS: usize = 32;

pub(crate) struct VoiceState {
    pub active: bool,
    pub virtualized: bool,
    pub stopping: bool,
    pub fade_pos: usize,
    pub fade_dir: f32,
    pub gen: u32,
    pub sound: Option<SoundId>,
    pub stream: Option<Box<dyn AudioStream>>,
    pub cursor: f64,
    pub params: PlayParams,
    pub curr_gains: [f32; MAX_CHANNELS],
    pub target_gains: [f32; MAX_CHANNELS],
    pub curr_pitch: f32,
    pub filter: Biquad,
    pub last_lpf_hz: f32,
    pub shadow_l: f32,
    pub shadow_r: f32,
    pub itd_buf: [f32; ITD_RING],
    pub itd_write: usize,
    pub itd_l: f32,
    pub itd_r: f32,
    pub hrtf_hist: [f32; HRTF_TAPS],
    pub hrtf_pos: usize,
    pub hrtf_ir_l: [f32; HRTF_TAPS],
    pub hrtf_ir_r: [f32; HRTF_TAPS],
    pub last_hrtf_az: f32,
    pub last_hrtf_el: f32,
}

impl VoiceState {
    pub fn empty() -> Self {
        Self {
            active: false, virtualized: false, stopping: false, fade_pos: 0, fade_dir: 1.0,
            gen: 0, sound: None, stream: None, cursor: 0.0, params: PlayParams::default(),
            curr_gains: [0.0; MAX_CHANNELS], target_gains: [0.0; MAX_CHANNELS], curr_pitch: 1.0,
            filter: Biquad::bypass(), last_lpf_hz: 20_000.0, shadow_l: 0.0, shadow_r: 0.0,
            itd_buf: [0.0; ITD_RING], itd_write: 0, itd_l: 0.0, itd_r: 0.0,
            hrtf_hist: [0.0; HRTF_TAPS], hrtf_pos: 0,
            hrtf_ir_l: [0.0; HRTF_TAPS], hrtf_ir_r: [0.0; HRTF_TAPS],
            last_hrtf_az: 999.0, last_hrtf_el: 999.0,
        }
    }
}

/// Tight branchless stereo interior loop for steady-state mono sources (16-tap Kaiser sinc).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_interior_stereo(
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

/// Evaluates all channels of an interleaved buffer through the windowed-sinc table.
pub(crate) fn sample_multich_sinc(
    sinc: &SincTable,
    buf: &SoundBuffer,
    cursor: f64,
    band: usize,
    looping: bool,
    ls: usize,
    le: usize,
    out_ch: &mut [f32; MAX_CHANNELS],
) {
    let sc = buf.channels.clamp(1, MAX_CHANNELS);
    let len = le.saturating_sub(ls);
    if len == 0 || le * sc > buf.samples.len() {
        out_ch.fill(0.0);
        return;
    }
    let base_f = cursor.floor();
    let frac = (cursor - base_f) as f32;
    let phase = ((frac * 256.0) as usize).min(255);
    let coeffs = &sinc.band_slice(band)[phase];
    let first = base_f as isize - (SINC_HALF as isize - 1);
    let (ls_i, le_i, len_i) = (ls as isize, le as isize, len as isize);
    for c in 0..sc {
        let mut acc = 0.0f32;
        for (t, &coef) in coeffs.iter().enumerate() {
            let idx = first + t as isize;
            let sample = if looping {
                let rel = (idx - ls_i).rem_euclid(len_i);
                buf.samples[(ls_i + rel) as usize * sc + c]
            } else if idx >= ls_i && idx < le_i {
                buf.samples[idx as usize * sc + c]
            } else {
                0.0
            };
            acc += sample * coef;
        }
        out_ch[c] = acc;
    }
}

/// Applies spherical-head 32-tap HRTF FIR convolution for a mono sample into stereo gains.
pub(crate) fn mix_hrtf_sample(
    v: &mut VoiceState,
    hrtf: &SphericalHrtf,
    az: f32,
    el: f32,
    head_radius: f32,
    bus: &mut [f32],
    frame: usize,
    ch: usize,
    x: f32,
    dg: &[f32; MAX_CHANNELS],
) {
    if (az - v.last_hrtf_az).abs() > 0.02 || (el - v.last_hrtf_el).abs() > 0.02 {
        hrtf.generate_32(az, el, head_radius, &mut v.hrtf_ir_l, &mut v.hrtf_ir_r);
        v.last_hrtf_az = az;
        v.last_hrtf_el = el;
    }
    v.hrtf_hist[v.hrtf_pos] = x;
    let (mut l, mut r) = (0.0f32, 0.0f32);
    for t in 0..HRTF_TAPS {
        let idx = v.hrtf_pos.wrapping_sub(t) & (HRTF_TAPS - 1);
        let s = v.hrtf_hist[idx];
        l += s * v.hrtf_ir_l[t];
        r += s * v.hrtf_ir_r[t];
    }
    v.hrtf_pos = (v.hrtf_pos + 1) & (HRTF_TAPS - 1);
    for c in 0..ch {
        v.curr_gains[c] += dg[c];
        let s = if c == 0 { l } else if c == 1 { r } else { x };
        bus[frame * ch + c] += s * v.curr_gains[c];
    }
}

#[inline(always)]
pub(crate) fn step_fade(v: &mut VoiceState) -> f32 {
    if v.fade_dir > 0.0 {
        if v.fade_pos < FADE_LEN { v.fade_pos += 1; v.fade_pos as f32 / FADE_LEN as f32 } else { 1.0 }
    } else if v.fade_pos > 0 {
        v.fade_pos -= 1; v.fade_pos as f32 / FADE_LEN as f32
    } else { 0.0 }
}

#[inline(always)]
pub(crate) fn mix_sample(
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
