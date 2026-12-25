//! Deterministic parallel sweep-and-prune broadphase over body AABBs.
//!
//! Splits huge static/world proxies (floors, terrain) from regular bodies so a single
//! 200 m floor never spans the whole sort interval and serializes the sweep.

use aero_jobs::Pool;
use aero_math::Aabb;

/// Axis-aligned proxy box indexed directly by body slot.
#[derive(Clone, Copy, Debug)]
struct SapEntry {
    min_a: f32,
    max_a: f32,
    min_b: f32,
    max_b: f32,
    min_c: f32,
    max_c: f32,
    key: u32,
    body: u32,
    /// Bit 0 = active (awake dynamic or kinematic).
    flags: u8,
}

const FLAG_ACTIVE: u8 = 1;
/// Proxies whose sweep-axis span exceeds this threshold test against all active bodies directly.
const HUGE_SPAN_THRESHOLD: f32 = 24.0;
const RADIX_BITS: usize = 256;

/// Sort-key encoding that maps IEEE-754 `f32` into monotonic `u32` order.
#[inline]
fn float_key(f: f32) -> u32 {
    let u = f.to_bits();
    let mask = if (u & 0x8000_0000) != 0 { 0xFFFF_FFFF } else { 0x8000_0000 };
    u ^ mask
}

/// Reusable scratch buffers for zero-allocation parallel Sweep-and-Prune.
#[derive(Default)]
pub struct SapBroadphase {
    entries: Vec<SapEntry>,
    scratch: Vec<SapEntry>,
    huge_bodies: Vec<(u32, Aabb, bool)>,
    chunk_pairs: Vec<Vec<(u32, u32)>>,
    huge_pairs: Vec<(u32, u32)>,
    pair_scratch: Vec<(u32, u32)>,
    hist: Vec<[usize; RADIX_BITS]>,
    pair_hist_b: Vec<usize>,
    pair_hist_a: Vec<usize>,
}

impl SapBroadphase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Computes canonical deduplicated `(a, b)` candidate pairs with `a < b`.
    #[allow(clippy::too_many_arguments)]
    pub fn collect_pairs(
        &mut self,
        pool: &Pool,
        alive: &[bool],
        active_flag: &[bool],
        bounds: &[Aabb],
        out_pairs: &mut Vec<(u32, u32)>,
    ) {
        out_pairs.clear();
        let n = alive.len().min(bounds.len()).min(active_flag.len());
        if n == 0 {
            return;
        }

        // Choose sweep axis with maximum centroid variance across live bodies.
        let mut sx = 0.0f64;
        let mut sy = 0.0f64;
        let mut sz = 0.0f64;
        let mut sxx = 0.0f64;
        let mut syy = 0.0f64;
        let mut szz = 0.0f64;
        let mut count = 0usize;
        for i in 0..n {
            if !alive[i] {
                continue;
            }
            let bb = &bounds[i];
            if !bb.min.is_finite() || !bb.max.is_finite() {
                continue;
            }
            let cx = ((bb.min.x + bb.max.x) * 0.5) as f64;
            let cy = ((bb.min.y + bb.max.y) * 0.5) as f64;
            let cz = ((bb.min.z + bb.max.z) * 0.5) as f64;
            sx += cx; sy += cy; sz += cz;
            sxx += cx * cx; syy += cy * cy; szz += cz * cz;
            count += 1;
        }
        if count < 2 {
            return;
        }
        let inv_c = 1.0 / count as f64;
        let vx = sxx - sx * sx * inv_c;
        let vy = syy - sy * sy * inv_c;
        let vz = szz - sz * sz * inv_c;
        let axis = if vx >= vy && vx >= vz {
            0usize
        } else if vy >= vz {
            1usize
        } else {
            2usize
        };
        let (ax_b, ax_c) = match axis {
            0 => (2usize, 1usize),
            1 => (0usize, 2usize),
            _ => (0usize, 1usize),
        };

        // Populate regular entries and pull out oversized world proxies (floors/terrain).
        self.entries.clear();
        self.huge_bodies.clear();
        let mut active_count = 0usize;
        for i in 0..n {
            if !alive[i] {
                continue;
            }
            let bb = bounds[i];
            if !bb.min.is_finite() || !bb.max.is_finite() {
                continue;
            }
            let is_act = active_flag[i];
            if is_act {
                active_count += 1;
            }
            let min_a = bb.min[axis];
            let max_a = bb.max[axis];
            if max_a - min_a > HUGE_SPAN_THRESHOLD {
                self.huge_bodies.push((i as u32, bb, is_act));
                continue;
            }
            self.entries.push(SapEntry {
                min_a,
                max_a,
                min_b: bb.min[ax_b],
                max_b: bb.max[ax_b],
                min_c: bb.min[ax_c],
                max_c: bb.max[ax_c],
                key: float_key(min_a),
                body: i as u32,
                flags: if is_act { FLAG_ACTIVE } else { 0 },
            });
        }
        if active_count == 0 {
            return;
        }

        // Fast 4-pass LSD byte radix sort on `key` (deterministic, O(N)).
        self.radix_sort_entries();

        // Sweep regular sorted entries in parallel chunks; each writes its own pair list.
        let m = self.entries.len();
        let chunk_size = 256usize;
        let num_chunks = if m == 0 { 0 } else { (m + chunk_size - 1) / chunk_size };
        if self.chunk_pairs.len() < num_chunks {
            self.chunk_pairs.resize_with(num_chunks, Vec::new);
        }
        let entries_ref = &self.entries;
        pool.slices(&mut self.chunk_pairs[..num_chunks], 1, |start_c, out_slice| {
            for (k, pairs) in out_slice.iter_mut().enumerate() {
                pairs.clear();
                let lo = (start_c + k) * chunk_size;
                let hi = (lo + chunk_size).min(m);
                for i in lo..hi {
                    let ei = entries_ref[i];
                    let act_i = (ei.flags & FLAG_ACTIVE) != 0;
                    let max_i = ei.max_a;
                    for j in (i + 1)..m {
                        let ej = entries_ref[j];
                        if ej.min_a > max_i {
                            break;
                        }
                        if !act_i && (ej.flags & FLAG_ACTIVE) == 0 {
                            continue;
                        }
                        if ei.max_b < ej.min_b || ej.max_b < ei.min_b {
                            continue;
                        }
                        if ei.max_c < ej.min_c || ej.max_c < ei.min_c {
                            continue;
                        }
                        let (a, b) = if ei.body < ej.body {
                            (ei.body, ej.body)
                        } else {
                            (ej.body, ei.body)
                        };
                        pairs.push((a, b));
                    }
                }
            }
        });

        // Test huge proxies against regular entries and against each other.
        self.huge_pairs.clear();
        let h_len = self.huge_bodies.len();
        for hi in 0..h_len {
            let (bi, bbi, act_i) = self.huge_bodies[hi];
            for hj in (hi + 1)..h_len {
                let (bj, bbj, act_j) = self.huge_bodies[hj];
                if (act_i || act_j) && bbi.overlaps(&bbj) {
                    let (a, b) = if bi < bj { (bi, bj) } else { (bj, bi) };
                    self.huge_pairs.push((a, b));
                }
            }
            for e in &self.entries {
                if !act_i && (e.flags & FLAG_ACTIVE) == 0 {
                    continue;
                }
                if e.max_a < bbi.min[axis] || e.min_a > bbi.max[axis] {
                    continue;
                }
                if e.max_b < bbi.min[ax_b] || e.min_b > bbi.max[ax_b] {
                    continue;
                }
                if e.max_c < bbi.min[ax_c] || e.min_c > bbi.max[ax_c] {
                    continue;
                }
                let (a, b) = if bi < e.body { (bi, e.body) } else { (e.body, bi) };
                self.huge_pairs.push((a, b));
            }
        }

        // Merge in deterministic chunk order, then sort canonically by `(a, b)`.
        // Pairs are strictly unique because regular sweeps visit `i < j` and huge proxies
        // are disjoint from `entries`, so no `dedup()` pass is needed.
        let mut total = self.huge_pairs.len();
        for c in &self.chunk_pairs[..num_chunks] {
            total += c.len();
        }
        out_pairs.reserve(total);
        out_pairs.extend_from_slice(&self.huge_pairs);
        for c in &self.chunk_pairs[..num_chunks] {
            out_pairs.extend_from_slice(c);
        }
        if out_pairs.len() > 1 {
            if out_pairs.len() >= 1024 && n <= 32768 {
                self.radix_sort_pairs(out_pairs);
            } else {
                out_pairs.sort_unstable();
            }
        }
    }

    fn radix_sort_pairs(&mut self, pairs: &mut Vec<(u32, u32)>) {
        let m = pairs.len();
        if self.pair_scratch.len() < m {
            self.pair_scratch.resize(m, (0, 0));
        }
        // Two 16-bit LSD passes (first on `b`, then on `a`) sort strictly canonically in O(m).
        let mut max_b = 0u32;
        let mut max_a = 0u32;
        for &(a, b) in pairs.iter() {
            if a > max_a { max_a = a; }
            if b > max_b { max_b = b; }
        }
        let nb = max_b as usize + 1;
        let na = max_a as usize + 1;
        self.pair_hist_b.clear();
        self.pair_hist_b.resize(nb, 0);
        for &(_, b) in pairs.iter() {
            self.pair_hist_b[b as usize] += 1;
        }
        let mut sum = 0usize;
        for c in self.pair_hist_b.iter_mut() {
            let v = *c;
            *c = sum;
            sum += v;
        }
        for &(a, b) in pairs.iter() {
            let dst = self.pair_hist_b[b as usize];
            self.pair_scratch[dst] = (a, b);
            self.pair_hist_b[b as usize] = dst + 1;
        }
        self.pair_hist_a.clear();
        self.pair_hist_a.resize(na, 0);
        for &(a, _) in &self.pair_scratch[..m] {
            self.pair_hist_a[a as usize] += 1;
        }
        let mut sum_a = 0usize;
        for c in self.pair_hist_a.iter_mut() {
            let v = *c;
            *c = sum_a;
            sum_a += v;
        }
        for &(a, b) in &self.pair_scratch[..m] {
            let dst = self.pair_hist_a[a as usize];
            pairs[dst] = (a, b);
            self.pair_hist_a[a as usize] = dst + 1;
        }
    }

    fn radix_sort_entries(&mut self) {
        let m = self.entries.len();
        if m <= 32 {
            self.entries.sort_unstable_by_key(|e| (e.key, e.body));
            return;
        }
        if self.scratch.len() < m {
            self.scratch.resize(m, self.entries[0]);
        }
        self.hist.resize(4, [0usize; RADIX_BITS]);
        for h in &mut self.hist {
            *h = [0usize; RADIX_BITS];
        }
        for e in &self.entries[..m] {
            let k = e.key;
            self.hist[0][(k & 0xFF) as usize] += 1;
            self.hist[1][((k >> 8) & 0xFF) as usize] += 1;
            self.hist[2][((k >> 16) & 0xFF) as usize] += 1;
            self.hist[3][((k >> 24) & 0xFF) as usize] += 1;
        }
        let mut src_is_entries = true;
        for pass in 0..4 {
            // Skip pass if every item lands in the same byte bucket.
            let mut single = false;
            for &cnt in &self.hist[pass] {
                if cnt == m {
                    single = true;
                    break;
                }
            }
            if single {
                continue;
            }
            let shift = pass * 8;
            let mut offsets = [0usize; RADIX_BITS];
            let mut sum = 0usize;
            for b in 0..RADIX_BITS {
                offsets[b] = sum;
                sum += self.hist[pass][b];
            }
            if src_is_entries {
                for i in 0..m {
                    let e = self.entries[i];
                    let bucket = ((e.key >> shift) & 0xFF) as usize;
                    let dst = offsets[bucket];
                    self.scratch[dst] = e;
                    offsets[bucket] = dst + 1;
                }
            } else {
                for i in 0..m {
                    let e = self.scratch[i];
                    let bucket = ((e.key >> shift) & 0xFF) as usize;
                    let dst = offsets[bucket];
                    self.entries[dst] = e;
                    offsets[bucket] = dst + 1;
                }
            }
            src_is_entries = !src_is_entries;
        }
        if !src_is_entries {
            self.entries[..m].copy_from_slice(&self.scratch[..m]);
        }
    }
}
