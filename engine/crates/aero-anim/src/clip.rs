//! Animation clips with translation, rotation, scale, morph tracks, events, and root motion.
use crate::skeleton::{pad8, AnimError, Pose, Skeleton};
use aero_math::{Affine, Quat, Vec3};

pub const MAX_KEYS_PER_TRACK: usize = 100_000;

/// Timestamped gameplay event emitted when playback crosses `time`.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipEvent {
    pub time: f32,
    pub name: String,
    pub payload: f32,
}

/// Translation keyframes for one joint.
#[derive(Clone, Debug, PartialEq)]
pub struct Vec3Track {
    pub times: Vec<f32>,
    pub values: Vec<Vec3>,
}

/// Rotation keyframes for one joint, kept unit-length.
#[derive(Clone, Debug, PartialEq)]
pub struct QuatTrack {
    pub times: Vec<f32>,
    pub values: Vec<Quat>,
}

/// Scalar keyframes for one morph target weight.
#[derive(Clone, Debug, PartialEq)]
pub struct ScalarTrack {
    pub times: Vec<f32>,
    pub values: Vec<f32>,
}

/// Local animation channels for a single joint index.
#[derive(Clone, Debug, PartialEq)]
pub struct JointTrack {
    pub joint: u32,
    pub translation: Vec3Track,
    pub rotation: QuatTrack,
    pub scale: Vec3Track,
}

/// Root motion extracted over one playback interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RootMotion {
    pub delta_position: Vec3,
    pub delta_rotation: Quat,
}

impl Default for RootMotion {
    fn default() -> Self {
        Self { delta_position: Vec3::ZERO, delta_rotation: Quat::IDENTITY }
    }
}

/// Uncompressed animation clip with dense or sparse tracks, sorted events, and optional root joint.
#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    pub joint_count: usize,
    pub morph_count: usize,
    pub tracks: Vec<JointTrack>,
    /// Joint index whose motion is separated when extracting root motion, or `None`.
    pub root_joint: Option<u32>,
    pub morph_tracks: Vec<(usize, ScalarTrack)>,
    pub events: Vec<ClipEvent>,
    /// Per-joint track lookup (index into `tracks`, or `u32::MAX` if absent).
    joint_map: Vec<u32>,
}

fn validate_times(times: &[f32], values_len: usize, dur: f32, label: &str) -> Result<(), AnimError> {
    if times.len() != values_len {
        return Err(AnimError::new(format!("{label}: {} times vs {values_len} values", times.len())));
    }
    if times.len() > MAX_KEYS_PER_TRACK {
        return Err(AnimError::new(format!("{label}: too many keys ({})", times.len())));
    }
    for i in 0..times.len() {
        if !times[i].is_finite() || times[i] < 0.0 || times[i] > dur + 1e-5 {
            return Err(AnimError::new(format!("{label}: invalid key time {}", times[i])));
        }
        if i > 0 && times[i] < times[i - 1] {
            return Err(AnimError::new(format!("{label}: times not sorted at key {i}")));
        }
    }
    Ok(())
}

impl Clip {
    /// Builds and validates a clip against a joint and morph count.
    pub fn new(
        name: impl Into<String>,
        duration: f32,
        joint_count: usize,
        morph_count: usize,
        tracks: Vec<JointTrack>,
        morph_tracks: Vec<(usize, ScalarTrack)>,
        mut events: Vec<ClipEvent>,
        root_joint: Option<u32>,
    ) -> Result<Self, AnimError> {
        let name = name.into();
        if joint_count > crate::MAX_JOINTS || morph_count > crate::MAX_MORPHS {
            return Err(AnimError::new("clip exceeds rig limits"));
        }
        if !duration.is_finite() || duration < 0.0 {
            return Err(AnimError::new(format!("clip '{name}': invalid duration {duration}")));
        }
        if let Some(rj) = root_joint {
            if rj as usize >= joint_count {
                return Err(AnimError::new(format!("clip '{name}': root joint {rj} out of range")));
            }
        }
        let mut joint_map = vec![u32::MAX; pad8(joint_count)];
        for (ti, tr) in tracks.iter().enumerate() {
            if tr.joint as usize >= joint_count {
                return Err(AnimError::new(format!(
                    "clip '{name}': track joint {} >= {joint_count}",
                    tr.joint
                )));
            }
            if joint_map[tr.joint as usize] != u32::MAX {
                return Err(AnimError::new(format!(
                    "clip '{name}': duplicate track for joint {}",
                    tr.joint
                )));
            }
            validate_times(&tr.translation.times, tr.translation.values.len(), duration, "translation")?;
            validate_times(&tr.rotation.times, tr.rotation.values.len(), duration, "rotation")?;
            validate_times(&tr.scale.times, tr.scale.values.len(), duration, "scale")?;
            if tr.translation.values.iter().chain(&tr.scale.values).any(|v| !v.is_finite())
                || tr.rotation.values.iter().any(|q| !q.dot(*q).is_finite() || q.dot(*q) < 1e-12) {
                return Err(AnimError::new("invalid transform key"));
            }
            joint_map[tr.joint as usize] = ti as u32;
        }
        let mut seen_morph = vec![false; morph_count];
        for (mi, tr) in &morph_tracks {
            if *mi >= morph_count {
                return Err(AnimError::new(format!("clip '{name}': morph index {mi} >= {morph_count}")));
            }
            if seen_morph[*mi] {
                return Err(AnimError::new(format!("clip '{name}': duplicate morph track {mi}")));
            }
            seen_morph[*mi] = true;
            validate_times(&tr.times, tr.values.len(), duration, "morph")?;
            if tr.values.iter().any(|v| !v.is_finite()) {
                return Err(AnimError::new("invalid morph key"));
            }
        }
        for ev in &events {
            if !ev.time.is_finite() || ev.time < 0.0 || ev.time > duration + 1e-5 {
                return Err(AnimError::new(format!("clip '{name}': event '{}' time {}", ev.name, ev.time)));
            }
        }
        events.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        Ok(Self {
            name,
            duration,
            joint_count,
            morph_count,
            tracks,
            root_joint,
            morph_tracks,
            events,
            joint_map,
        })
    }

    pub fn raw_bytes(&self) -> usize {
        let mut bytes = 0usize;
        for t in &self.tracks {
            bytes += t.translation.times.len() * 4 + t.translation.values.len() * 12;
            bytes += t.rotation.times.len() * 4 + t.rotation.values.len() * 16;
            bytes += t.scale.times.len() * 4 + t.scale.values.len() * 12;
        }
        for (_, m) in &self.morph_tracks {
            bytes += m.times.len() * 4 + m.values.len() * 4;
        }
        bytes
    }

    /// Samples the clip at `time` into `out`, defaulting missing channels to `rest`.
    /// When `strip_root` is true, `root_joint`'s horizontal translation is zeroed relative to t=0.
    pub fn sample_into(&self, rest: &Pose, time: f32, looping: bool, strip_root: bool, out: &mut Pose) {
        let t = wrap_time(time, self.duration, looping);
        out.reset_from(rest);
        let n = self.joint_count.min(out.joint_count);
        for tr in &self.tracks {
            let j = tr.joint as usize;
            if j >= n {
                continue;
            }
            if !tr.translation.values.is_empty() {
                let mut p = sample_vec3(&tr.translation, t);
                if strip_root && self.root_joint == Some(tr.joint) {
                    let base = tr.translation.values[0];
                    p.x = base.x;
                    p.z = base.z;
                }
                out.px[j] = p.x;
                out.py[j] = p.y;
                out.pz[j] = p.z;
            }
            if !tr.rotation.values.is_empty() {
                let mut q = sample_quat(&tr.rotation, t);
                if strip_root && self.root_joint == Some(tr.joint) {
                    let base = tr.rotation.values[0];
                    q = base;
                }
                out.rx[j] = q.x;
                out.ry[j] = q.y;
                out.rz[j] = q.z;
                out.rw[j] = q.w;
            }
            if !tr.scale.values.is_empty() {
                let s = sample_vec3(&tr.scale, t);
                out.sx[j] = s.x;
                out.sy[j] = s.y;
                out.sz[j] = s.z;
            }
        }
        for (mi, tr) in &self.morph_tracks {
            if *mi < out.morphs.len() && !tr.values.is_empty() {
                out.morphs[*mi] = sample_scalar(tr, t);
            }
        }
    }

    /// Samples a batch of 8 joints starting at `base` into `out` (useful for tests & narrow evaluation).
    pub fn sample_batch8(&self, rest: &Pose, time: f32, looping: bool, base: usize, out: &mut Pose) {
        let t = wrap_time(time, self.duration, looping);
        let end = (base + 8).min(out.padded_len());
        for j in base..end {
            let ti = if j < self.joint_map.len() { self.joint_map[j] } else { u32::MAX };
            if ti == u32::MAX || j >= self.joint_count {
                out.copy_joint_from(j, rest, j);
                continue;
            }
            let tr = &self.tracks[ti as usize];
            let p = if tr.translation.values.is_empty() {
                Vec3::new(rest.px[j], rest.py[j], rest.pz[j])
            } else {
                sample_vec3(&tr.translation, t)
            };
            let q = if tr.rotation.values.is_empty() {
                Quat::new(rest.rx[j], rest.ry[j], rest.rz[j], rest.rw[j])
            } else {
                sample_quat(&tr.rotation, t)
            };
            let s = if tr.scale.values.is_empty() {
                Vec3::new(rest.sx[j], rest.sy[j], rest.sz[j])
            } else {
                sample_vec3(&tr.scale, t)
            };
            out.set_joint(j, Affine { position: p, rotation: q, scale: s });
        }
    }

    /// Extracts root joint delta from `prev_time` to `curr_time`, accounting for loop wrap-around.
    pub fn extract_root_motion(&self, prev_time: f32, curr_time: f32, looping: bool) -> RootMotion {
        let rj = match self.root_joint {
            Some(j) => j,
            None => return RootMotion::default(),
        };
        let ti = if (rj as usize) < self.joint_map.len() { self.joint_map[rj as usize] } else { u32::MAX };
        if ti == u32::MAX {
            return RootMotion::default();
        }
        let tr = &self.tracks[ti as usize];
        let sample_root = |t: f32| {
            let p = if tr.translation.values.is_empty() {
                Vec3::ZERO
            } else {
                sample_vec3(&tr.translation, t)
            };
            let q = if tr.rotation.values.is_empty() { Quat::IDENTITY } else { sample_quat(&tr.rotation, t) };
            (p, q)
        };
        if self.duration <= 0.0 || !prev_time.is_finite() || !curr_time.is_finite() {
            return RootMotion::default();
        }
        if !looping {
            let t0 = prev_time.clamp(0.0, self.duration);
            let t1 = curr_time.clamp(0.0, self.duration);
            let (p0, q0) = sample_root(t0);
            let (p1, q1) = sample_root(t1);
            return RootMotion { delta_position: p1 - p0, delta_rotation: (q1 * q0.conjugate()).normalize() };
        }
        let (p_start, q_start) = sample_root(0.0);
        let (p_end, q_end) = sample_root(self.duration);
        let (p0, q0) = sample_root(wrap_time(prev_time, self.duration, true));
        let (p1, q1) = sample_root(wrap_time(curr_time, self.duration, true));
        let loops_0 = (prev_time / self.duration).floor() as i64;
        let loops_1 = (curr_time / self.duration).floor() as i64;
        let loop_delta = loops_1.saturating_sub(loops_0);
        let cycle_pos = p_end - p_start;
        let delta_pos = (p1 - p0) + cycle_pos * (loop_delta as f32);
        let cycle_rot = (q_end * q_start.conjugate()).normalize();
        let mut rot = (q1 * q0.conjugate()).normalize();
        // Exponentiation by squaring also handles jumps across many cycles.
        let mut cycles = loop_delta.unsigned_abs();
        let mut step = if loop_delta < 0 { cycle_rot.conjugate() } else { cycle_rot };
        while cycles != 0 {
            if cycles & 1 != 0 { rot = (step * rot).normalize(); }
            step = (step * step).normalize();
            cycles >>= 1;
        }
        RootMotion { delta_position: delta_pos, delta_rotation: rot }
    }

    /// Collects indices of events crossed between `prev_time` and `curr_time` (forward or reverse).
    pub fn collect_events(&self, prev_time: f32, curr_time: f32, looping: bool, out: &mut Vec<usize>) {
        if self.events.is_empty() || self.duration <= 0.0
            || !prev_time.is_finite() || !curr_time.is_finite()
        {
            return;
        }
        if prev_time == curr_time {
            return;
        }
        if !looping {
            let lo = prev_time.min(curr_time).max(0.0);
            let hi = prev_time.max(curr_time).min(self.duration);
            if curr_time > prev_time {
                for (i, ev) in self.events.iter().enumerate() {
                    if (ev.time >= lo && ev.time < hi)
                        || (prev_time < self.duration
                            && curr_time >= self.duration
                            && ev.time == self.duration)
                    {
                        out.push(i);
                    }
                }
            } else {
                for (i, ev) in self.events.iter().enumerate().rev() {
                    if (ev.time > lo && ev.time <= hi)
                        || (prev_time > 0.0 && curr_time <= 0.0 && ev.time == 0.0)
                    {
                        out.push(i);
                    }
                }
            }
            return;
        }
        let d = self.duration;
        let t0 = wrap_time(prev_time, d, true);
        let t1 = wrap_time(curr_time, d, true);
        let span = (curr_time - prev_time).abs();
        if span >= d {
            if curr_time > prev_time {
                for i in 0..self.events.len() {
                    out.push(i);
                }
            } else {
                for i in (0..self.events.len()).rev() {
                    out.push(i);
                }
            }
            return;
        }
        if curr_time > prev_time {
            if t1 >= t0 {
                for (i, ev) in self.events.iter().enumerate() {
                    if ev.time >= t0 && ev.time < t1 {
                        out.push(i);
                    }
                }
            } else {
                for (i, ev) in self.events.iter().enumerate() {
                    if ev.time >= t0 {
                        out.push(i);
                    }
                }
                for (i, ev) in self.events.iter().enumerate() {
                    if ev.time < t1 {
                        out.push(i);
                    }
                }
            }
        } else if t1 <= t0 {
            for (i, ev) in self.events.iter().enumerate().rev() {
                if ev.time > t1 && ev.time <= t0 {
                    out.push(i);
                }
            }
        } else {
            for (i, ev) in self.events.iter().enumerate().rev() {
                if ev.time <= t0 {
                    out.push(i);
                }
            }
            for (i, ev) in self.events.iter().enumerate().rev() {
                if ev.time > t1 {
                    out.push(i);
                }
            }
        }
    }

    /// Creates a flat clip sampled from a skeleton's bind pose with a single key per joint.
    pub fn from_rest(name: impl Into<String>, skeleton: &Skeleton) -> Self {
        let mut tracks = Vec::with_capacity(skeleton.joint_count());
        for (i, b) in skeleton.bind_local.iter().enumerate() {
            tracks.push(JointTrack {
                joint: i as u32,
                translation: Vec3Track { times: vec![0.0], values: vec![b.position] },
                rotation: QuatTrack { times: vec![0.0], values: vec![b.rotation] },
                scale: Vec3Track { times: vec![0.0], values: vec![b.scale] },
            });
        }
        let n = skeleton.joint_count();
        let joint_map: Vec<u32> = (0..pad8(n)).map(|i| if i < n { i as u32 } else { u32::MAX }).collect();
        Self {
            name: name.into(),
            duration: 0.0,
            joint_count: n,
            morph_count: skeleton.morph_count(),
            tracks,
            root_joint: None,
            morph_tracks: Vec::new(),
            events: Vec::new(),
            joint_map,
        }
    }
}

/// Wraps or clamps `time` into `[0, duration]`. Non-finite inputs return 0.
#[inline]
pub fn wrap_time(time: f32, duration: f32, looping: bool) -> f32 {
    if !time.is_finite() || !duration.is_finite() || duration <= 0.0 {
        return 0.0;
    }
    if looping {
        let r = time % duration;
        if r < 0.0 { r + duration } else { r }
    } else {
        time.clamp(0.0, duration)
    }
}

/// Finds key interval `(idx, alpha)` for `t` using binary search.
pub fn find_key(times: &[f32], t: f32) -> (usize, f32) {
    let n = times.len();
    if n <= 1 || t <= times[0] {
        return (0, 0.0);
    }
    if t >= times[n - 1] {
        return (n - 1, 0.0);
    }
    let mut lo = 0usize;
    let mut hi = n - 1;
    while hi - lo > 1 {
        let mid = (lo + hi) >> 1;
        if times[mid] <= t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let span = times[hi] - times[lo];
    let alpha = if span > 1e-8 { (t - times[lo]) / span } else { 0.0 };
    (lo, alpha)
}

pub fn sample_vec3(track: &Vec3Track, t: f32) -> Vec3 {
    let (i, a) = find_key(&track.times, t);
    if i + 1 >= track.values.len() || a == 0.0 {
        track.values[i]
    } else {
        track.values[i].lerp(track.values[i + 1], a)
    }
}

pub fn sample_quat(track: &QuatTrack, t: f32) -> Quat {
    let (i, a) = find_key(&track.times, t);
    if i + 1 >= track.values.len() || a == 0.0 {
        track.values[i].normalize()
    } else {
        track.values[i].nlerp(track.values[i + 1], a)
    }
}

pub fn sample_scalar(track: &ScalarTrack, t: f32) -> f32 {
    let (i, a) = find_key(&track.times, t);
    if i + 1 >= track.values.len() || a == 0.0 {
        track.values[i]
    } else {
        track.values[i] + (track.values[i + 1] - track.values[i]) * a
    }
}
