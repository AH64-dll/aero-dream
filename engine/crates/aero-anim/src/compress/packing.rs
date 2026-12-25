//! Variable precision vector and smallest-three quaternion encodings.
use aero_math::{Quat, Vec3};
pub(super) fn encode_vec3(v: Vec3, min: Vec3, ext: Vec3, bits: u8, out: &mut Vec<u8>) {
    let max_q = match bits {
        8 => 255.0f32,
        12 => 4095.0,
        _ => 65535.0,
    };
    let q = |val: f32, lo: f32, e: f32| {
        if e > 1e-9 {
            ((val - lo) / e * max_q).round().clamp(0.0, max_q) as u16
        } else {
            0
        }
    };
    let (qx, qy, qz) = (q(v.x, min.x, ext.x), q(v.y, min.y, ext.y), q(v.z, min.z, ext.z));
    match bits {
        8 => {
            out.push(qx as u8);
            out.push(qy as u8);
            out.push(qz as u8);
        }
        12 => {
            // Pack three 12-bit channels into 5 bytes.
            let packed = (qx as u64) | ((qy as u64) << 12) | ((qz as u64) << 24);
            for s in 0..5 {
                out.push(((packed >> (s * 8)) & 0xff) as u8);
            }
        }
        _ => {
            out.extend_from_slice(&qx.to_le_bytes());
            out.extend_from_slice(&qy.to_le_bytes());
            out.extend_from_slice(&qz.to_le_bytes());
        }
    }
}

pub(super) fn decode_vec3(data: &[u8], idx: usize, bits: u8, min: Vec3, ext: Vec3) -> Vec3 {
    let (qx, qy, qz, inv) = match bits {
        8 => {
            let b = idx * 3;
            (
                data[b] as f32,
                data[b + 1] as f32,
                data[b + 2] as f32,
                1.0 / 255.0,
            )
        }
        12 => {
            let b = idx * 5;
            let mut p = 0u64;
            for s in 0..5 {
                p |= (data[b + s] as u64) << (s * 8);
            }
            (
                (p & 0xfff) as f32,
                ((p >> 12) & 0xfff) as f32,
                ((p >> 24) & 0xfff) as f32,
                1.0 / 4095.0,
            )
        }
        _ => {
            let b = idx * 6;
            let x = u16::from_le_bytes([data[b], data[b + 1]]) as f32;
            let y = u16::from_le_bytes([data[b + 2], data[b + 3]]) as f32;
            let z = u16::from_le_bytes([data[b + 4], data[b + 5]]) as f32;
            (x, y, z, 1.0 / 65535.0)
        }
    };
    Vec3::new(
        min.x + ext.x * qx * inv,
        min.y + ext.y * qy * inv,
        min.z + ext.z * qz * inv,
    )
}

pub(super) fn pack_quat(q: Quat, bits: u8, out: &mut Vec<u8>) {
    let q = q.normalize();
    let arr = [q.x, q.y, q.z, q.w];
    let mut max_i = 0usize;
    for i in 1..4 {
        if arr[i].abs() > arr[max_i].abs() {
            max_i = i;
        }
    }
    let sign = if arr[max_i] < 0.0 { -1.0 } else { 1.0 };
    // Even bucket counts keep exact 0.0 bias-free at the midpoint.
    let (cbits, max_q, bytes) = match bits {
        24 => (7u32, 126.0f32, 3usize),
        32 => (10u32, 1022.0f32, 4usize),
        64 => (20u32, 1048574.0f32, 8usize),
        _ => (15u32, 32766.0f32, 6usize),
    };
    let mut packed = (max_i as u64) << (cbits * 3);
    let mut shift = 0u32;
    for (i, &c) in arr.iter().enumerate() {
        if i == max_i {
            continue;
        }
        let norm = ((c * sign) / std::f32::consts::FRAC_1_SQRT_2).clamp(-1.0, 1.0);
        packed |= (((norm * 0.5 + 0.5) * max_q).round() as u64).min(max_q as u64) << shift;
        shift += cbits;
    }
    for s in 0..bytes {
        out.push(((packed >> (s * 8)) & 0xff) as u8);
    }
}

pub(super) fn unpack_quat(data: &[u8], idx: usize, bits: u8) -> Quat {
    let (cbits, max_q, bytes, mask) = match bits {
        24 => (7u32, 126.0f32, 3usize, 0x7fu64),
        32 => (10u32, 1022.0f32, 4usize, 0x3ffu64),
        64 => (20u32, 1048574.0f32, 8usize, 0xfffffu64),
        _ => (15u32, 32766.0f32, 6usize, 0x7fffu64),
    };
    let b = idx * bytes;
    let mut packed = 0u64;
    for s in 0..bytes {
        packed |= (data[b + s] as u64) << (s * 8);
    }
    let max_i = ((packed >> (cbits * 3)) & 3) as usize;
    let (mut arr, mut sum_sq, mut shift) = ([0.0f32; 4], 0.0f32, 0u32);
    for (i, slot) in arr.iter_mut().enumerate() {
        if i == max_i {
            continue;
        }
        let v = (((packed >> shift) & mask) as f32 * (2.0 / max_q) - 1.0) * std::f32::consts::FRAC_1_SQRT_2;
        *slot = v;
        sum_sq += v * v;
        shift += cbits;
    }
    arr[max_i] = (1.0 - sum_sq).max(0.0).sqrt();
    Quat::new(arr[0], arr[1], arr[2], arr[3])
}
