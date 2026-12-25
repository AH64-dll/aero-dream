//! Persistent deterministic graph colouring for race-free parallel batches.
//!
//! Existing pairs try to reuse last tick's colour first so constraint ordering stays
//! stable across frames and only new or conflicting edges run the greedy search.

/// Number of parallel colour buckets; overflow spills to the scalar bucket.
pub const PARALLEL_COLORS: usize = 24;
pub const OVERFLOW_COLOR: usize = PARALLEL_COLORS;
pub const TOTAL_COLORS: usize = PARALLEL_COLORS + 1;

/// Reusable timestamp table for zero-allocation persistent colouring.
pub struct GraphColorer {
    words_per_color: usize,
    stamps: Vec<u32>,
    cur_stamp: u32,
    pub counts: [usize; TOTAL_COLORS],
    pub offsets: [usize; TOTAL_COLORS],
    pub cursor: [usize; TOTAL_COLORS],
    pub assigned: Vec<u8>,
    pub order: Vec<u32>,
    /// Deferred groups that had no cached colour or collided with an earlier colour owner.
    pending: Vec<(u32, u32, u32, bool, bool)>,
}

impl Default for GraphColorer {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphColorer {
    pub fn new() -> Self {
        Self {
            words_per_color: 0,
            stamps: Vec::new(),
            cur_stamp: 0,
            counts: [0; TOTAL_COLORS],
            offsets: [0; TOTAL_COLORS],
            cursor: [0; TOTAL_COLORS],
            assigned: Vec::new(),
            order: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// Resets per-step occupancy without allocating once warmed up.
    pub fn begin(&mut self, body_count: usize, constraint_count: usize) {
        self.words_per_color = body_count.max(1);
        let needed = PARALLEL_COLORS * self.words_per_color;
        if self.stamps.len() < needed {
            // Old marks would come true again once the count gets back to them.
            self.stamps.clear();
            self.stamps.resize(needed + needed / 2, 0);
            self.cur_stamp = 0;
        }
        self.cur_stamp = self.cur_stamp.wrapping_add(1);
        if self.cur_stamp == 0 {
            for s in &mut self.stamps {
                *s = 0;
            }
            self.cur_stamp = 1;
        }
        self.counts = [0; TOTAL_COLORS];
        self.assigned.clear();
        self.assigned.resize(constraint_count, OVERFLOW_COLOR as u8);
        if self.order.len() < constraint_count {
            self.order.resize(constraint_count, 0);
        }
        self.pending.clear();
    }

    /// Tries to keep `hint` colour for group `idx`; defers conflicts to `assign_queued`.
    #[inline]
    pub fn try_keep(
        &mut self,
        idx: u32,
        a: u32,
        dyn_a: bool,
        b: u32,
        dyn_b: bool,
        hint: u8,
    ) -> bool {
        if !dyn_a && !dyn_b {
            self.assigned[idx as usize] = 0;
            self.counts[0] += 1;
            return true;
        }
        let c = hint as usize;
        if c < PARALLEL_COLORS {
            let stamp = self.cur_stamp;
            let base = c * self.words_per_color;
            let ai = a as usize;
            let bi = b as usize;
            let a_busy = dyn_a && self.stamps[base + ai] == stamp;
            let b_busy = dyn_b && self.stamps[base + bi] == stamp;
            if !a_busy && !b_busy {
                if dyn_a { self.stamps[base + ai] = stamp; }
                if dyn_b { self.stamps[base + bi] = stamp; }
                self.assigned[idx as usize] = c as u8;
                self.counts[c] += 1;
                return true;
            }
        }
        self.pending.push((idx, a, b, dyn_a, dyn_b));
        false
    }

    /// Greedily assigns the lowest free colour to every deferred constraint in canonical order.
    pub fn assign_queued(&mut self) {
        let stamp = self.cur_stamp;
        let stride = self.words_per_color;
        for i in 0..self.pending.len() {
            let (idx, a, b, dyn_a, dyn_b) = self.pending[i];
            let ai = a as usize;
            let bi = b as usize;
            let mut chosen = OVERFLOW_COLOR;
            for c in 0..PARALLEL_COLORS {
                let base = c * stride;
                let a_busy = dyn_a && self.stamps[base + ai] == stamp;
                let b_busy = dyn_b && self.stamps[base + bi] == stamp;
                if !a_busy && !b_busy {
                    if dyn_a { self.stamps[base + ai] = stamp; }
                    if dyn_b { self.stamps[base + bi] = stamp; }
                    chosen = c;
                    break;
                }
            }
            self.counts[chosen] += 1;
            self.assigned[idx as usize] = chosen as u8;
        }
    }

    /// Scatters constraint indices into contiguous per-colour bucket ranges.
    pub fn finalize(&mut self) {
        let mut off = 0usize;
        for c in 0..TOTAL_COLORS {
            self.offsets[c] = off;
            self.cursor[c] = off;
            off += self.counts[c];
        }
        for (i, &c) in self.assigned.iter().enumerate() {
            let dst = self.cursor[c as usize];
            self.order[dst] = i as u32;
            self.cursor[c as usize] = dst + 1;
        }
    }

    /// Range within `self.order` belonging to colour `c`.
    #[inline]
    pub fn color_range(&self, c: usize) -> std::ops::Range<usize> {
        self.offsets[c]..self.offsets[c] + self.counts[c]
    }
}
