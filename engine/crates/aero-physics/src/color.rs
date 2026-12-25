//! Persistent deterministic graph colouring for race-free parallel batches.
//!
//! Uses a single 32-bit colour bitmask per body (fitting in L1/L2 even at 20k bodies)
//! so cached edges stay on last tick's colour and conflicts pick the lowest free bit
//! via `trailing_zeros()` in canonical order.

/// Number of parallel colour buckets; overflow spills to the scalar bucket.
pub const PARALLEL_COLORS: usize = 24;
pub const OVERFLOW_COLOR: usize = PARALLEL_COLORS;
pub const TOTAL_COLORS: usize = PARALLEL_COLORS + 1;
const ALL_COLORS_MASK: u32 = (1u32 << PARALLEL_COLORS) - 1;

/// Reusable bitmask table for zero-allocation persistent colouring.
pub struct GraphColorer {
    /// Bit `c` is set when body `i` already participates in a constraint of colour `c`.
    used_mask: Vec<u32>,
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
            used_mask: Vec::new(),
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
        let n = body_count.max(1);
        if self.used_mask.len() < n {
            self.used_mask.resize(n + n / 2, 0);
        }
        self.used_mask[..n].fill(0);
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
            let bit = 1u32 << c;
            let blocked = (if dyn_a { self.used_mask[a as usize] } else { 0 })
                | (if dyn_b { self.used_mask[b as usize] } else { 0 });
            if (blocked & bit) == 0 {
                if dyn_a { self.used_mask[a as usize] |= bit; }
                if dyn_b { self.used_mask[b as usize] |= bit; }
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
        let mask_slice = &mut self.used_mask;
        for i in 0..self.pending.len() {
            let (idx, a, b, dyn_a, dyn_b) = self.pending[i];
            let blocked = (if dyn_a { mask_slice[a as usize] } else { 0 })
                | (if dyn_b { mask_slice[b as usize] } else { 0 });
            let free = (!blocked) & ALL_COLORS_MASK;
            let chosen = if free != 0 {
                let c = free.trailing_zeros() as usize;
                let bit = 1u32 << c;
                if dyn_a { mask_slice[a as usize] |= bit; }
                if dyn_b { mask_slice[b as usize] |= bit; }
                c
            } else {
                OVERFLOW_COLOR
            };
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
