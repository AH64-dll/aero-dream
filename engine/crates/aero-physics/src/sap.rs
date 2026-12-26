//! Deterministic parallel sweep-and-prune broadphase over body AABBs.
//!
//! Keeps stationary (static + sleeping) proxies in a cached sorted array so quiet scenes
//! never scan or re-sort sleeping bodies. Splits huge proxies (`> 24 m`) from regular ones
//! so a wide floor never spans the whole sweep interval.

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
}

/// Proxies whose sweep-axis span exceeds this threshold test against active bodies directly.
const HUGE_SPAN_THRESHOLD: f32 = 24.0;
const RADIX_BITS: usize = 256;
const STATIC_BLK: usize = 64;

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
    axis: usize,
    ax_b: usize,
    ax_c: usize,
    sap_static_valid: bool,
    grid_static_valid: bool,
    active_entries: Vec<SapEntry>,
    static_entries: Vec<SapEntry>,
    static_blk_max: Vec<f32>,
    scratch: Vec<SapEntry>,
    huge_active: Vec<(u32, Aabb)>,
    huge_static: Vec<(u32, Aabb)>,
    chunk_pairs: Vec<Vec<(u32, u32)>>,
    huge_pairs: Vec<(u32, u32)>,
    pair_scratch: Vec<(u32, u32)>,
    hist: Vec<[usize; RADIX_BITS]>,
    pair_hist_a: Vec<usize>,
    pair_hists: Vec<Vec<usize>>,
    grid: crate::sap_grid::SpatialGridXZ,
}

impl SapBroadphase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks cached static/sleeping entries stale after add/remove/teleport/sleep/wake.
    #[inline]
    pub fn mark_static_dirty(&mut self) {
        self.sap_static_valid = false;
        self.grid_static_valid = false;
    }

    pub(crate) fn collect_pairs_filtered(
        &mut self,
        pool: &Pool,
        filter: crate::sap_grid::PairFilter<'_>,
        active_flag: &[bool],
        active_list: &[u32],
        bounds: &[Aabb],
        out_pairs: &mut Vec<(u32, u32)>,
    ) {
        let alive = filter.alive;
        out_pairs.clear();
        if active_list.is_empty() {
            return;
        }
        let n = alive.len().min(bounds.len()).min(active_flag.len());
        if n == 0 {
            return;
        }

        // Fast exact 2D XZ uniform grid when many bodies are active (avoids 1D slab overlap).
        if active_list.len() >= 1024 {
            if !self.grid_static_valid {
                self.rebuild_grid_static(alive, active_flag, bounds, n);
            }
            self.grid.begin_active();
            for &bi in active_list {
                let i = bi as usize;
                if i >= n || !alive[i] { continue; }
                let bb = bounds[i];
                if bb.min.is_finite() && bb.max.is_finite() {
                    self.grid.push_active(bi, bb);
                }
            }
            self.grid.query(pool, filter, out_pairs);
            if out_pairs.len() > 1 {
                if out_pairs.len() >= 1024 && n <= 65536 {
                    self.radix_sort_pairs(pool, out_pairs);
                } else {
                    out_pairs.sort_unstable();
                }
            }
            return;
        }
        if !self.sap_static_valid {
            self.rebuild_static(alive, active_flag, bounds, n);
        }
        self.collect_pairs_sap(pool, alive, active_flag, active_list, bounds, n, out_pairs);
    }

    /// Computes canonical deduplicated `(a, b)` candidate pairs with `a < b`.
    #[allow(clippy::too_many_arguments)]
    pub fn collect_pairs(
        &mut self,
        pool: &Pool,
        alive: &[bool],
        active_flag: &[bool],
        active_list: &[u32],
        bounds: &[Aabb],
        out_pairs: &mut Vec<(u32, u32)>,
    ) {
        out_pairs.clear();
        if active_list.is_empty() {
            return;
        }
        let n = alive.len().min(bounds.len()).min(active_flag.len());
        if n == 0 {
            return;
        }
        if !self.sap_static_valid {
            self.rebuild_static(alive, active_flag, bounds, n);
        }
        self.collect_pairs_sap(pool, alive, active_flag, active_list, bounds, n, out_pairs);
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_pairs_sap(
        &mut self,
        pool: &Pool,
        alive: &[bool],
        _active_flag: &[bool],
        active_list: &[u32],
        bounds: &[Aabb],
        n: usize,
        out_pairs: &mut Vec<(u32, u32)>,
    ) {

        let (axis, ax_b, ax_c) = (self.axis, self.ax_b, self.ax_c);
        self.active_entries.clear();
        self.huge_active.clear();
        for &bi in active_list {
            let i = bi as usize;
            if i >= n || !alive[i] {
                continue;
            }
            let bb = bounds[i];
            if !bb.min.is_finite() || !bb.max.is_finite() {
                continue;
            }
            let min_a = bb.min[axis];
            let max_a = bb.max[axis];
            if max_a - min_a > HUGE_SPAN_THRESHOLD {
                self.huge_active.push((bi, bb));
                continue;
            }
            self.active_entries.push(SapEntry {
                min_a, max_a,
                min_b: bb.min[ax_b], max_b: bb.max[ax_b],
                min_c: bb.min[ax_c], max_c: bb.max[ax_c],
                key: float_key(min_a),
                body: bi,
            });
        }

        if self.active_entries.is_empty() && self.huge_active.is_empty() {
            return;
        }
        Self::radix_sort_entries(
            &mut self.active_entries, &mut self.scratch, &mut self.hist,
        );

        let ma = self.active_entries.len();
        let ms = self.static_entries.len();
        let chunk_size = 256usize;
        let num_chunks = if ma == 0 { 0 } else { (ma + chunk_size - 1) / chunk_size };
        if self.chunk_pairs.len() < num_chunks {
            self.chunk_pairs.resize_with(num_chunks, Vec::new);
        }
        let act_ref = &self.active_entries;
        let sta_ref = &self.static_entries;
        let blk_max = &self.static_blk_max;
        pool.slices(&mut self.chunk_pairs[..num_chunks], 1, |start_c, out_slice| {
            for (k, pairs) in out_slice.iter_mut().enumerate() {
                pairs.clear();
                let lo = (start_c + k) * chunk_size;
                let hi = (lo + chunk_size).min(ma);
                let mut s_blk_start = 0usize;
                let chunk_min_a = act_ref[lo].min_a;
                if ms > 0 {
                    // Advance past static blocks whose max_a lies strictly before chunk_min_a.
                    while s_blk_start < blk_max.len() && blk_max[s_blk_start] < chunk_min_a {
                        s_blk_start += 1;
                    }
                }
                for i in lo..hi {
                    let ei = act_ref[i];
                    let max_i = ei.max_a;
                    // 1. Active vs Active (strictly `j > i`).
                    for j in (i + 1)..ma {
                        let ej = act_ref[j];
                        if ej.min_a > max_i {
                            break;
                        }
                        if ei.max_b < ej.min_b || ej.max_b < ei.min_b { continue; }
                        if ei.max_c < ej.min_c || ej.max_c < ei.min_c { continue; }
                        let (a, b) = if ei.body < ej.body {
                            (ei.body, ej.body)
                        } else {
                            (ej.body, ei.body)
                        };
                        pairs.push((a, b));
                    }
                    // 2. Active vs Static/Sleeping (skipping blocks with max_a < ei.min_a).
                    if ms > 0 {
                        let mut bidx = s_blk_start;
                        let nb = blk_max.len();
                        while bidx < nb {
                            let s_lo = bidx * STATIC_BLK;
                            if sta_ref[s_lo].min_a > max_i {
                                break;
                            }
                            if blk_max[bidx] >= ei.min_a {
                                let s_hi = (s_lo + STATIC_BLK).min(ms);
                                for j in s_lo..s_hi {
                                    let ej = sta_ref[j];
                                    if ej.min_a > max_i {
                                        bidx = nb;
                                        break;
                                    }
                                    if ej.max_a < ei.min_a { continue; }
                                    if ei.max_b < ej.min_b || ej.max_b < ei.min_b { continue; }
                                    if ei.max_c < ej.min_c || ej.max_c < ei.min_c { continue; }
                                    let (a, b) = if ei.body < ej.body {
                                        (ei.body, ej.body)
                                    } else {
                                        (ej.body, ei.body)
                                    };
                                    pairs.push((a, b));
                                }
                                if bidx == nb { break; }
                            }
                            bidx += 1;
                        }
                    }
                }
            }
        });

        // 3. Huge proxies tested only against active entries (and huge_active vs huge_static).
        self.huge_pairs.clear();
        let ha_len = self.huge_active.len();
        for hi in 0..ha_len {
            let (bi, bbi) = self.huge_active[hi];
            for hj in (hi + 1)..ha_len {
                let (bj, bbj) = self.huge_active[hj];
                if bbi.overlaps(&bbj) {
                    let (a, b) = if bi < bj { (bi, bj) } else { (bj, bi) };
                    self.huge_pairs.push((a, b));
                }
            }
            for &(bj, bbj) in &self.huge_static {
                if bbi.overlaps(&bbj) {
                    let (a, b) = if bi < bj { (bi, bj) } else { (bj, bi) };
                    self.huge_pairs.push((a, b));
                }
            }
            Self::test_huge_vs(
                &mut self.huge_pairs, bi, &bbi, &self.active_entries, axis, ax_b, ax_c,
            );
            Self::test_huge_vs(
                &mut self.huge_pairs, bi, &bbi, &self.static_entries, axis, ax_b, ax_c,
            );
        }
        for &(bi, bbi) in &self.huge_static {
            Self::test_huge_vs(
                &mut self.huge_pairs, bi, &bbi, &self.active_entries, axis, ax_b, ax_c,
            );
        }

        // All pairs are strictly unique across disjoint active/static/huge partitions.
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
            if out_pairs.len() >= 1024 && n <= 65536 {
                self.radix_sort_pairs(pool, out_pairs);
            } else {
                out_pairs.sort_unstable();
            }
        }
    }

    fn test_huge_vs(
        huge_pairs: &mut Vec<(u32, u32)>,
        bi: u32,
        bbi: &Aabb,
        entries: &[SapEntry],
        axis: usize,
        ax_b: usize,
        ax_c: usize,
    ) {
        for e in entries {
            if e.max_a < bbi.min[axis] || e.min_a > bbi.max[axis] { continue; }
            if e.max_b < bbi.min[ax_b] || e.min_b > bbi.max[ax_b] { continue; }
            if e.max_c < bbi.min[ax_c] || e.min_c > bbi.max[ax_c] { continue; }
            let (a, b) = if bi < e.body { (bi, e.body) } else { (e.body, bi) };
            huge_pairs.push((a, b));
        }
    }

    fn rebuild_grid_static(&mut self, alive: &[bool], active_flag: &[bool], bounds: &[Aabb], n: usize) {
        self.grid.clear_static();
        for i in 0..n {
            if !alive[i] || active_flag[i] {
                continue;
            }
            let bb = bounds[i];
            if !bb.min.is_finite() || !bb.max.is_finite() {
                continue;
            }
            self.grid.push_static(i as u32, bb);
        }
        self.grid.finalize_static();
        self.grid_static_valid = true;
    }

    fn rebuild_static(&mut self, alive: &[bool], active_flag: &[bool], bounds: &[Aabb], n: usize) {
        // Choose sweep axis with maximum centroid variance across live bodies (sampled if large).
        let step = (n / 2048).max(1);
        let (mut sx, mut sy, mut sz) = (0.0f64, 0.0f64, 0.0f64);
        let (mut sxx, mut syy, mut szz) = (0.0f64, 0.0f64, 0.0f64);
        let mut count = 0usize;
        let mut idx = 0usize;
        while idx < n {
            if alive[idx] {
                let bb = &bounds[idx];
                if bb.min.is_finite() && bb.max.is_finite() {
                    let cx = ((bb.min.x + bb.max.x) * 0.5) as f64;
                    let cy = ((bb.min.y + bb.max.y) * 0.5) as f64;
                    let cz = ((bb.min.z + bb.max.z) * 0.5) as f64;
                    sx += cx; sy += cy; sz += cz;
                    sxx += cx * cx; syy += cy * cy; szz += cz * cz;
                    count += 1;
                }
            }
            idx += step;
        }
        if count >= 2 {
            let inv_c = 1.0 / count as f64;
            let vx = sxx - sx * sx * inv_c;
            let vy = syy - sy * sy * inv_c;
            let vz = szz - sz * sz * inv_c;
            self.axis = if vx >= vy && vx >= vz { 0 } else if vy >= vz { 1 } else { 2 };
            let (b, c) = match self.axis { 0 => (2, 1), 1 => (0, 2), _ => (0, 1) };
            self.ax_b = b;
            self.ax_c = c;
        }
        let (axis, ax_b, ax_c) = (self.axis, self.ax_b, self.ax_c);
        self.static_entries.clear();
        self.huge_static.clear();
        self.grid.clear_static();
        for i in 0..n {
            if !alive[i] || active_flag[i] {
                continue;
            }
            let bb = bounds[i];
            if !bb.min.is_finite() || !bb.max.is_finite() {
                continue;
            }
            self.grid.push_static(i as u32, bb);
            let min_a = bb.min[axis];
            let max_a = bb.max[axis];
            if max_a - min_a > HUGE_SPAN_THRESHOLD {
                self.huge_static.push((i as u32, bb));
                continue;
            }
            self.static_entries.push(SapEntry {
                min_a, max_a,
                min_b: bb.min[ax_b], max_b: bb.max[ax_b],
                min_c: bb.min[ax_c], max_c: bb.max[ax_c],
                key: float_key(min_a),
                body: i as u32,
            });
        }
        self.grid.finalize_static();
        Self::radix_sort_entries(
            &mut self.static_entries, &mut self.scratch, &mut self.hist,
        );
        self.static_blk_max.clear();
        let mut s = 0usize;
        while s < self.static_entries.len() {
            let e = (s + STATIC_BLK).min(self.static_entries.len());
            let mut mx = f32::MIN;
            for ent in &self.static_entries[s..e] {
                if ent.max_a > mx { mx = ent.max_a; }
            }
            self.static_blk_max.push(mx);
            s = e;
        }
        self.sap_static_valid = true;
        self.grid_static_valid = true;
    }

    fn radix_sort_pairs(&mut self, pool: &Pool, pairs: &mut Vec<(u32, u32)>) {
        let m = pairs.len();
        if self.pair_scratch.len() < m {
            self.pair_scratch.resize(m, (0, 0));
        }
        let mut max_a = 0u32;
        for &(a, _) in pairs.iter() {
            if a > max_a { max_a = a; }
        }
        let na = max_a as usize + 1;
        let threads = pool.threads().clamp(1, 8);
        if m >= 4096 && threads > 1 && na <= 65536 {
            let chunk = (m + threads - 1) / threads;
            let nchunks = (m + chunk - 1) / chunk;
            if self.pair_hists.len() < nchunks {
                self.pair_hists.resize_with(nchunks, Vec::new);
            }
            let src_ref = pairs.as_slice();
            pool.slices(&mut self.pair_hists[..nchunks], 1, |sc, slice| {
                for (k, h) in slice.iter_mut().enumerate() {
                    let ci = sc + k;
                    let lo = ci * chunk;
                    let hi = (lo + chunk).min(m);
                    h.clear();
                    h.resize(na, 0);
                    for &(a, _) in &src_ref[lo..hi] {
                        h[a as usize] += 1;
                    }
                }
            });
            // Prefix-sum bucket offsets across chunks deterministically in chunk order.
            self.pair_hist_a.clear();
            self.pair_hist_a.resize(na, 0);
            let mut sum = 0usize;
            for b in 0..na {
                self.pair_hist_a[b] = sum;
                for ci in 0..nchunks {
                    let c = self.pair_hists[ci][b];
                    self.pair_hists[ci][b] = sum;
                    sum += c;
                }
            }
            let dst_ptr = crate::world_step::SyncMutPtr(self.pair_scratch.as_mut_ptr());
            pool.slices(&mut self.pair_hists[..nchunks], 1, |sc, slice| {
                for (k, offs) in slice.iter_mut().enumerate() {
                    let ci = sc + k;
                    let lo = ci * chunk;
                    let hi = (lo + chunk).min(m);
                    for &(a, b) in &src_ref[lo..hi] {
                        let dst = offs[a as usize];
                        unsafe { *dst_ptr.get().add(dst) = (a, b); }
                        offs[a as usize] = dst + 1;
                    }
                }
            });
            // Sort each `a` run on `b` in parallel over disjoint bucket ranges.
            let bchunk = (na + threads * 2 - 1) / (threads * 2);
            let nb_jobs = (na + bchunk - 1) / bchunk;
            let mut dummy = vec![0u8; nb_jobs];
            let starts = &self.pair_hist_a;
            let arr_ptr = crate::world_step::SyncMutPtr(self.pair_scratch.as_mut_ptr());
            pool.slices(&mut dummy, 1, |sc, slice| {
                for k in 0..slice.len() {
                    let b0 = (sc + k) * bchunk;
                    let b1 = (b0 + bchunk).min(na);
                    for bi in b0..b1 {
                        let s = starts[bi];
                        let e = if bi + 1 < na { starts[bi + 1] } else { m };
                        if e - s > 1 {
                            unsafe {
                                let run = std::slice::from_raw_parts_mut(arr_ptr.get().add(s), e - s);
                                for i in 1..run.len() {
                                    let key = run[i];
                                    let mut j = i;
                                    while j > 0 && run[j - 1].1 > key.1 {
                                        run[j] = run[j - 1];
                                        j -= 1;
                                    }
                                    run[j] = key;
                                }
                            }
                        }
                    }
                }
            });
            self.pair_scratch.truncate(m);
            std::mem::swap(pairs, &mut self.pair_scratch);
            return;
        }
        // Single-pass counting sort on `a`, followed by tiny in-place sort of each `a` run on `b`.
        self.pair_hist_a.clear();
        self.pair_hist_a.resize(na, 0);
        for &(a, _) in pairs.iter() { self.pair_hist_a[a as usize] += 1; }
        let mut sum_a = 0usize;
        for c in self.pair_hist_a.iter_mut() { let v = *c; *c = sum_a; sum_a += v; }
        for &(a, b) in pairs.iter() {
            let dst = self.pair_hist_a[a as usize];
            self.pair_scratch[dst] = (a, b);
            self.pair_hist_a[a as usize] = dst + 1;
        }
        let src = &mut self.pair_scratch[..m];
        let mut start = 0usize;
        while start < m {
            let a = src[start].0;
            let mut end = start + 1;
            while end < m && src[end].0 == a { end += 1; }
            if end - start > 1 {
                for i in (start + 1)..end {
                    let key = src[i];
                    let mut j = i;
                    while j > start && src[j - 1].1 > key.1 {
                        src[j] = src[j - 1];
                        j -= 1;
                    }
                    src[j] = key;
                }
            }
            start = end;
        }
        self.pair_scratch.truncate(m);
        std::mem::swap(pairs, &mut self.pair_scratch);
    }

    fn radix_sort_entries(
        entries: &mut Vec<SapEntry>,
        scratch: &mut Vec<SapEntry>,
        hist: &mut Vec<[usize; RADIX_BITS]>,
    ) {
        let m = entries.len();
        if m <= 32 {
            entries.sort_unstable_by_key(|e| (e.key, e.body));
            return;
        }
        if scratch.len() < m {
            scratch.resize(m, entries[0]);
        }
        hist.resize(4, [0usize; RADIX_BITS]);
        for h in hist.iter_mut() { *h = [0usize; RADIX_BITS]; }
        for e in &entries[..m] {
            let k = e.key;
            hist[0][(k & 0xFF) as usize] += 1;
            hist[1][((k >> 8) & 0xFF) as usize] += 1;
            hist[2][((k >> 16) & 0xFF) as usize] += 1;
            hist[3][((k >> 24) & 0xFF) as usize] += 1;
        }
        let mut src_is_entries = true;
        for pass in 0..4 {
            let mut single = false;
            for &cnt in &hist[pass] {
                if cnt == m { single = true; break; }
            }
            if single { continue; }
            let shift = pass * 8;
            let mut offsets = [0usize; RADIX_BITS];
            let mut sum = 0usize;
            for b in 0..RADIX_BITS {
                offsets[b] = sum;
                sum += hist[pass][b];
            }
            if src_is_entries {
                for i in 0..m {
                    let e = entries[i];
                    let dst = &mut offsets[((e.key >> shift) & 0xFF) as usize];
                    scratch[*dst] = e;
                    *dst += 1;
                }
            } else {
                for i in 0..m {
                    let e = scratch[i];
                    let dst = &mut offsets[((e.key >> shift) & 0xFF) as usize];
                    entries[*dst] = e;
                    *dst += 1;
                }
            }
            src_is_entries = !src_is_entries;
        }
        if !src_is_entries {
            entries[..m].copy_from_slice(&scratch[..m]);
        }
    }
}
