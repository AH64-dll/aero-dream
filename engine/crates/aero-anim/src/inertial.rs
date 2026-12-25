//! Critically damped spring inertial blender (dead-blending) stored in 8-joint SoA arrays.
use crate::skeleton::{pad8, Pose};
use aero_math::{atan2, exp, ln, F32x8, Quat, Vec3};

/// Decays transition offsets smoothly across joints and morph targets with C1 continuity.
#[derive(Clone, Debug)]
pub struct InertialBlender {
    pub joint_count: usize,
    pub half_life: f32,
    off_px: Vec<f32>,
    off_py: Vec<f32>,
    off_pz: Vec<f32>,
    vel_px: Vec<f32>,
    vel_py: Vec<f32>,
    vel_pz: Vec<f32>,
    off_rx: Vec<f32>,
    off_ry: Vec<f32>,
    off_rz: Vec<f32>,
    vel_rx: Vec<f32>,
    vel_ry: Vec<f32>,
    vel_rz: Vec<f32>,
    off_sx: Vec<f32>,
    off_sy: Vec<f32>,
    off_sz: Vec<f32>,
    vel_sx: Vec<f32>,
    vel_sy: Vec<f32>,
    vel_sz: Vec<f32>,
    off_morph: Vec<f32>,
    vel_morph: Vec<f32>,
}

impl InertialBlender {
    pub fn new(joint_count: usize, morph_count: usize, half_life: f32) -> Self {
        let cap = pad8(joint_count);
        Self {
            joint_count,
            half_life: half_life.max(1e-4),
            off_px: vec![0.0; cap],
            off_py: vec![0.0; cap],
            off_pz: vec![0.0; cap],
            vel_px: vec![0.0; cap],
            vel_py: vec![0.0; cap],
            vel_pz: vec![0.0; cap],
            off_rx: vec![0.0; cap],
            off_ry: vec![0.0; cap],
            off_rz: vec![0.0; cap],
            vel_rx: vec![0.0; cap],
            vel_ry: vec![0.0; cap],
            vel_rz: vec![0.0; cap],
            off_sx: vec![0.0; cap],
            off_sy: vec![0.0; cap],
            off_sz: vec![0.0; cap],
            vel_sx: vec![0.0; cap],
            vel_sy: vec![0.0; cap],
            vel_sz: vec![0.0; cap],
            off_morph: vec![0.0; morph_count],
            vel_morph: vec![0.0; morph_count],
        }
    }

    pub fn clear(&mut self) {
        self.off_px.fill(0.0);
        self.off_py.fill(0.0);
        self.off_pz.fill(0.0);
        self.vel_px.fill(0.0);
        self.vel_py.fill(0.0);
        self.vel_pz.fill(0.0);
        self.off_rx.fill(0.0);
        self.off_ry.fill(0.0);
        self.off_rz.fill(0.0);
        self.vel_rx.fill(0.0);
        self.vel_ry.fill(0.0);
        self.vel_rz.fill(0.0);
        self.off_sx.fill(0.0);
        self.off_sy.fill(0.0);
        self.off_sz.fill(0.0);
        self.vel_sx.fill(0.0);
        self.vel_sy.fill(0.0);
        self.vel_sz.fill(0.0);
        self.off_morph.fill(0.0);
        self.vel_morph.fill(0.0);
    }

    /// Accumulates the pose discontinuity when cutting from `src` to `dst`.
    pub fn transition(&mut self, src: &Pose, dst: &Pose) {
        let n = self.joint_count.min(src.joint_count).min(dst.joint_count);
        for i in 0..n {
            self.off_px[i] += src.px[i] - dst.px[i];
            self.off_py[i] += src.py[i] - dst.py[i];
            self.off_pz[i] += src.pz[i] - dst.pz[i];
            self.off_sx[i] += src.sx[i] - dst.sx[i];
            self.off_sy[i] += src.sy[i] - dst.sy[i];
            self.off_sz[i] += src.sz[i] - dst.sz[i];
            let mut dq = src.joint(i).rotation.normalize() * dst.joint(i).rotation.normalize().conjugate();
            if dq.w < 0.0 {
                dq = Quat::new(-dq.x, -dq.y, -dq.z, -dq.w);
            }
            let sin_h = (dq.x * dq.x + dq.y * dq.y + dq.z * dq.z).sqrt();
            let scale = if sin_h > 1e-6 { (2.0 * atan2(sin_h, dq.w)) / sin_h } else { 2.0 };
            self.off_rx[i] += dq.x * scale;
            self.off_ry[i] += dq.y * scale;
            self.off_rz[i] += dq.z * scale;
        }
        let m = self.off_morph.len().min(src.morphs.len()).min(dst.morphs.len());
        for k in 0..m {
            self.off_morph[k] += src.morphs[k] - dst.morphs[k];
        }
    }

    /// Decays offsets over `dt` and applies them onto `target` in place.
    pub fn update_and_apply(&mut self, dt: f32, target: &mut Pose) {
        if !dt.is_finite() || dt < 0.0 {
            return;
        }
        let y = (2.0 * ln(2.0)) / self.half_life.max(1e-4);
        let e = exp(-y * dt);
        let (vy, vdt, ve) = (F32x8::splat(y), F32x8::splat(dt), F32x8::splat(e));
        let cap = self.off_px.len().min(target.padded_len());
        let mut i = 0;
        while i < cap {
            decay_apply8(&mut self.off_px[i..], &mut self.vel_px[i..], vy, vdt, ve, &mut target.px[i..]);
            decay_apply8(&mut self.off_py[i..], &mut self.vel_py[i..], vy, vdt, ve, &mut target.py[i..]);
            decay_apply8(&mut self.off_pz[i..], &mut self.vel_pz[i..], vy, vdt, ve, &mut target.pz[i..]);
            decay_apply8(&mut self.off_sx[i..], &mut self.vel_sx[i..], vy, vdt, ve, &mut target.sx[i..]);
            decay_apply8(&mut self.off_sy[i..], &mut self.vel_sy[i..], vy, vdt, ve, &mut target.sy[i..]);
            decay_apply8(&mut self.off_sz[i..], &mut self.vel_sz[i..], vy, vdt, ve, &mut target.sz[i..]);
            decay8(&mut self.off_rx[i..], &mut self.vel_rx[i..], vy, vdt, ve);
            decay8(&mut self.off_ry[i..], &mut self.vel_ry[i..], vy, vdt, ve);
            decay8(&mut self.off_rz[i..], &mut self.vel_rz[i..], vy, vdt, ve);
            i += 8;
        }
        let n = self.joint_count.min(target.joint_count);
        for j in 0..n {
            let rv = Vec3::new(self.off_rx[j], self.off_ry[j], self.off_rz[j]);
            let angle = rv.length();
            if angle > 1e-6 {
                let q = (Quat::from_axis_angle(rv / angle, angle) * target.joint(j).rotation).normalize();
                (target.rx[j], target.ry[j], target.rz[j], target.rw[j]) = (q.x, q.y, q.z, q.w);
            }
        }
        let m = self.off_morph.len().min(target.morphs.len());
        for k in 0..m {
            let j1 = self.vel_morph[k] + self.off_morph[k] * y;
            self.off_morph[k] = e * (self.off_morph[k] + j1 * dt);
            self.vel_morph[k] = e * (self.vel_morph[k] - j1 * y * dt);
            target.morphs[k] += self.off_morph[k];
        }
    }
}

#[inline(always)]
fn decay_apply8(x: &mut [f32], v: &mut [f32], y: F32x8, dt: F32x8, e: F32x8, out: &mut [f32]) {
    let (ox, ov) = (F32x8::load(x), F32x8::load(v));
    let j1 = ov + ox * y;
    let nx = e * (ox + j1 * dt);
    nx.store(x);
    (e * (ov - j1 * y * dt)).store(v);
    (F32x8::load(out) + nx).store(out);
}

#[inline(always)]
fn decay8(x: &mut [f32], v: &mut [f32], y: F32x8, dt: F32x8, e: F32x8) {
    let (ox, ov) = (F32x8::load(x), F32x8::load(v));
    let j1 = ov + ox * y;
    (e * (ox + j1 * dt)).store(x);
    (e * (ov - j1 * y * dt)).store(v);
}
