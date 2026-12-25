//! Deterministic graph colouring that groups constraints into race-free parallel batches.

/// Number of parallel colour buckets; constraints that do not fit spill to `OVERFLOW_COLOR`.
pub const PARALLEL_COLORS: usize = 24;
pub const OVERFLOW_COLOR: usize = PARALLEL_COLORS;
pub const TOTAL_COLORS: usize = PARALLEL_COLORS + 1;

/// Reusable bitset matrix for zero-allocation deterministic greedy colouring.
pub struct GraphColorer {
    words_per_color: usize,
    /// Flat array of `PARALLEL_COLORS * words_per_color` timestamps.
    stamps: Vec<u32>,
    cur_stamp: u32,
    pub counts: [usize; TOTAL_COLORS],
    pub offsets: [usize; TOTAL_COLORS],
    pub cursor: [usize; TOTAL_COLORS],
    /// Assigned colour index for each constraint slot.
    pub assigned: Vec<u8>,
    /// Constraint indices reordered by colour bucket.
    pub order: Vec<u32>,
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
        }
    }

    /// Resets occupancy tracking without allocating if capacity is already sufficient.
    pub fn begin(&mut self, body_count: usize, constraint_count: usize) {
        self.words_per_color = body_count.max(1);
        let needed = PARALLEL_COLORS * self.words_per_color;
        if self.stamps.len() < needed {
            self.stamps.resize(needed, 0);
            self.cur_stamp = 0;
        }
        self.cur_stamp = self.cur_stamp.wrapping_add(1);
        if self.cur_stamp == 0 {
            for s in &mut self.stamps[..needed] {
                *s = 0;
            }
            self.cur_stamp = 1;
        }
        self.counts = [0; TOTAL_COLORS];
        self.assigned.clear();
        self.assigned.reserve(constraint_count);
        self.order.clear();
        if self.order.len() < constraint_count {
            self.order.resize(constraint_count, 0);
        }
    }

    /// Assigns the lowest free colour for edge `(a, b)`. Non-dynamic bodies never conflict.
    #[inline]
    pub fn assign(&mut self, a: u32, dyn_a: bool, b: u32, dyn_b: bool) -> u8 {
        let stamp = self.cur_stamp;
        let stride = self.words_per_color;
        let ai = a as usize;
        let bi = b as usize;
        let mut chosen = OVERFLOW_COLOR;
        if dyn_a || dyn_b {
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
        } else {
            chosen = 0;
        }
        self.counts[chosen] += 1;
        self.assigned.push(chosen as u8);
        chosen as u8
    }

    /// Computes bucket offsets and scatters constraint indices into contiguous colour ranges.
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
