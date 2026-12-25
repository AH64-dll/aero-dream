//! Compact animation clip encoding & sampling helpers for `AMOD`.
use crate::amod::{CookedChannel, CookedClip, CookedModelData};
use aero_math::Vec4;
use aero_model::AnimValues;

pub(crate) fn encode_anim_values(vals: &AnimValues, is_smooth: bool, out: &mut Vec<u8>) -> u8 {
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
            if is_smooth {
                // Slopes aren't turns, so they can't be packed like them.
                for q in list {
                    for f in [q.x, q.y, q.z, q.w] {
                        out.extend_from_slice(&f.to_le_bytes());
                    }
                }
                return 3;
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

/// The value of a channel at a time: three numbers for a place or a scale, four for a turn, one for each morph weight.
/// Gives how many there are.
pub(crate) fn sample_into(data: &CookedModelData, clip: &CookedClip, ch: &CookedChannel, time: f32, out: &mut Vec<f32>) -> Option<usize> {
    out.clear();
    let times = data.clip_times().get(ch.times_off as usize..(ch.times_off + ch.key_count) as usize)?;
    let vals = data.clip_vals().get(ch.vals_off as usize..(ch.vals_off + ch.val_bytes) as usize)?;
    let last = times.len().checked_sub(1)?;
    let at = if clip.duration > 1e-6 { (time / clip.duration).clamp(0.0, 1.0) * 65535.0 } else { 0.0 };
    // Stored times are rounded, to a little later for some. A step belongs to its key's time already, so the asked
    // time is rounded in just the same way.
    let is_step = ch.interp == 1 && clip.duration > 1e-6;
    let at = if is_step { (time * (65535.0 / clip.duration)).round().clamp(0.0, 65535.0) } else { at };
    // The last key that isn't later.
    let first = times.partition_point(|t| *t as f32 <= at).saturating_sub(1);
    let next = (first + 1).min(last);
    let span = times[next] as f32 - times[first] as f32;
    let part = if span > 0.0 && ch.interp != 1 { ((at - times[first] as f32) / span).clamp(0.0, 1.0) } else { 0.0 };
    // Smooth curves have a slope before and one after each value.
    let per_key = if ch.interp == 2 { 3 } else { 1 };
    let is_turn = ch.path == 1;
    let packed = is_turn && ch.mode == 2;
    let width = match ch.path {
        0 | 2 => 3,
        1 => 4,
        _ => vals.len() / 4 / times.len() / per_key,
    };
    let read = |key: usize, which: usize, k: usize| -> Option<f32> {
        let i = key * per_key + which;
        if packed {
            return Some(unpack_q48(vals.get(i * 6..i * 6 + 6)?)?.to_array()[k]);
        }
        let o = (i * width + k) * 4;
        Some(f32::from_le_bytes(vals.get(o..o + 4)?.try_into().ok()?))
    };
    let middle = per_key / 2;
    let mut sign = 1.0;
    if is_turn && ch.interp != 2 {
        let mut dot = 0.0;
        for k in 0..4 {
            dot += read(first, middle, k)? * read(next, middle, k)?;
        }
        sign = if dot < 0.0 { -1.0 } else { 1.0 };
    }
    let seconds = span / 65535.0 * clip.duration;
    let (t, t2, t3) = (part, part * part, part * part * part);
    for k in 0..width {
        let (a, b) = (read(first, middle, k)?, read(next, middle, k)? * sign);
        out.push(if ch.interp == 2 && next != first {
            let (leaves, comes) = (read(first, 2, k)? * seconds, read(next, 0, k)? * seconds);
            a * (2.0 * t3 - 3.0 * t2 + 1.0) + leaves * (t3 - 2.0 * t2 + t) + b * (3.0 * t2 - 2.0 * t3) + comes * (t3 - t2)
        } else {
            a + (b - a) * part
        });
    }
    if is_turn {
        let q = Vec4::new(out[0], out[1], out[2], out[3]).normalize_or(Vec4::new(0.0, 0.0, 0.0, 1.0)).to_array();
        out.copy_from_slice(&q);
    }
    Some(width)
}

pub(crate) fn sample_cooked_channel(data: &CookedModelData, clip: &CookedClip, ch: &CookedChannel, time: f32) -> Option<Vec4> {
    let mut out = Vec::new();
    sample_into(data, clip, ch, time, &mut out)?;
    out.resize(4, 0.0);
    Some(Vec4::new(out[0], out[1], out[2], out[3]))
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
