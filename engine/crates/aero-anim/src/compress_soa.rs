//! Uniform-rate 8-joint SoA frame cache for SIMD sampling of compressed clips.
use crate::clip::wrap_time;
use crate::compress::CompressedClip;
use crate::skeleton::{pad8, Pose};
use aero_math::F32x8;

/// Dense SoA frame cache storing padded joint arrays per uniformly spaced frame.
#[derive(Clone, Debug)]
pub struct UniformSoa {
    pub frame_count: usize,
    pub stride: usize,
    pub px: Vec<f32>,
    pub py: Vec<f32>,
    pub pz: Vec<f32>,
    pub rx: Vec<f32>,
    pub ry: Vec<f32>,
    pub rz: Vec<f32>,
    pub rw: Vec<f32>,
    pub sx: Vec<f32>,
    pub sy: Vec<f32>,
    pub sz: Vec<f32>,
}

impl UniformSoa {
    /// Builds a uniform-rate SoA table by sampling `clip` at `sample_rate_hz`.
    pub fn from_compressed(clip: &CompressedClip, sample_rate_hz: f32) -> Self {
        let frames = if clip.duration <= 0.0 || !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
            1
        } else {
            (clip.duration * sample_rate_hz).ceil().clamp(1., 2047.) as usize + 1
        };
        let stride = pad8(clip.joint_count);
        let total = frames * stride;
        let mut px = vec![0.0; total];
        let mut py = vec![0.0; total];
        let mut pz = vec![0.0; total];
        let mut rx = vec![0.0; total];
        let mut ry = vec![0.0; total];
        let mut rz = vec![0.0; total];
        let mut rw = vec![1.0; total];
        let mut sx = vec![1.0; total];
        let mut sy = vec![1.0; total];
        let mut sz = vec![1.0; total];
        let mut tmp = Pose::new(clip.joint_count, clip.morph_count);
        for f in 0..frames {
            let t = if frames <= 1 { 0.0 } else { clip.duration * (f as f32 / (frames - 1) as f32) };
            clip.sample_packed(t, false, &mut tmp);
            let off = f * stride;
            px[off..off + stride].copy_from_slice(&tmp.px);
            py[off..off + stride].copy_from_slice(&tmp.py);
            pz[off..off + stride].copy_from_slice(&tmp.pz);
            rx[off..off + stride].copy_from_slice(&tmp.rx);
            ry[off..off + stride].copy_from_slice(&tmp.ry);
            rz[off..off + stride].copy_from_slice(&tmp.rz);
            rw[off..off + stride].copy_from_slice(&tmp.rw);
            sx[off..off + stride].copy_from_slice(&tmp.sx);
            sy[off..off + stride].copy_from_slice(&tmp.sy);
            sz[off..off + stride].copy_from_slice(&tmp.sz);
        }
        Self { frame_count: frames, stride, px, py, pz, rx, ry, rz, rw, sx, sy, sz }
    }

    /// Samples eight joints at a time using linear interpolation and shortest-path nlerp.
    pub fn sample_into(&self, duration: f32, time: f32, looping: bool, out: &mut Pose) {
        let t = wrap_time(time, duration, looping);
        let cap = self.stride.min(out.padded_len());
        let (f0, f1, a) = if self.frame_count <= 1 || duration <= 0.0 {
            (0, 0, 0.0)
        } else {
            let scaled = (t / duration) * ((self.frame_count - 1) as f32);
            let idx = (scaled.floor() as usize).min(self.frame_count - 1);
            let next = (idx + 1).min(self.frame_count - 1);
            (idx, next, scaled - idx as f32)
        };
        let o0 = f0 * self.stride;
        let o1 = f1 * self.stride;
        let va = F32x8::splat(a);
        let zero = F32x8::splat(0.0);
        let one = F32x8::splat(1.0);
        let w0 = one - va;
        let eps = F32x8::splat(1e-20);
        let mut i = 0;
        while i < cap {
            let px0 = F32x8::load(&self.px[o0 + i..]);
            let py0 = F32x8::load(&self.py[o0 + i..]);
            let pz0 = F32x8::load(&self.pz[o0 + i..]);
            let px1 = F32x8::load(&self.px[o1 + i..]);
            let py1 = F32x8::load(&self.py[o1 + i..]);
            let pz1 = F32x8::load(&self.pz[o1 + i..]);
            (px0 + (px1 - px0) * va).store(&mut out.px[i..]);
            (py0 + (py1 - py0) * va).store(&mut out.py[i..]);
            (pz0 + (pz1 - pz0) * va).store(&mut out.pz[i..]);

            let rx0 = F32x8::load(&self.rx[o0 + i..]);
            let ry0 = F32x8::load(&self.ry[o0 + i..]);
            let rz0 = F32x8::load(&self.rz[o0 + i..]);
            let rw0 = F32x8::load(&self.rw[o0 + i..]);
            let rx1 = F32x8::load(&self.rx[o1 + i..]);
            let ry1 = F32x8::load(&self.ry[o1 + i..]);
            let rz1 = F32x8::load(&self.rz[o1 + i..]);
            let rw1 = F32x8::load(&self.rw[o1 + i..]);
            let dot = rx0 * rx1 + ry0 * ry1 + rz0 * rz1 + rw0 * rw1;
            let s = dot.lt(zero).select(-va, va);
            let rx = rx0 * w0 + rx1 * s;
            let ry = ry0 * w0 + ry1 * s;
            let rz = rz0 * w0 + rz1 * s;
            let rw = rw0 * w0 + rw1 * s;
            let inv = one / (rx * rx + ry * ry + rz * rz + rw * rw).max(eps).sqrt();
            (rx * inv).store(&mut out.rx[i..]);
            (ry * inv).store(&mut out.ry[i..]);
            (rz * inv).store(&mut out.rz[i..]);
            (rw * inv).store(&mut out.rw[i..]);

            let sx0 = F32x8::load(&self.sx[o0 + i..]);
            let sy0 = F32x8::load(&self.sy[o0 + i..]);
            let sz0 = F32x8::load(&self.sz[o0 + i..]);
            let sx1 = F32x8::load(&self.sx[o1 + i..]);
            let sy1 = F32x8::load(&self.sy[o1 + i..]);
            let sz1 = F32x8::load(&self.sz[o1 + i..]);
            (sx0 + (sx1 - sx0) * va).store(&mut out.sx[i..]);
            (sy0 + (sy1 - sy0) * va).store(&mut out.sy[i..]);
            (sz0 + (sz1 - sz0) * va).store(&mut out.sz[i..]);
            i += 8;
        }
    }
}
