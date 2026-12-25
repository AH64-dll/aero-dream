//! Pose blending in 8-joint SoA batches: crossfade, masked, three-way, additive, and batch jobs.
use crate::compress::CompressedClip;
use crate::skeleton::{pad8, AnimError, Pose, Skeleton, NO_PARENT};
use aero_jobs::Pool;
use aero_math::F32x8;

/// Per-joint blend weight mask padded to multiples of eight for SIMD blending.
#[derive(Clone, Debug)]
pub struct BoneMask {
    pub joint_count: usize,
    pub weights: Vec<f32>,
}

impl BoneMask {
    pub fn filled(joint_count: usize, weight: f32) -> Self {
        Self { joint_count, weights: vec![weight.clamp(0.0, 1.0); pad8(joint_count)] }
    }

    pub fn from_subtree(skeleton: &Skeleton, root: u32, weight: f32) -> Result<Self, AnimError> {
        let n = skeleton.joint_count();
        if root as usize >= n {
            return Err(AnimError::new(format!("mask root {root} >= joint count {n}")));
        }
        let mut weights = vec![0.0f32; pad8(n)];
        let w = weight.clamp(0.0, 1.0);
        weights[root as usize] = w;
        for i in (root as usize + 1)..n {
            let p = skeleton.parents[i];
            if p != NO_PARENT && weights[p as usize] > 0.0 {
                weights[i] = w;
            }
        }
        Ok(Self { joint_count: n, weights })
    }
}

/// Blends `a` toward `b` by scalar `t` across all joints eight at a time.
pub fn crossfade(a: &Pose, b: &Pose, t: f32, out: &mut Pose) {
    let cap = a.padded_len().min(b.padded_len()).min(out.padded_len());
    let wt = F32x8::splat(t.clamp(0.0, 1.0));
    let (zero, one, eps) = (F32x8::splat(0.0), F32x8::splat(1.0), F32x8::splat(1e-20));
    let wa = one - wt;
    let mut i = 0;
    while i < cap {
        blend_trs8(a, b, out, i, wa, wt, zero, one, eps);
        i += 8;
    }
    let m = a.morphs.len().min(b.morphs.len()).min(out.morphs.len());
    let tc = t.clamp(0.0, 1.0);
    for k in 0..m {
        out.morphs[k] = a.morphs[k] + (b.morphs[k] - a.morphs[k]) * tc;
    }
}

/// Blends `over` onto `base` scaled by `mask * weight`.
pub fn blend_masked(base: &Pose, over: &Pose, mask: &BoneMask, weight: f32, out: &mut Pose) {
    let cap = base.padded_len().min(over.padded_len()).min(out.padded_len());
    assert!(mask.weights.len() >= cap, "short blend mask");
    let global = F32x8::splat(weight.clamp(0.0, 1.0));
    let (zero, one, eps) = (F32x8::splat(0.0), F32x8::splat(1.0), F32x8::splat(1e-20));
    let mut i = 0;
    while i < cap {
        let wt = F32x8::load(&mask.weights[i..]) * global;
        blend_trs8(base, over, out, i, one - wt, wt, zero, one, eps);
        i += 8;
    }
    let m = base.morphs.len().min(over.morphs.len()).min(out.morphs.len());
    let tc = weight.clamp(0.0, 1.0);
    for k in 0..m {
        out.morphs[k] = base.morphs[k] + (over.morphs[k] - base.morphs[k]) * tc;
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn blend_trs8(
    a: &Pose, b: &Pose, out: &mut Pose, i: usize,
    wa: F32x8, wt: F32x8, z: F32x8, o: F32x8, e: F32x8,
) {
    let (ax, ay, az) = (F32x8::load(&a.px[i..]), F32x8::load(&a.py[i..]), F32x8::load(&a.pz[i..]));
    (ax + (F32x8::load(&b.px[i..]) - ax) * wt).store(&mut out.px[i..]);
    (ay + (F32x8::load(&b.py[i..]) - ay) * wt).store(&mut out.py[i..]);
    (az + (F32x8::load(&b.pz[i..]) - az) * wt).store(&mut out.pz[i..]);

    let (arx, ary) = (F32x8::load(&a.rx[i..]), F32x8::load(&a.ry[i..]));
    let (arz, arw) = (F32x8::load(&a.rz[i..]), F32x8::load(&a.rw[i..]));
    let (brx, bry) = (F32x8::load(&b.rx[i..]), F32x8::load(&b.ry[i..]));
    let (brz, brw) = (F32x8::load(&b.rz[i..]), F32x8::load(&b.rw[i..]));
    let wb = (arx * brx + ary * bry + arz * brz + arw * brw).lt(z).select(-wt, wt);
    let rx = arx * wa + brx * wb;
    let ry = ary * wa + bry * wb;
    let rz = arz * wa + brz * wb;
    let rw = arw * wa + brw * wb;
    let inv = o / (rx * rx + ry * ry + rz * rz + rw * rw).max(e).sqrt();
    (rx * inv).store(&mut out.rx[i..]);
    (ry * inv).store(&mut out.ry[i..]);
    (rz * inv).store(&mut out.rz[i..]);
    (rw * inv).store(&mut out.rw[i..]);

    let (asx, asy, asz) = (F32x8::load(&a.sx[i..]), F32x8::load(&a.sy[i..]), F32x8::load(&a.sz[i..]));
    (asx + (F32x8::load(&b.sx[i..]) - asx) * wt).store(&mut out.sx[i..]);
    (asy + (F32x8::load(&b.sy[i..]) - asy) * wt).store(&mut out.sy[i..]);
    (asz + (F32x8::load(&b.sz[i..]) - asz) * wt).store(&mut out.sz[i..]);
}

/// Blends three poses normalized by `wa + wb + wc` in a single 8-joint SIMD pass.
pub fn blend_three(a: &Pose, b: &Pose, c: &Pose, wa: f32, wb: f32, wc: f32, out: &mut Pose) {
    let clean = |w: f32| if w.is_finite() && w > 0.0 { w } else { 0.0 };
    let (wa, wb, wc) = (clean(wa), clean(wb), clean(wc));
    let sum = wa + wb + wc;
    let (wa, wb, wc) = if sum > 1e-8 { (wa / sum, wb / sum, wc / sum) } else { (1.0, 0.0, 0.0) };
    let cap = a.padded_len().min(b.padded_len()).min(c.padded_len()).min(out.padded_len());
    let (vwa, vwb, vwc) = (F32x8::splat(wa), F32x8::splat(wb), F32x8::splat(wc));
    let (zero, one, eps) = (F32x8::splat(0.0), F32x8::splat(1.0), F32x8::splat(1e-20));
    let mut i = 0;
    while i < cap {
        (F32x8::load(&a.px[i..]) * vwa + F32x8::load(&b.px[i..]) * vwb + F32x8::load(&c.px[i..]) * vwc)
            .store(&mut out.px[i..]);
        (F32x8::load(&a.py[i..]) * vwa + F32x8::load(&b.py[i..]) * vwb + F32x8::load(&c.py[i..]) * vwc)
            .store(&mut out.py[i..]);
        (F32x8::load(&a.pz[i..]) * vwa + F32x8::load(&b.pz[i..]) * vwb + F32x8::load(&c.pz[i..]) * vwc)
            .store(&mut out.pz[i..]);

        let (arx, ary) = (F32x8::load(&a.rx[i..]), F32x8::load(&a.ry[i..]));
        let (arz, arw) = (F32x8::load(&a.rz[i..]), F32x8::load(&a.rw[i..]));
        let (brx, bry) = (F32x8::load(&b.rx[i..]), F32x8::load(&b.ry[i..]));
        let (brz, brw) = (F32x8::load(&b.rz[i..]), F32x8::load(&b.rw[i..]));
        let (crx, cry) = (F32x8::load(&c.rx[i..]), F32x8::load(&c.ry[i..]));
        let (crz, crw) = (F32x8::load(&c.rz[i..]), F32x8::load(&c.rw[i..]));
        let sb = (arx * brx + ary * bry + arz * brz + arw * brw).lt(zero).select(-vwb, vwb);
        let sc = (arx * crx + ary * cry + arz * crz + arw * crw).lt(zero).select(-vwc, vwc);
        let rx = arx * vwa + brx * sb + crx * sc;
        let ry = ary * vwa + bry * sb + cry * sc;
        let rz = arz * vwa + brz * sb + crz * sc;
        let rw = arw * vwa + brw * sb + crw * sc;
        let inv = one / (rx * rx + ry * ry + rz * rz + rw * rw).max(eps).sqrt();
        (rx * inv).store(&mut out.rx[i..]);
        (ry * inv).store(&mut out.ry[i..]);
        (rz * inv).store(&mut out.rz[i..]);
        (rw * inv).store(&mut out.rw[i..]);

        (F32x8::load(&a.sx[i..]) * vwa + F32x8::load(&b.sx[i..]) * vwb + F32x8::load(&c.sx[i..]) * vwc)
            .store(&mut out.sx[i..]);
        (F32x8::load(&a.sy[i..]) * vwa + F32x8::load(&b.sy[i..]) * vwb + F32x8::load(&c.sy[i..]) * vwc)
            .store(&mut out.sy[i..]);
        (F32x8::load(&a.sz[i..]) * vwa + F32x8::load(&b.sz[i..]) * vwb + F32x8::load(&c.sz[i..]) * vwc)
            .store(&mut out.sz[i..]);
        i += 8;
    }
    let m = a.morphs.len().min(b.morphs.len()).min(c.morphs.len()).min(out.morphs.len());
    for k in 0..m {
        out.morphs[k] = a.morphs[k] * wa + b.morphs[k] * wb + c.morphs[k] * wc;
    }
}

/// Applies `(additive - reference) * weight * mask` on top of `base`.
/// Rotation delta is `additive * reference.conjugate()` applied before `base`.
pub fn blend_additive(
    base: &Pose,
    additive: &Pose,
    reference: &Pose,
    mask: Option<&BoneMask>,
    weight: f32,
    out: &mut Pose,
) {
    let cap = base.padded_len().min(additive.padded_len()).min(reference.padded_len()).min(out.padded_len());
    if let Some(m) = mask { assert!(m.weights.len() >= cap, "short additive mask"); }
    let global = F32x8::splat(weight);
    let (zero, one, eps) = (F32x8::splat(0.0), F32x8::splat(1.0), F32x8::splat(1e-20));
    let mut i = 0;
    while i < cap {
        let wt = match mask {
            Some(m) => F32x8::load(&m.weights[i..]) * global,
            None => global,
        };
        let wa = one - wt;
        (F32x8::load(&base.px[i..])
            + (F32x8::load(&additive.px[i..]) - F32x8::load(&reference.px[i..])) * wt)
            .store(&mut out.px[i..]);
        (F32x8::load(&base.py[i..])
            + (F32x8::load(&additive.py[i..]) - F32x8::load(&reference.py[i..])) * wt)
            .store(&mut out.py[i..]);
        (F32x8::load(&base.pz[i..])
            + (F32x8::load(&additive.pz[i..]) - F32x8::load(&reference.pz[i..])) * wt)
            .store(&mut out.pz[i..]);

        let (ax, ay) = (F32x8::load(&additive.rx[i..]), F32x8::load(&additive.ry[i..]));
        let (az, aw) = (F32x8::load(&additive.rz[i..]), F32x8::load(&additive.rw[i..]));
        let (rx, ry) = (-F32x8::load(&reference.rx[i..]), -F32x8::load(&reference.ry[i..]));
        let (rz, rw) = (-F32x8::load(&reference.rz[i..]), F32x8::load(&reference.rw[i..]));
        let dx = aw * rx + ax * rw + ay * rz - az * ry;
        let dy = aw * ry - ax * rz + ay * rw + az * rx;
        let dz = aw * rz + ax * ry - ay * rx + az * rw;
        let dw = aw * rw - ax * rx - ay * ry - az * rz;

        let (bx, by) = (F32x8::load(&base.rx[i..]), F32x8::load(&base.ry[i..]));
        let (bz, bw) = (F32x8::load(&base.rz[i..]), F32x8::load(&base.rw[i..]));
        let tx = dw * bx + dx * bw + dy * bz - dz * by;
        let ty = dw * by - dx * bz + dy * bw + dz * bx;
        let tz = dw * bz + dx * by - dy * bx + dz * bw;
        let tw = dw * bw - dx * bx - dy * by - dz * bz;

        let wb = (bx * tx + by * ty + bz * tz + bw * tw).lt(zero).select(-wt, wt);
        let ox = bx * wa + tx * wb;
        let oy = by * wa + ty * wb;
        let oz = bz * wa + tz * wb;
        let ow = bw * wa + tw * wb;
        let inv = one / (ox * ox + oy * oy + oz * oz + ow * ow).max(eps).sqrt();
        (ox * inv).store(&mut out.rx[i..]);
        (oy * inv).store(&mut out.ry[i..]);
        (oz * inv).store(&mut out.rz[i..]);
        (ow * inv).store(&mut out.rw[i..]);

        let (bsx, bsy, bsz) = (
            F32x8::load(&base.sx[i..]),
            F32x8::load(&base.sy[i..]),
            F32x8::load(&base.sz[i..]),
        );
        let (rsx, rsy, rsz) = (
            F32x8::load(&reference.sx[i..]),
            F32x8::load(&reference.sy[i..]),
            F32x8::load(&reference.sz[i..]),
        );
        let (asx, asy, asz) = (
            F32x8::load(&additive.sx[i..]),
            F32x8::load(&additive.sy[i..]),
            F32x8::load(&additive.sz[i..]),
        );
        // Preserve negative (mirrored) reference scales and treat near-zero as identity delta.
        let safe_scale = |b: F32x8, a: F32x8, r: F32x8| {
            let valid = eps.le(r.lt(zero).select(-r, r));
            let ratio = valid.select(a / valid.select(r, one), one);
            b * (one + (ratio - one) * wt)
        };
        safe_scale(bsx, asx, rsx).store(&mut out.sx[i..]);
        safe_scale(bsy, asy, rsy).store(&mut out.sy[i..]);
        safe_scale(bsz, asz, rsz).store(&mut out.sz[i..]);
        i += 8;
    }
    let m = base.morphs.len().min(additive.morphs.len()).min(reference.morphs.len()).min(out.morphs.len());
    for k in 0..m {
        out.morphs[k] = base.morphs[k] + (additive.morphs[k] - reference.morphs[k]) * weight;
    }
}

/// Per-character request for batched 3-clip evaluation.
#[derive(Clone, Copy, Debug)]
pub struct BlendJob3 {
    pub clip_a: usize,
    pub clip_b: usize,
    pub clip_c: usize,
    pub time_a: f32,
    pub time_b: f32,
    pub time_c: f32,
    pub weight_a: f32,
    pub weight_b: f32,
    pub weight_c: f32,
}

/// Evaluates `jobs` in parallel across `pool`, writing each blended result into `out_poses`.
/// `scratch` must contain at least `jobs.len() * 3` pre-allocated poses.
pub fn evaluate_blended_batch(
    pool: &Pool,
    clips: &[CompressedClip],
    jobs: &[BlendJob3],
    out_poses: &mut [Pose],
    scratch: &mut [Pose],
) -> Result<(), AnimError> {
    let n = jobs.len();
    if n > out_poses.len() || n > scratch.len() / 3 {
        return Err(AnimError::new("insufficient pose buffers"));
    }
    if jobs.iter().any(|j| j.clip_a.max(j.clip_b).max(j.clip_c) >= clips.len()) {
        return Err(AnimError::new("invalid clip index"));
    }
    if n == 0 {
        return Ok(());
    }
    let grain = (n / (pool.threads() * 4).max(1)).clamp(8, 64);
    let out_ptr = Ptr(out_poses.as_mut_ptr());
    let scr_ptr = Ptr(scratch.as_mut_ptr());
    pool.run(n, grain, &|range| {
        for i in range {
            let job = jobs[i];
            // Sound because each index `i` writes exclusively to its own pose and scratch triple.
            unsafe {
                let pa = &mut *scr_ptr.get().add(i * 3);
                let pb = &mut *scr_ptr.get().add(i * 3 + 1);
                let pc = &mut *scr_ptr.get().add(i * 3 + 2);
                let dst = &mut *out_ptr.get().add(i);
                clips[job.clip_a].sample_into(job.time_a, true, pa);
                clips[job.clip_b].sample_into(job.time_b, true, pb);
                clips[job.clip_c].sample_into(job.time_c, true, pc);
                blend_three(pa, pb, pc, job.weight_a, job.weight_b, job.weight_c, dst);
            }
        }
    });
    Ok(())
}

struct Ptr<T>(*mut T);
unsafe impl<T: Send> Sync for Ptr<T> {}
unsafe impl<T: Send> Send for Ptr<T> {}
impl<T> Ptr<T> {
    fn get(&self) -> *mut T {
        self.0
    }
}
