//! Fast deterministic parallel position welding and mesh closure check.
use crate::types::{hash_pos_key, pos_bits};
use aero_jobs::Pool;
use aero_math::Vec3;

const BUCKETS: usize = 256;

#[derive(Clone, Copy)]
pub(crate) struct SyncPtr<T>(pub *mut T);
unsafe impl<T: Send> Sync for SyncPtr<T> {}
unsafe impl<T: Send> Send for SyncPtr<T> {}
impl<T> SyncPtr<T> {
    #[inline]
    pub fn get(&self) -> *mut T {
        self.0
    }
}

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

    let entries_ptr = SyncPtr(entries.as_mut_ptr());
    let mut places = vec![0u32; n];
    let places_ptr = SyncPtr(places.as_mut_ptr());
    pool.run(BUCKETS, 2, &|range| {
        for b in range {
            let (s, e) = (offsets[b], offsets[b + 1]);
            if s == e {
                continue;
            }
            let slice = unsafe { std::slice::from_raw_parts_mut(entries_ptr.get().add(s), e - s) };
            slice.sort_unstable();
            let (mut cur_key, mut cur_first) = slice[0];
            unsafe { *places_ptr.get().add(cur_first as usize) = cur_first };
            for &(k, idx) in &slice[1..] {
                if k != cur_key {
                    cur_key = k;
                    cur_first = idx;
                }
                unsafe { *places_ptr.get().add(idx as usize) = cur_first };
            }
        }
    });
    places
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
    let mut bucket_ok = vec![1u8; BUCKETS];
    let eptr = SyncPtr(edges.as_mut_ptr());
    pool.slices(&mut bucket_ok, 2, |start, out| {
        for (i, flag) in out.iter_mut().enumerate() {
            let b = start + i;
            let (s, e) = (offsets[b], offsets[b + 1]);
            if s == e {
                continue;
            }
            let slice = unsafe { std::slice::from_raw_parts_mut(eptr.get().add(s), e - s) };
            slice.sort_unstable_by_key(|&(lo, hi, _)| (lo, hi));
            let mut cur = (slice[0].0, slice[0].1);
            let mut sum = slice[0].2 as i32;
            for &(lo, hi, sgn) in &slice[1..] {
                if (lo, hi) != cur {
                    if sum != 0 {
                        *flag = 0;
                        return;
                    }
                    cur = (lo, hi);
                    sum = sgn as i32;
                } else {
                    sum += sgn as i32;
                }
            }
            if sum != 0 {
                *flag = 0;
            }
        }
    });
    bucket_ok.iter().all(|&f| f != 0)
}

#[inline]
fn edge_bucket(lo: u32, hi: u32) -> usize {
    let mut h = (lo as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= (hi as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    ((h ^ (h >> 32)) & (BUCKETS as u64 - 1)) as usize
}
