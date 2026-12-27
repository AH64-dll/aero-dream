//! Fast deterministic parallel position welding and mesh closure check.
use crate::types::{hash_pos_key, pos_bits};
use aero_jobs::Pool;
use aero_math::Vec3;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const BUCKETS: usize = 256;

/// Maps each vertex index to the lowest vertex index sharing its exact position (`-0.0 == +0.0`).
pub fn compute_places(positions: &[Vec3], pool: &Pool) -> Vec<u32> {
    let n = positions.len();
    if n == 0 {
        return Vec::new();
    }
    if n <= 2048 {
        let mut items: Vec<([u32; 3], u32)> = positions
            .iter()
            .enumerate()
            .map(|(i, &p)| (pos_bits(p), i as u32))
            .collect();
        items.sort_unstable();
        let mut places = vec![0u32; n];
        let (mut cur_key, mut cur_first) = items[0];
        places[cur_first as usize] = cur_first;
        for &(k, idx) in &items[1..] {
            if k != cur_key {
                cur_key = k;
                cur_first = idx;
            }
            places[idx as usize] = cur_first;
        }
        return places;
    }

    let mut bucket_of = vec![0u8; n];
    pool.slices(&mut bucket_of, 16_384, |start, slice| {
        for (i, b) in slice.iter_mut().enumerate() {
            *b = (hash_pos_key(pos_bits(positions[start + i])) >> 56) as u8;
        }
    });
    let mut counts = [0usize; BUCKETS];
    for &b in &bucket_of {
        counts[b as usize] += 1;
    }
    let mut offsets = [0usize; BUCKETS + 1];
    for i in 0..BUCKETS {
        offsets[i + 1] = offsets[i] + counts[i];
    }
    let mut write_pos = offsets;
    let mut entries = vec![([0u32; 3], 0u32); n];
    for (i, &b) in bucket_of.iter().enumerate() {
        let dst = write_pos[b as usize];
        write_pos[b as usize] += 1;
        entries[dst] = (pos_bits(positions[i]), i as u32);
    }

    // The places lie anywhere in the list, so the threads share it. Each is written once.
    let places: Vec<AtomicU32> = std::iter::repeat_with(AtomicU32::default).take(n).collect();
    pool.spans(BUCKETS, 2, &mut entries, |b| offsets[b], |_, some| {
        some.sort_unstable();
        let mut current = None;
        for &(key, index) in some.iter() {
            let first = match current {
                Some((k, first)) if k == key => first,
                _ => index,
            };
            current = Some((key, first));
            places[index as usize].store(first, Ordering::Relaxed);
        }
    });
    places.into_iter().map(|place| place.into_inner()).collect()
}

/// Checks whether every non-degenerate edge has balanced opposing half-edges.
pub fn is_closed_mesh(triangles: &[[u32; 3]], places: &[u32], pool: &Pool) -> bool {
    if triangles.is_empty() {
        return false;
    }
    let mut counts = [0usize; BUCKETS];
    for t in triangles {
        let (a, b, c) = (places[t[0] as usize], places[t[1] as usize], places[t[2] as usize]);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u != v {
                counts[edge_bucket(u.min(v), u.max(v))] += 1;
            }
        }
    }
    let total: usize = counts.iter().sum();
    if total == 0 {
        return false;
    }
    let mut offsets = [0usize; BUCKETS + 1];
    for i in 0..BUCKETS {
        offsets[i + 1] = offsets[i] + counts[i];
    }
    let mut write_pos = offsets;
    let mut edges = vec![(0u32, 0u32, 0i8); total];
    for t in triangles {
        let (a, b, c) = (places[t[0] as usize], places[t[1] as usize], places[t[2] as usize]);
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u != v {
                let (lo, hi, sign) = if u < v { (u, v, 1i8) } else { (v, u, -1i8) };
                let bi = edge_bucket(lo, hi);
                edges[write_pos[bi]] = (lo, hi, sign);
                write_pos[bi] += 1;
            }
        }
    }
    let is_open = AtomicBool::new(false);
    pool.spans(BUCKETS, 2, &mut edges, |b| offsets[b], |_, some| {
        if is_open.load(Ordering::Relaxed) {
            return;
        }
        some.sort_unstable_by_key(|&(lo, hi, _)| (lo, hi));
        if some.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)).any(|same| same.iter().map(|e| i32::from(e.2)).sum::<i32>() != 0) {
            is_open.store(true, Ordering::Relaxed);
        }
    });
    !is_open.into_inner()
}

#[inline]
fn edge_bucket(lo: u32, hi: u32) -> usize {
    let mut h = (lo as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= (hi as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((h ^ (h >> 32)) & (BUCKETS as u64 - 1)) as usize
}
