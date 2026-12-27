//! A list that stays on the GPU and is patched where it changes.
use crate::Result;
use aero_gpu::{Buffer, Commands, Gpu, Memory};

/// A list on the GPU, and which of its first entries are there already.
pub(crate) struct Shelf<T> {
    pub all: Vec<T>,
    /// The first ones stay from picture to picture.
    pub steady: usize,
    known: usize,
    /// Numbers of others that are different now.
    pub dirty: Vec<u32>,
    pub buffer: Option<Buffer>,
}

impl<T> Default for Shelf<T> {
    fn default() -> Self {
        Self { all: Vec::new(), steady: 0, known: 0, dirty: Vec::new(), buffer: None }
    }
}

impl<T: Copy> Shelf<T> {
    pub fn clear(&mut self) {
        self.all.clear();
        self.dirty.clear();
        (self.steady, self.known) = (0, 0);
    }

    pub fn address(&self) -> u64 {
        self.buffer.map_or(0, |b| b.address)
    }

    /// Whether any of those that stay is new. The others behind them may be, too.
    pub fn has_news(&self) -> bool {
        !self.dirty.is_empty() || self.steady > self.known
    }

    /// Between two barriers: writes what is new to the GPU.
    pub fn write(&mut self, c: &mut Commands) -> Result<()> {
        let each = std::mem::size_of::<T>() as u64;
        let bytes = self.all.len() as u64 * each;
        if self.buffer.is_none_or(|b| b.size < bytes) {
            if let Some(old) = self.buffer.take() {
                c.gpu.destroy_buffer(&old);
            }
            self.buffer = Some(c.gpu.buffer((bytes + bytes / 4).max(4096), Memory::Gpu)?);
            self.known = 0;
        }
        let Some(buffer) = self.buffer else { return Ok(()) };
        // Many small pieces cost more than all of it.
        if self.dirty.len() * 3 > self.known {
            self.known = 0;
        }
        let known = self.known as u32;
        self.dirty.retain(|i| *i < known);
        let mut list = runs(&mut self.dirty);
        if self.all.len() > self.known {
            list.push((known, self.all.len() as u32 - known));
        }
        let room = c.room(list.iter().map(|r| r.1 as u64).sum::<u64>() * each)?;
        let (mut parts, mut at) = (Vec::with_capacity(list.len()), 0);
        for (from, count) in list {
            room.write(at, &self.all[from as usize..(from + count) as usize]);
            parts.push((at, from as u64 * each, count as u64 * each));
            at += count as u64 * each;
        }
        c.copy_parts(&room, &buffer, &parts);
        self.dirty.clear();
        self.known = self.steady;
        Ok(())
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.buffer.iter().for_each(|b| gpu.destroy_buffer(b));
    }
}

/// Numbers as runs of neighbours: the first and how many. Small gaps are written along.
pub(crate) fn runs(all: &mut Vec<u32>) -> Vec<(u32, u32)> {
    all.sort_unstable();
    all.dedup();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &i in all.iter() {
        match out.last_mut() {
            Some((first, count)) if i <= *first + *count + 3 => *count = i - *first + 1,
            _ => out.push((i, 1)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_hold_every_number_once() {
        let mut all: Vec<u32> = (0..400).map(|i| i * i % 1009).collect();
        let runs = runs(&mut all);
        assert!(runs.windows(2).all(|w| w[0].0 + w[0].1 + 3 < w[1].0), "{runs:?}");
        assert!(all.iter().all(|i| runs.iter().filter(|(f, n)| (*f..f + n).contains(i)).count() == 1));
    }
}
