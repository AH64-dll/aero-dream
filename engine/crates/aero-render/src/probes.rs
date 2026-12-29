//! Light from everywhere: probes in the air that rays refresh a few at a time. Matches `shaders/render/around.glsl`.
//! One view owns them, since they remember.
use crate::Result;
use aero_gpu::{Buffer, Commands, Gpu, Memory, Pipeline};

const GRID: u64 = 24 * 16 * 24;
const GRIDS: u64 = 4;
const PROBES: u64 = GRID * GRIDS;
const KNOWN: u64 = 1 << 17;
/// Bytes of one.
const ASK: u64 = 48;

pub struct Probes {
    pub lights: Buffer,
    pub spans: Buffer,
    pub wanted: Buffer,
    /// Light at places that rays met, see `known.glsl`.
    pub known: Buffer,
    pub picked: Buffer,
    /// What the rays of the chosen probes brought.
    pub came: Buffer,
    /// See `known.glsl`.
    pub asks: Buffer,
    pub most_asks: u32,
    is_new: bool,
}

/// Refreshed in one frame. Each costs 64 rays, and some more from what they meet.
const MOST: u32 = 1536;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Push {
    frame: u64,
    picked: u64,
    came: u64,
    most: u32,
    pass: u32,
    /// Of those that already know their light. New ones may take all.
    steady: u32,
}

impl Probes {
    /// `rays` is how many gather light in one frame.
    pub fn new(gpu: &mut Gpu, rays: u32) -> Result<Probes> {
        // All half-resolution pixels and all probe rays may miss together.
        // A partially filled queue would discard arbitrary work at a cut.
        let most_asks = rays + MOST * 64;
        Ok(Probes {
            lights: gpu.buffer(PROBES * 32, Memory::Gpu)?,
            spans: gpu.buffer(PROBES * 256, Memory::Gpu)?,
            wanted: gpu.buffer(PROBES * 4, Memory::Gpu)?,
            // Two 16-byte estimates and one 4-byte arbitration word per cell.
            known: gpu.buffer(KNOWN * 36, Memory::Gpu)?,
            picked: gpu.buffer(32 + MOST as u64 * 4, Memory::Gpu)?,
            came: gpu.buffer(MOST as u64 * 64 * 8, Memory::Gpu)?,
            asks: gpu.buffer(32 + most_asks as u64 * ASK, Memory::Gpu)?,
            most_asks,
            is_new: true,
        })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        [self.lights, self.spans, self.wanted, self.known, self.picked, self.came, self.asks].iter().for_each(|b| gpu.destroy_buffer(b));
    }

    pub(crate) fn cut(&mut self) {
        self.is_new = true;
    }

    /// Nobody must read what a new buffer happens to hold.
    pub fn prepare(&mut self, c: &mut Commands) {
        if std::mem::take(&mut self.is_new) {
            [self.lights, self.spans, self.wanted, self.known, self.picked].iter().for_each(|b| c.fill(b, 0));
            c.barrier(Commands::COPY, Commands::COMPUTE);
        }
    }

    /// Takes over what another view knows. What it asked for doesn't matter here.
    pub fn learn(&mut self, c: &mut Commands, other: &Probes) {
        if other.is_new {
            return;
        }
        self.prepare(c);
        c.barrier(Commands::COMPUTE, Commands::COPY);
        c.copy_buffer(&other.lights, &self.lights, self.lights.size);
        c.copy_buffer(&other.spans, &self.spans, self.spans.size);
        c.barrier(Commands::COPY, Commands::COMPUTE);
    }

    pub(crate) fn push(&self, frame: u64) -> Push {
        Push { frame, picked: self.picked.address, came: self.came.address, most: 0, pass: 0, steady: 0 }
    }

    /// Which ones get new light in this frame.
    pub fn choose(&self, c: &mut Commands, pick: &Pipeline, frame: u64, spares: bool, is_slow: bool, ordered: bool) {
        let most = if spares { MOST / 2 } else { MOST };
        // On a small chip a turn may take longer.
        let steady = if is_slow { most * 3 / 8 } else { most * 3 / 4 };
        let push = |pass| Push { most, pass, steady, ..self.push(frame) };
        c.dispatch(pick, &push(0), [1, 1, 1]);
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        // Stable selection in three passes. Mask candidates, prefix-sum counts,
        // then publish a bounded ordered list before the ray buffer is reused.
        const BLOCKS: u32 = PROBES as u32 / 64;
        c.dispatch(pick, &push(1), [BLOCKS, 1, 1]);
        if ordered {
            for (pass, groups) in [(2, 1), (3, BLOCKS)] {
                c.barrier(Commands::COMPUTE, Commands::COMPUTE);
                c.dispatch(pick, &push(pass), [groups, 1, 1]);
            }
        }
        c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::INDIRECT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_probe_dispatch_covers_every_cell_once() {
        let picker = include_str!("../../../shaders/render/probe_pick.comp.glsl");
        assert!(picker.contains("gl_GlobalInvocationID.x * 7919u"));
        assert_eq!(PROBES % (64 * 64), 0);
        assert!(PROBES / 64 * 16 <= u64::from(MOST) * 64 * 8);
        for frame in [0, 1, PROBES - 1] {
            let mut seen = vec![false; PROBES as usize];
            for lane in 0..PROBES {
                let cell = (lane * 7919 + frame * 2377) % PROBES;
                assert!(!std::mem::replace(&mut seen[cell as usize], true));
            }
        }
    }
}
