//! Compact animation clip encoding & sampling helpers for `AMOD`.
use crate::amod::{CookedChannel, CookedClip, CookedModelData};
use aero_math::{Vec3, Vec4};
use aero_model::AnimValues;

pub(crate) fn encode_anim_values(vals: &AnimValues, out: &mut Vec<u8>) -> u8 {
    match vals {
        AnimValues::Vec3(list) => {
            if list.len() == 1 {
                for f in [list[0].x, list[0].y, list[0].z] {
                    out.extend_from_slice(&f.to_le_bytes());
                }
                return 0;
            }
            for v in list {
                for f in [v.x, v.y, v.z] {
                    out.extend_from_slice(&f.to_le_bytes());
                }
            }
            3
        }
        AnimValues::Quat(list) => {
            if list.len() == 1 {
                let q = list[0];
                for f in [q.x, q.y, q.z, q.w] {
                    out.extend_from_slice(&f.to_le_bytes());
                }
                return 0;
            }
            // Smallest-three 48-bit packing (2+15+15+15 bits -> 6 bytes per key, ~2.7x smaller).
            for &q in list {
                let n = q.normalize();
                let a = [n.x, n.y, n.z, n.w];
                let mut best = 0usize;
                for i in 1..4 {
                    if a[i].abs() > a[best].abs() { best = i; }
                }
                let s = if a[best] < 0.0 { -1.0 } else { 1.0 };
                let mut three = [0u16; 3];
                let mut k = 0;
                for i in 0..4 {
                    if i == best { continue; }
                    let v = (a[i] * s).clamp(-0.7071068, 0.7071068);
                    three[k] = (((v / 0.7071068) * 0.5 + 0.5) * 32767.0).round() as u16;
                    k += 1;
                }
                let packed = ((best as u64) << 45)
                    | ((three[0] as u64) << 30)
                    | ((three[1] as u64) << 15)
                    | (three[2] as u64);
                out.extend_from_slice(&packed.to_le_bytes()[..6]);
            }
            2
        }
        AnimValues::Scalars(list) => {
            for &s in list {
                out.extend_from_slice(&s.to_le_bytes());
            }
            3
        }
    }
}

pub(crate) fn sample_cooked_channel(
    data: &CookedModelData,
    clip: &CookedClip,
    ch: &CookedChannel,
    time: f32,
) -> Option<Vec4> {
    let times = &data.clip_times()[ch.times_off as usize..(ch.times_off + ch.key_count) as usize];
    let vals = &data.clip_vals()[ch.vals_off as usize..(ch.vals_off + ch.val_bytes) as usize];
    if times.is_empty() {
        return None;
    }
    let norm = if clip.duration > 1e-6 {
        (time / clip.duration).clamp(0.0, 1.0) * 65535.0
    } else {
        0.0
    };
    let tn = norm.round() as u16;
    let (i0, i1, alpha) = if times.len() == 1 || tn <= times[0] {
        (0, 0, 0.0)
    } else if tn >= *times.last().unwrap() {
        (times.len() - 1, times.len() - 1, 0.0)
    } else {
        let mut lo = 0;
        let mut hi = times.len() - 1;
        while hi - lo > 1 {
            let mid = (lo + hi) >> 1;
            if times[mid] <= tn { lo = mid } else { hi = mid }
        }
        let span = (times[hi] - times[lo]) as f32;
        (lo, hi, if span > 0.0 { ((norm - times[lo] as f32) / span).clamp(0.0, 1.0) } else { 0.0 })
    };
    if ch.path == 1 && ch.mode == 2 {
        let q0 = unpack_q48(vals.get(i0 * 6..i0 * 6 + 6)?)?;
        let q1 = unpack_q48(vals.get(i1 * 6..i1 * 6 + 6)?)?;
        let d = if q0.dot(q1) < 0.0 { -1.0 } else { 1.0 };
        return Some((q0 * (1.0 - alpha) + q1 * (alpha * d)).normalize_or(Vec4::new(0.0, 0.0, 0.0, 1.0)));
    }
    if ch.path == 0 || ch.path == 2 {
        let v0 = read_v3(vals, i0 * 12)?;
        let v1 = read_v3(vals, i1 * 12)?;
        let v = v0 + (v1 - v0) * alpha;
        return Some(Vec4::new(v.x, v.y, v.z, 0.0));
    }
    if ch.path == 1 {
        let v0 = read_v4(vals, i0 * 16)?;
        let v1 = read_v4(vals, i1 * 16)?;
        return Some(v0 + (v1 - v0) * alpha);
    }
    let s0 = f32::from_le_bytes(vals.get(i0 * 4..i0 * 4 + 4)?.try_into().ok()?);
    let s1 = f32::from_le_bytes(vals.get(i1 * 4..i1 * 4 + 4)?.try_into().ok()?);
    Some(Vec4::new(s0 + (s1 - s0) * alpha, 0.0, 0.0, 0.0))
}

fn unpack_q48(b: &[u8]) -> Option<Vec4> {
    let mut raw = [0u8; 8];
    raw[..6].copy_from_slice(b.get(..6)?);
    let p = u64::from_le_bytes(raw);
    let best = ((p >> 45) & 3) as usize;
    let inv = 0.7071068 / 32767.0;
    let c = [
        ((((p >> 30) & 32767) as f32) * inv * 2.0) - 0.7071068,
        ((((p >> 15) & 32767) as f32) * inv * 2.0) - 0.7071068,
        (((p & 32767) as f32) * inv * 2.0) - 0.7071068,
    ];
    let missing = (1.0 - (c[0] * c[0] + c[1] * c[1] + c[2] * c[2])).max(0.0).sqrt();
    let mut q = [0.0f32; 4];
    let mut k = 0;
    for i in 0..4 {
        if i == best { q[i] = missing; } else { q[i] = c[k]; k += 1; }
    }
    Some(Vec4::from_array(q))
}

fn read_v3(b: &[u8], o: usize) -> Option<Vec3> {
    let f = |k: usize| Some(f32::from_le_bytes(b.get(o + k..o + k + 4)?.try_into().ok()?));
    Some(Vec3::new(f(0)?, f(4)?, f(8)?))
}
fn read_v4(b: &[u8], o: usize) -> Option<Vec4> {
    let f = |k: usize| Some(f32::from_le_bytes(b.get(o + k..o + k + 4)?.try_into().ok()?));
    Some(Vec4::new(f(0)?, f(4)?, f(8)?, f(12)?))
}
