//! Adaptive clip compression: zero-byte constants, linear tracks, variable bit depth, SoA batches.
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
enum Vec3Mode {
    Constant,
    Linear { a: Vec3, b: Vec3 },
    Keys { min: Vec3, extent: Vec3, bits: u8, times: Vec<u16>, data: Vec<u8> },
}

impl Vec3Mode {
    fn is_constant(&self) -> bool { matches!(self, Self::Constant) }
    fn byte_size(&self) -> usize {
        match self {
            Self::Constant => 0,
            Self::Linear { .. } => 24,
            Self::Keys { times, data, .. } => 25 + times.len() * 2 + data.len(),
        }
    }
    fn sample(&self, fallback: Vec3, t_norm: u16, frac: f32, t_f: f32, dur: f32) -> Vec3 {
        match self {
            Self::Constant => fallback,
            Self::Linear { a, b } => {
                let u = if dur > 1e-6 { (t_f / dur).clamp(0.0, 1.0) } else { 0.0 };
                a.lerp(*b, u)
            }
            Self::Keys { min, extent, bits, times, data } => {
                let (lo, hi, a) = search_u16(times, t_norm, frac, t_f);
                let v0 = decode_vec3(data, lo, *bits, *min, *extent);
                if lo == hi { v0 } else { v0.lerp(decode_vec3(data, hi, *bits, *min, *extent), a) }
            }
        }
    }
}

#[derive(Clone, Debug)]
enum QuatMode {
    Constant,
    Linear { a: Quat, b: Quat },
    Keys { bits: u8, times: Vec<u16>, data: Vec<u8> },
}

impl QuatMode {
    fn is_constant(&self) -> bool { matches!(self, Self::Constant) }
    fn byte_size(&self) -> usize {
        match self {
            Self::Constant => 0,
            Self::Linear { .. } => 12,
            Self::Keys { times, data, .. } => 1 + times.len() * 2 + data.len(),
        }
    }
    fn sample(&self, fallback: Quat, t_norm: u16, frac: f32, t_f: f32, dur: f32) -> Quat {
        match self {
            Self::Constant => fallback,
            Self::Linear { a, b } => {
                let u = if dur > 1e-6 { (t_f / dur).clamp(0.0, 1.0) } else { 0.0 };
                a.nlerp(*b, u)
            }
            Self::Keys { bits, times, data } => {
                let (lo, hi, a) = search_u16(times, t_norm, frac, t_f);
                let q0 = unpack_quat(data, lo, *bits);
                if lo == hi { q0 } else { q0.nlerp(unpack_quat(data, hi, *bits), a) }
            }
        }
    }
}

fn search_u16(times: &[u16], t_norm: u16, frac: f32, t_f: f32) -> (usize, usize, f32) {
    let n = times.len();
    if n <= 1 || t_norm <= times[0] { return (0, 0, 0.0); }
    if t_norm >= times[n - 1] { return (n - 1, n - 1, 0.0); }
    let (mut lo, mut hi) = (0usize, n - 1);
    while hi - lo > 1 {
        let mid = (lo + hi) >> 1;
        if times[mid] <= t_norm { lo = mid } else { hi = mid }
    }
    let (t0, t1) = (times[lo] as f32 * frac, times[hi] as f32 * frac);
    let span = t1 - t0;
    (lo, hi, if span > 1e-8 { ((t_f - t0) / span).clamp(0.0, 1.0) } else { 0.0 })
}

fn encode_vec3(v: Vec3, min: Vec3, ext: Vec3, bits: u8, out: &mut Vec<u8>) {
    let max_q = match bits { 8 => 255.0f32, 12 => 4095.0, _ => 65535.0 };
    let q = |val: f32, lo: f32, e: f32| {
        if e > 1e-9 { ((val - lo) / e * max_q).round().clamp(0.0, max_q) as u16 } else { 0 }
    };
    let (qx, qy, qz) = (q(v.x, min.x, ext.x), q(v.y, min.y, ext.y), q(v.z, min.z, ext.z));
    match bits {
        8 => { out.push(qx as u8); out.push(qy as u8); out.push(qz as u8); }
        12 => {
            // Pack three 12-bit channels into 5 bytes.
            let packed = (qx as u64) | ((qy as u64) << 12) | ((qz as u64) << 24);
            for s in 0..5 { out.push(((packed >> (s * 8)) & 0xff) as u8); }
        }
        _ => {
            out.extend_from_slice(&qx.to_le_bytes());
            out.extend_from_slice(&qy.to_le_bytes());
            out.extend_from_slice(&qz.to_le_bytes());
        }
    }
}

fn decode_vec3(data: &[u8], idx: usize, bits: u8, min: Vec3, ext: Vec3) -> Vec3 {
    let (qx, qy, qz, inv) = match bits {
        8 => {
            let b = idx * 3;
            (data[b] as f32, data[b + 1] as f32, data[b + 2] as f32, 1.0 / 255.0)
        }
        12 => {
            let b = idx * 5;
            let mut p = 0u64;
            for s in 0..5 { p |= (data[b + s] as u64) << (s * 8); }
            ((p & 0xfff) as f32, ((p >> 12) & 0xfff) as f32, ((p >> 24) & 0xfff) as f32, 1.0 / 4095.0)
        }
        _ => {
            let b = idx * 6;
            let x = u16::from_le_bytes([data[b], data[b + 1]]) as f32;
            let y = u16::from_le_bytes([data[b + 2], data[b + 3]]) as f32;
            let z = u16::from_le_bytes([data[b + 4], data[b + 5]]) as f32;
            (x, y, z, 1.0 / 65535.0)
        }
    };
    Vec3::new(min.x + ext.x * qx * inv, min.y + ext.y * qy * inv, min.z + ext.z * qz * inv)
}

fn pack_quat(q: Quat, bits: u8, out: &mut Vec<u8>) {
    let q = q.normalize();
    let arr = [q.x, q.y, q.z, q.w];
    let mut max_i = 0usize;
    for i in 1..4 {
        if arr[i].abs() > arr[max_i].abs() { max_i = i; }
    }
    let sign = if arr[max_i] < 0.0 { -1.0 } else { 1.0 };
    // Even bucket counts keep exact 0.0 bias-free at the midpoint.
    let (cbits, max_q, bytes) = match bits {
        24 => (7u32, 126.0f32, 3usize),
        32 => (10u32, 1022.0f32, 4usize),
        _ => (15u32, 32766.0f32, 6usize),
    };
    let mut packed = (max_i as u64) << (cbits * 3);
    let mut shift = 0u32;
    for (i, &c) in arr.iter().enumerate() {
        if i == max_i { continue; }
        let norm = ((c * sign) / std::f32::consts::FRAC_1_SQRT_2).clamp(-1.0, 1.0);
        packed |= (((norm * 0.5 + 0.5) * max_q).round() as u64).min(max_q as u64) << shift;
        shift += cbits;
    }
    for s in 0..bytes { out.push(((packed >> (s * 8)) & 0xff) as u8); }
}

fn unpack_quat(data: &[u8], idx: usize, bits: u8) -> Quat {
    let (cbits, max_q, bytes, mask) = match bits {
        24 => (7u32, 126.0f32, 3usize, 0x7fu64),
        32 => (10u32, 1022.0f32, 4usize, 0x3ffu64),
        _ => (15u32, 32766.0f32, 6usize, 0x7fffu64),
    };
    let b = idx * bytes;
    let mut packed = 0u64;
    for s in 0..bytes { packed |= (data[b + s] as u64) << (s * 8); }
    let max_i = ((packed >> (cbits * 3)) & 3) as usize;
    let (mut arr, mut sum_sq, mut shift) = ([0.0f32; 4], 0.0f32, 0u32);
    for (i, slot) in arr.iter_mut().enumerate() {
        if i == max_i { continue; }
        let v = (((packed >> shift) & mask) as f32 * (2.0 / max_q) - 1.0)
            * std::f32::consts::FRAC_1_SQRT_2;
        *slot = v;
        sum_sq += v * v;
        shift += cbits;
    }
    arr[max_i] = (1.0 - sum_sq).max(0.0).sqrt();
    Quat::new(arr[0], arr[1], arr[2], arr[3])
}

#[derive(Clone, Debug)]
struct PackedJoint { pos: Vec3Mode, rot: QuatMode, scale: Vec3Mode }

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

/// Compressed clip storing zero-byte constants, linear tracks, variable-bit keys, and SoA cache.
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
    /// Only animated joints are stored; index lookup maps joint -> entry in `joints`.
    joints: Vec<PackedJoint>,
    joint_lookup: Vec<u16>,
    morphs: Vec<PackedMorph>,
    pub stats: CompressionStats,
    fast_soa: Option<UniformSoa>,
}

fn quat_err(a: Quat, b: Quat) -> f32 {
    let s = if a.dot(b) < 0.0 { -1.0 } else { 1.0 };
    let (dx, dy, dz) = (a.x - b.x * s, a.y - b.y * s, a.z - b.z * s);
    let dw = a.w - b.w * s;
    let half = ((dx * dx + dy * dy + dz * dz + dw * dw).sqrt() * 0.5).clamp(0.0, 1.0);
    2.0 * aero_math::asin(half)
}

fn reduce_vec3(track: &Vec3Track, default: Vec3, duration: f32, tol_m: f32) -> (Vec3, Vec3Mode) {
    if track.values.is_empty() { return (default, Vec3Mode::Constant); }
    let first = track.values[0];
    if track.values.len() == 1 || track.values.iter().all(|&v| (v - first).length() <= tol_m) {
        return (first, Vec3Mode::Constant);
    }
    let last = track.values[track.values.len() - 1];
    if duration > 1e-6 {
        let mut linear = true;
        for i in 1..(track.values.len() - 1) {
            let u = (track.times[i] / duration).clamp(0.0, 1.0);
            if (track.values[i] - first.lerp(last, u)).length() > tol_m {
                linear = false; break;
            }
        }
        if linear { return (first, Vec3Mode::Linear { a: first, b: last }); }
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
    let max_ext = extent.max_element();
    // Choose fewest bits per component whose worst quantization step stays below tolerance / 2.
    let bits = if max_ext / 255.0 <= tol_m * 0.5 {
        8
    } else if max_ext / 4095.0 <= tol_m * 0.5 {
        12
    } else {
        16
    };
    let inv_dur = if duration > 0.0 { 65535.0 / duration } else { 0.0 };
    let (mut times, mut data) = (Vec::new(), Vec::new());
    for (i, &k) in keep.iter().enumerate() {
        if !k { continue; }
        times.push((track.times[i] * inv_dur).round().clamp(0.0, 65535.0) as u16);
        encode_vec3(track.values[i], min_v, extent, bits, &mut data);
    }
    (first, Vec3Mode::Keys { min: min_v, extent, bits, times, data })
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

fn reduce_quat(track: &QuatTrack, default: Quat, duration: f32, tol_rad: f32) -> (Quat, QuatMode) {
    if track.values.is_empty() { return (default.normalize(), QuatMode::Constant); }
    let first = track.values[0].normalize();
    if track.values.len() == 1 || track.values.iter().all(|&q| quat_err(first, q.normalize()) <= tol_rad) {
        return (first, QuatMode::Constant);
    }
    let last = track.values[track.values.len() - 1].normalize();
    if duration > 1e-6 {
        let mut linear = true;
        for i in 1..(track.values.len() - 1) {
            let u = (track.times[i] / duration).clamp(0.0, 1.0);
            if quat_err(track.values[i].normalize(), first.nlerp(last, u)) > tol_rad {
                linear = false; break;
            }
        }
        if linear { return (first, QuatMode::Linear { a: first, b: last }); }
    }
    let mut keep = vec![false; track.values.len()];
    keep[0] = true;
    keep[track.values.len() - 1] = true;
    rdp_quat(&track.times, &track.values, 0, track.values.len() - 1, tol_rad, &mut keep);
    // Smallest-three quantization error is roughly 2 * sqrt(2) / max_q radians.
    let bits = if 0.022 <= tol_rad {
        24
    } else if 0.0028 <= tol_rad {
        32
    } else {
        48
    };
    let inv_dur = if duration > 0.0 { 65535.0 / duration } else { 0.0 };
    let (mut times, mut data) = (Vec::new(), Vec::new());
    for (i, &k) in keep.iter().enumerate() {
        if k {
            times.push((track.times[i] * inv_dur).round().clamp(0.0, 65535.0) as u16);
            pack_quat(track.values[i], bits, &mut data);
        }
    }
    (first, QuatMode::Keys { bits, times, data })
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
                raw_bytes: raw, compressed_bytes: comp,
                ratio: raw as f32 / comp as f32, max_skin_error_mm: err_mm,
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
        let mut joints = Vec::new();
        let mut joint_lookup = vec![u16::MAX; n];
        let mut batch_animated = vec![0u8; pad8(n) / 8];
        for j in 0..n {
            let rest = skeleton.bind_local[j];
            let tol_rad = (tol_m / skeleton.joint_radii[j].max(0.1)).clamp(1e-5, 0.25);
            let (cpos, pos, crot, rot, cscl, scale) = if let Some(tr) = track_of[j] {
                let (cp, pm) = reduce_vec3(&tr.translation, rest.position, clip.duration, tol_m);
                let (cr, rm) = reduce_quat(&tr.rotation, rest.rotation, clip.duration, tol_rad);
                let (cs, sm) = reduce_vec3(&tr.scale, rest.scale, clip.duration, tol_rad);
                (cp, pm, cr, rm, cs, sm)
            } else {
                (rest.position, Vec3Mode::Constant, rest.rotation, QuatMode::Constant, rest.scale, Vec3Mode::Constant)
            };
            const_pose.px[j] = cpos.x; const_pose.py[j] = cpos.y; const_pose.pz[j] = cpos.z;
            const_pose.rx[j] = crot.x; const_pose.ry[j] = crot.y;
            const_pose.rz[j] = crot.z; const_pose.rw[j] = crot.w;
            const_pose.sx[j] = cscl.x; const_pose.sy[j] = cscl.y; const_pose.sz[j] = cscl.z;
            if !pos.is_constant() || !rot.is_constant() || !scale.is_constant() {
                batch_animated[j >> 3] |= 1u8 << (j & 7);
                joint_lookup[j] = joints.len() as u16;
                joints.push(PackedJoint { pos, rot, scale });
            }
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
            batch_animated, const_pose, joints, joint_lookup, morphs,
            stats: CompressionStats { raw_bytes: 0, compressed_bytes: 0, ratio: 1.0, max_skin_error_mm: 0.0 },
            fast_soa: None,
        }
    }

    pub fn compressed_bytes(&self) -> usize {
        let mut b = self.batch_animated.len();
        for j in &self.joints { b += 2 + j.pos.byte_size() + j.rot.byte_size() + j.scale.byte_size(); }
        for m in &self.morphs { b += m.byte_size(); }
        b
    }

    pub fn build_fast_soa(&mut self, sample_rate_hz: f32) {
        self.fast_soa = Some(UniformSoa::from_compressed(self, sample_rate_hz));
    }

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
                let idx = self.joint_lookup[j] as usize;
                if idx >= self.joints.len() { continue; }
                let pj = &self.joints[idx];
                if !pj.pos.is_constant() {
                    let fb = Vec3::new(self.const_pose.px[j], self.const_pose.py[j], self.const_pose.pz[j]);
                    let p = pj.pos.sample(fb, tn, frac, t, self.duration);
                    out.px[j] = p.x; out.py[j] = p.y; out.pz[j] = p.z;
                }
                if !pj.rot.is_constant() {
                    let fb = Quat::new(
                        self.const_pose.rx[j], self.const_pose.ry[j],
                        self.const_pose.rz[j], self.const_pose.rw[j],
                    );
                    let q = pj.rot.sample(fb, tn, frac, t, self.duration);
                    out.rx[j] = q.x; out.ry[j] = q.y; out.rz[j] = q.z; out.rw[j] = q.w;
                }
                if !pj.scale.is_constant() {
                    let fb = Vec3::new(self.const_pose.sx[j], self.const_pose.sy[j], self.const_pose.sz[j]);
                    let s = pj.scale.sample(fb, tn, frac, t, self.duration);
                    out.sx[j] = s.x; out.sy[j] = s.y; out.sz[j] = s.z;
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
