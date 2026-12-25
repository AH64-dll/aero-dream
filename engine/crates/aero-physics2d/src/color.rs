//! Deterministic graph colouring for parallel wide 2D contact solving.

pub const PARALLEL_COLORS: usize = 12;
pub const OVERFLOW_COLOR: usize = PARALLEL_COLORS;
pub const TOTAL_COLORS: usize = PARALLEL_COLORS + 1;

#[derive(Default)]
pub struct GraphColorer2D {
    stride: usize,
    stamps: Vec<u32>,
    cur_stamp: u32,
    pub counts: [usize; TOTAL_COLORS],
    pub offsets: [usize; TOTAL_COLORS],
    cursor: [usize; TOTAL_COLORS],
    assigned: Vec<u8>,
    pub order: Vec<u32>,
}

impl GraphColorer2D {
    pub fn begin(&mut self, body_count: usize, count: usize) {
        self.stride = body_count.max(1);
        let need = PARALLEL_COLORS * self.stride;
        if self.stamps.len() < need {
            self.stamps.resize(need, 0);
            self.cur_stamp = 0;
        }
        self.cur_stamp = self.cur_stamp.wrapping_add(1);
        if self.cur_stamp == 0 {
            for s in &mut self.stamps[..need] { *s = 0; }
            self.cur_stamp = 1;
        }
        self.counts = [0; TOTAL_COLORS];
        self.assigned.clear();
        self.assigned.reserve(count);
        if self.order.len() < count { self.order.resize(count, 0); }
    }

    #[inline]
    pub fn assign(&mut self, a: u32, dyn_a: bool, b: u32, dyn_b: bool) {
        let mut chosen = OVERFLOW_COLOR;
        if dyn_a || dyn_b {
            for c in 0..PARALLEL_COLORS {
                let base = c * self.stride;
                let ba = dyn_a && self.stamps[base + a as usize] == self.cur_stamp;
                let bb = dyn_b && self.stamps[base + b as usize] == self.cur_stamp;
                if !ba && !bb {
                    if dyn_a { self.stamps[base + a as usize] = self.cur_stamp; }
                    if dyn_b { self.stamps[base + b as usize] = self.cur_stamp; }
                    chosen = c;
                    break;
                }
            }
        } else {
            chosen = 0;
        }
        self.counts[chosen] += 1;
        self.assigned.push(chosen as u8);
    }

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

    #[inline]
    pub fn color_range(&self, c: usize) -> std::ops::Range<usize> {
        self.offsets[c]..self.offsets[c] + self.counts[c]
    }
}
