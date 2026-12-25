//! Lossy clip compression bounded in millimetres at the skin, with 8-joint SoA batch sampling.
use crate::clip::{wrap_time, Clip, ClipEvent, JointTrack, QuatTrack, ScalarTrack, Vec3Track};
use crate::compress_soa::UniformSoa;
use crate::skeleton::{pad8, AnimError, Pose, Skeleton};
use aero_math::{Affine, Quat, Vec3};

/// Reported compression metrics, including worst measured skin displacement in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressionStats {
    pub raw_bytes: usize,
    pub compressed_bytes: usize,
    pub ratio: f32,
    pub max_skin_error_mm: f32,
}

#[derive(Clone, Debug)]
struct PackedVec3 {
    min: Vec3,
    extent: Vec3,
    times: Vec<u16>,
    keys: Vec<u16>,
}

impl PackedVec3 {
    fn byte_size(&self) -> usize {
        24 + self.times.len() * 2 + self.keys.len() * 2
    }
    fn is_constant(&self) -> bool {
        self.times.is_empty()
    }
    fn decode(&self, idx: usize) -> Vec3 {
        let b = idx * 3;
        let s = 1.0 / 65535.0;
        Vec3::new(
            self.min.x + self.extent.x * (self.keys[b] as f32 * s),
            self.min.y + self.extent.y * (self.keys[b + 1] as f32 * s),
            self.min.z + self.extent.z * (self.keys[b + 2] as f32 * s),
        )
    }
    fn sample(&self, t_norm: u16, frac: f32, t_f: f32) -> Vec3 {
        if self.times.is_empty() {
            return self.min;
        }
        let (lo, hi, a) = search_u16(&self.times, t_norm, frac, t_f);
        if lo == hi { self.decode(lo) } else { self.decode(lo).lerp(self.decode(hi), a) }
    }
}

#[derive(Clone, Debug)]
struct PackedQuat {
    constant: Quat,
    times: Vec<u16>,
    keys: Vec<u64>,
}

impl PackedQuat {
    fn byte_size(&self) -> usize {
        if self.times.is_empty() { 16 } else { self.times.len() * 2 + self.keys.len() * 6 }
    }
    fn is_constant(&self) -> bool {
        self.times.is_empty()
    }
    fn sample(&self, t_norm: u16, frac: f32, t_f: f32) -> Quat {
        if self.times.is_empty() {
            return self.constant;
        }
        let (lo, hi, a) = search_u16(&self.times, t_norm, frac, t_f);
        if lo == hi {
            unpack_quat48(self.keys[lo])
        } else {
            unpack_quat48(self.keys[lo]).nlerp(unpack_quat48(self.keys[hi]), a)
        }
    }
}

fn search_u16(times: &[u16], t_norm: u16, frac: f32, t_f: f32) -> (usize, usize, f32) {
    let n = times.len();
    if n <= 1 || t_norm <= times[0] {
        return (0, 0, 0.0);
    }
    if t_norm >= times[n - 1] {
        return (n - 1, n - 1, 0.0);
    }
    let (mut lo, mut hi) = (0usize, n - 1);
    while hi - lo > 1 {
        let mid = (lo + hi) >> 1;
        if times[mid] <= t_norm { lo = mid } else { hi = mid }
    }
    let (t0, t1) = (times[lo] as f32 * frac, times[hi] as f32 * frac);
    let span = t1 - t0;
    (lo, hi, if span > 1e-8 { ((t_f - t0) / span).clamp(0.0, 1.0) } else { 0.0 })
}

fn pack_quat48(q: Quat) -> u64 {
    let q = q.normalize();
    let arr = [q.x, q.y, q.z, q.w];
    let mut max_i = 0usize;
    for i in 1..4 {
        if arr[i].abs() > arr[max_i].abs() { max_i = i; }
    }
    let sign = if arr[max_i] < 0.0 { -1.0 } else { 1.0 };
    let (mut bits, mut shift) = ((max_i as u64) << 45, 0u32);
    for (i, &c) in arr.iter().enumerate() {
        if i == max_i { continue; }
        let norm = ((c * sign) / std::f32::consts::FRAC_1_SQRT_2).clamp(-1.0, 1.0);
        // Even range 0..=32766 lets exact 0.0 land on the center bucket 16383 with zero bias.
        bits |= (((norm * 0.5 + 0.5) * 32766.0).round() as u64).min(32766) << shift;
        shift += 15;
    }
    bits
}

fn unpack_quat48(bits: u64) -> Quat {
    let max_i = ((bits >> 45) & 3) as usize;
    let (mut arr, mut sum_sq, mut shift) = ([0.0f32; 4], 0.0f32, 0u32);
    for (i, slot) in arr.iter_mut().enumerate() {
        if i == max_i { continue; }
        let v = (((bits >> shift) & 0x7fff) as f32 * (2.0 / 32766.0) - 1.0)
            * std::f32::consts::FRAC_1_SQRT_2;
        *slot = v;
        sum_sq += v * v;
        shift += 15;
    }
    arr[max_i] = (1.0 - sum_sq).max(0.0).sqrt();
    Quat::new(arr[0], arr[1], arr[2], arr[3])
}

#[derive(Clone, Debug)]
struct PackedJoint { pos: PackedVec3, rot: PackedQuat, scale: PackedVec3 }

#[derive(Clone, Debug)]
struct PackedMorph { morph_index: usize, min: f32, extent: f32, times: Vec<u16>, keys: Vec<u16> }

impl PackedMorph {
    fn byte_size(&self) -> usize { 12 + self.times.len() * 2 + self.keys.len() * 2 }
    fn sample(&self, t_norm: u16, frac: f32, t_f: f32) -> f32 {
        if self.times.is_empty() { return self.min; }
        let (lo, hi, a) = search_u16(&self.times, t_norm, frac, t_f);
        let s = 1.0 / 65535.0;
        let v0 = self.min + self.extent * (self.keys[lo] as f32 * s);
        let v1 = self.min + self.extent * (self.keys[hi] as f32 * s);
        v0 + (v1 - v0) * a
    }
}

/// Compressed clip storing quantized reduced keys and an optional fast SoA batch cache.
#[derive(Clone, Debug)]
pub struct CompressedClip {
    pub name: String,
    pub duration: f32,
    pub joint_count: usize,
    pub morph_count: usize,
    pub root_joint: Option<u32>,
    pub events: Vec<ClipEvent>,
    batch_animated: Vec<u8>,
    const_pose: Pose,
    joints: Vec<PackedJoint>,
    morphs: Vec<PackedMorph>,
    pub stats: CompressionStats,
    fast_soa: Option<UniformSoa>,
}

fn quat_err(a: Quat, b: Quat) -> f32 {
    // Chord length avoids the acos(1 - eps) precision collapse in f32 below ~1e-3 rad.
    let s = if a.dot(b) < 0.0 { -1.0 } else { 1.0 };
    let (dx, dy, dz) = (a.x - b.x * s, a.y - b.y * s, a.z - b.z * s);
    let dw = a.w - b.w * s;
    let half = ((dx * dx + dy * dy + dz * dz + dw * dw).sqrt() * 0.5).clamp(0.0, 1.0);
    2.0 * aero_math::asin(half)
}

fn reduce_vec3(track: &Vec3Track, default: Vec3, duration: f32, tol_m: f32) -> PackedVec3 {
    if track.values.is_empty() {
        return PackedVec3 { min: default, extent: Vec3::ZERO, times: vec![], keys: vec![] };
    }
    let first = track.values[0];
    if track.values.len() == 1 || track.values.iter().all(|&v| (v - first).length() <= tol_m) {
        return PackedVec3 { min: first, extent: Vec3::ZERO, times: vec![], keys: vec![] };
    }
    let mut keep = vec![false; track.values.len()];
    keep[0] = true;
    keep[track.values.len() - 1] = true;
    rdp_vec3(&track.times, &track.values, 0, track.values.len() - 1, tol_m, &mut keep);
    let (mut min_v, mut max_v) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for (i, &k) in keep.iter().enumerate() {
        if k { min_v = min_v.min(track.values[i]); max_v = max_v.max(track.values[i]); }
    }
    let extent = (max_v - min_v).max(Vec3::ZERO);
    let inv_dur = if duration > 0.0 { 65535.0 / duration } else { 0.0 };
    let (mut times, mut keys) = (Vec::new(), Vec::new());
    let q = |v: f32, lo: f32, ext: f32| {
        if ext > 1e-9 { ((v - lo) / ext * 65535.0).round().clamp(0.0, 65535.0) as u16 } else { 0 }
    };
    for (i, &k) in keep.iter().enumerate() {
        if !k { continue; }
        times.push((track.times[i] * inv_dur).round().clamp(0.0, 65535.0) as u16);
        let v = track.values[i];
        keys.push(q(v.x, min_v.x, extent.x));
        keys.push(q(v.y, min_v.y, extent.y));
        keys.push(q(v.z, min_v.z, extent.z));
    }
    PackedVec3 { min: min_v, extent, times, keys }
}

fn rdp_vec3(times: &[f32], vals: &[Vec3], lo: usize, hi: usize, tol: f32, keep: &mut [bool]) {
    if hi <= lo + 1 { return; }
    let (span, mut best_i, mut best_err) = (times[hi] - times[lo], lo, tol);
    for i in (lo + 1)..hi {
        let a = if span > 1e-8 { (times[i] - times[lo]) / span } else { 0.0 };
        let err = (vals[i] - vals[lo].lerp(vals[hi], a)).length();
        if err > best_err { best_err = err; best_i = i; }
    }
    if best_i != lo {
        keep[best_i] = true;
        rdp_vec3(times, vals, lo, best_i, tol, keep);
        rdp_vec3(times, vals, best_i, hi, tol, keep);
    }
}

fn reduce_quat(track: &QuatTrack, default: Quat, duration: f32, tol_rad: f32) -> PackedQuat {
    if track.values.is_empty() {
        return PackedQuat { constant: default.normalize(), times: vec![], keys: vec![] };
    }
    let first = track.values[0].normalize();
    if track.values.len() == 1 || track.values.iter().all(|&q| quat_err(first, q.normalize()) <= tol_rad) {
        return PackedQuat { constant: first, times: vec![], keys: vec![] };
    }
    let mut keep = vec![false; track.values.len()];
    keep[0] = true;
    keep[track.values.len() - 1] = true;
    rdp_quat(&track.times, &track.values, 0, track.values.len() - 1, tol_rad, &mut keep);
    let inv_dur = if duration > 0.0 { 65535.0 / duration } else { 0.0 };
    let (mut times, mut keys) = (Vec::new(), Vec::new());
    for (i, &k) in keep.iter().enumerate() {
        if k {
            times.push((track.times[i] * inv_dur).round().clamp(0.0, 65535.0) as u16);
            keys.push(pack_quat48(track.values[i]));
        }
    }
    PackedQuat { constant: first, times, keys }
}

fn rdp_quat(times: &[f32], vals: &[Quat], lo: usize, hi: usize, tol: f32, keep: &mut [bool]) {
    if hi <= lo + 1 { return; }
    let (span, q0, q1) = (times[hi] - times[lo], vals[lo].normalize(), vals[hi].normalize());
    let (mut best_i, mut best_err) = (lo, tol);
    for i in (lo + 1)..hi {
        let a = if span > 1e-8 { (times[i] - times[lo]) / span } else { 0.0 };
        let err = quat_err(vals[i].normalize(), q0.nlerp(q1, a));
        if err > best_err { best_err = err; best_i = i; }
    }
    if best_i != lo {
        keep[best_i] = true;
        rdp_quat(times, vals, lo, best_i, tol, keep);
        rdp_quat(times, vals, best_i, hi, tol, keep);
    }
}

fn reduce_morph(idx: usize, tr: &ScalarTrack, dur: f32, tol: f32) -> PackedMorph {
    if tr.values.is_empty() {
        return PackedMorph { morph_index: idx, min: 0.0, extent: 0.0, times: vec![], keys: vec![] };
    }
    let first = tr.values[0];
    if tr.values.len() == 1 || tr.values.iter().all(|&v| (v - first).abs() <= tol) {
        return PackedMorph { morph_index: idx, min: first, extent: 0.0, times: vec![], keys: vec![] };
    }
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for &v in &tr.values { lo = lo.min(v); hi = hi.max(v); }
    let ext = (hi - lo).max(0.0);
    let inv = if dur > 0.0 { 65535.0 / dur } else { 0.0 };
    let mut times = Vec::with_capacity(tr.values.len());
    let mut keys = Vec::with_capacity(tr.values.len());
    for i in 0..tr.values.len() {
        times.push((tr.times[i] * inv).round().clamp(0.0, 65535.0) as u16);
        let q = if ext > 1e-9 { ((tr.values[i] - lo) / ext * 65535.0).round() } else { 0.0 };
        keys.push(q.clamp(0.0, 65535.0) as u16);
    }
    PackedMorph { morph_index: idx, min: lo, extent: ext, times, keys }
}

impl CompressedClip {
    /// Compresses `clip` targeting at most `max_error_mm` skin error across `skeleton`.
    pub fn compress(clip: &Clip, skeleton: &Skeleton, max_error_mm: f32) -> Result<Self, AnimError> {
        if !max_error_mm.is_finite() || max_error_mm < 0.01 {
            return Err(AnimError::new(format!("invalid max_error_mm: {max_error_mm}")));
        }
        let n = skeleton.joint_count();
        if clip.joint_count != n {
            return Err(AnimError::new(format!("clip '{}' joints {} != {n}", clip.name, clip.joint_count)));
        }
        let mut scale = 1.0f32 / (n.max(1) as f32).sqrt();
        let mut last = None;
        for _ in 0..5 {
            let mut built = Self::build_with_tol(clip, skeleton, max_error_mm * 0.001 * scale);
            let err_mm = measure_skin_error_mm(clip, &built, skeleton);
            let (raw, comp) = (clip.raw_bytes().max(1), built.compressed_bytes().max(1));
            built.stats = CompressionStats {
                raw_bytes: raw,
                compressed_bytes: comp,
                ratio: raw as f32 / comp as f32,
                max_skin_error_mm: err_mm,
            };
            if err_mm <= max_error_mm || scale < 1e-4 { return Ok(built); }
            scale *= (max_error_mm / err_mm.max(max_error_mm * 1.1)) * 0.5;
            last = Some(built);
        }
        Ok(last.unwrap())
    }

    fn build_with_tol(clip: &Clip, skeleton: &Skeleton, tol_m: f32) -> Self {
        let n = skeleton.joint_count();
        let mut track_of: Vec<Option<&JointTrack>> = vec![None; n];
        for tr in &clip.tracks { track_of[tr.joint as usize] = Some(tr); }
        let mut const_pose = skeleton.rest_soa.clone();
        let mut joints = Vec::with_capacity(n);
        let mut batch_animated = vec![0u8; pad8(n) / 8];
        for j in 0..n {
            let rest = skeleton.bind_local[j];
            let tol_rad = (tol_m / skeleton.joint_radii[j].max(0.1)).clamp(1e-5, 0.25);
            let (pos, rot, scale) = if let Some(tr) = track_of[j] {
                (
                    reduce_vec3(&tr.translation, rest.position, clip.duration, tol_m),
                    reduce_quat(&tr.rotation, rest.rotation, clip.duration, tol_rad),
                    reduce_vec3(&tr.scale, rest.scale, clip.duration, tol_rad),
                )
            } else {
                (
                    PackedVec3 { min: rest.position, extent: Vec3::ZERO, times: vec![], keys: vec![] },
                    PackedQuat { constant: rest.rotation, times: vec![], keys: vec![] },
                    PackedVec3 { min: rest.scale, extent: Vec3::ZERO, times: vec![], keys: vec![] },
                )
            };
            if pos.is_constant() {
                (const_pose.px[j], const_pose.py[j], const_pose.pz[j]) = (pos.min.x, pos.min.y, pos.min.z);
            }
            if rot.is_constant() {
                let q = rot.constant;
                const_pose.rx[j] = q.x; const_pose.ry[j] = q.y;
                const_pose.rz[j] = q.z; const_pose.rw[j] = q.w;
            }
            if scale.is_constant() {
                let s = scale.min;
                const_pose.sx[j] = s.x; const_pose.sy[j] = s.y; const_pose.sz[j] = s.z;
            }
            if !pos.is_constant() || !rot.is_constant() || !scale.is_constant() {
                batch_animated[j >> 3] |= 1u8 << (j & 7);
            }
            joints.push(PackedJoint { pos, rot, scale });
        }
        let mut morphs = Vec::with_capacity(clip.morph_tracks.len());
        for (mi, tr) in &clip.morph_tracks {
            let pm = reduce_morph(*mi, tr, clip.duration, 0.001);
            if pm.times.is_empty() && *mi < const_pose.morphs.len() { const_pose.morphs[*mi] = pm.min; }
            morphs.push(pm);
        }
        Self {
            name: clip.name.clone(), duration: clip.duration, joint_count: n,
            morph_count: clip.morph_count, root_joint: clip.root_joint, events: clip.events.clone(),
            batch_animated, const_pose, joints, morphs,
            stats: CompressionStats { raw_bytes: 0, compressed_bytes: 0, ratio: 1.0, max_skin_error_mm: 0.0 },
            fast_soa: None,
        }
    }

    pub fn compressed_bytes(&self) -> usize {
        let mut b = self.batch_animated.len();
        for j in &self.joints { b += j.pos.byte_size() + j.rot.byte_size() + j.scale.byte_size(); }
        for m in &self.morphs { b += m.byte_size(); }
        b
    }

    /// Builds a uniform-rate SoA table for fast 8-joint SIMD evaluation.
    pub fn build_fast_soa(&mut self, sample_rate_hz: f32) {
        self.fast_soa = Some(UniformSoa::from_compressed(self, sample_rate_hz));
    }

    /// Samples into `out` in 8-joint SoA batches (uses the fast SoA cache when present).
    pub fn sample_into(&self, time: f32, looping: bool, out: &mut Pose) {
        if let Some(soa) = &self.fast_soa {
            soa.sample_into(self.duration, time, looping, out);
            self.sample_morphs(wrap_time(time, self.duration, looping), out);
        } else {
            self.sample_packed(time, looping, out);
        }
    }

    pub(crate) fn sample_packed(&self, time: f32, looping: bool, out: &mut Pose) {
        let t = wrap_time(time, self.duration, looping);
        out.reset_from(&self.const_pose);
        let frac = if self.duration > 0.0 { self.duration / 65535.0 } else { 0.0 };
        let tn = if self.duration > 0.0 {
            ((t / self.duration) * 65535.0).round().clamp(0.0, 65535.0) as u16
        } else { 0 };
        let n = self.joint_count.min(out.joint_count);
        for (bi, &mask) in self.batch_animated.iter().enumerate() {
            let mut m = mask;
            while m != 0 {
                let bit = m.trailing_zeros() as usize;
                m &= m - 1;
                let j = bi * 8 + bit;
                if j >= n { break; }
                let pj = &self.joints[j];
                if !pj.pos.is_constant() {
                    let p = pj.pos.sample(tn, frac, t);
                    (out.px[j], out.py[j], out.pz[j]) = (p.x, p.y, p.z);
                }
                if !pj.rot.is_constant() {
                    let q = pj.rot.sample(tn, frac, t);
                    (out.rx[j], out.ry[j], out.rz[j], out.rw[j]) = (q.x, q.y, q.z, q.w);
                }
                if !pj.scale.is_constant() {
                    let s = pj.scale.sample(tn, frac, t);
                    (out.sx[j], out.sy[j], out.sz[j]) = (s.x, s.y, s.z);
                }
            }
        }
        self.sample_morphs(t, out);
    }

    fn sample_morphs(&self, t: f32, out: &mut Pose) {
        if self.morphs.is_empty() { return; }
        let frac = if self.duration > 0.0 { self.duration / 65535.0 } else { 0.0 };
        let tn = if self.duration > 0.0 {
            ((t / self.duration) * 65535.0).round().clamp(0.0, 65535.0) as u16
        } else { 0 };
        for m in &self.morphs {
            if m.morph_index < out.morphs.len() && !m.times.is_empty() {
                out.morphs[m.morph_index] = m.sample(tn, frac, t);
            }
        }
    }
}

/// Measures worst skin-space displacement (mm) using 0.1 m probe points around every joint.
pub fn measure_skin_error_mm(raw: &Clip, comp: &CompressedClip, skel: &Skeleton) -> f32 {
    let n = skel.joint_count();
    if n == 0 { return 0.0; }
    let samples = if raw.duration <= 0.0 { 1 } else { 33.max((raw.duration * 60.0).ceil() as usize + 1) };
    let (mut pa, mut pb) = (Pose::new(n, skel.morph_count()), Pose::new(n, skel.morph_count()));
    let (mut ma, mut mb) = (vec![Affine::IDENTITY; n], vec![Affine::IDENTITY; n]);
    let mut max_err_m = 0.0f32;
    for s in 0..samples {
        let t = if samples <= 1 { 0.0 } else { raw.duration * (s as f32 / (samples - 1) as f32) };
        raw.sample_into(&skel.rest_soa, t, false, false, &mut pa);
        comp.sample_packed(t, false, &mut pb);
        skel.compute_model(&pa, &mut ma);
        skel.compute_model(&pb, &mut mb);
        for j in 0..n {
            max_err_m = max_err_m.max((ma[j].position - mb[j].position).length());
            for off in [Vec3::X * 0.1, Vec3::Y * 0.1, Vec3::Z * 0.1] {
                max_err_m = max_err_m.max((ma[j].point(off) - mb[j].point(off)).length());
            }
        }
    }
    max_err_m * 1000.0
}
