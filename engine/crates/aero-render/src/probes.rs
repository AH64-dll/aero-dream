//! Light from everywhere: probes in the air that rays refresh a few at a time. Matches `shaders/render/around.glsl`.
//! One view owns them, since they remember.
use crate::Result;
use aero_gpu::{Buffer, Commands, Gpu, Memory, Pipeline};

const GRID: u64 = 24 * 16 * 24;
const GRIDS: u64 = 4;
const PROBES: u64 = GRID * GRIDS;

pub struct Probes {
    pub lights: Buffer,
    pub spans: Buffer,
    pub wanted: Buffer,
    picked: Buffer,
    is_new: bool,
}

/// Refreshed in one frame. Each costs 64 rays, and some more from what they meet.
const MOST: u32 = 1536;

#[repr(C)]
#[derive(Clone, Copy)]
struct Push {
    frame: u64,
    picked: u64,
    most: u32,
    pass: u32,
    /// Of those that already know their light. New ones may take all.
    steady: u32,
}

impl Probes {
    pub fn new(gpu: &mut Gpu) -> Result<Probes> {
        Ok(Probes {
            lights: gpu.buffer(PROBES * 32, Memory::Gpu)?,
            spans: gpu.buffer(PROBES * 256, Memory::Gpu)?,
            wanted: gpu.buffer(PROBES * 4, Memory::Gpu)?,
            picked: gpu.buffer(32 + MOST as u64 * 4, Memory::Gpu)?,
            is_new: true,
        })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        [self.lights, self.spans, self.wanted, self.picked].iter().for_each(|b| gpu.destroy_buffer(b));
    }

    /// Nobody must read what a new buffer happens to hold.
    pub fn prepare(&mut self, c: &mut Commands) {
        if std::mem::take(&mut self.is_new) {
            [self.lights, self.spans, self.wanted, self.picked].iter().for_each(|b| c.fill(b, 0));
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

    pub fn refresh(&self, c: &mut Commands, pick: &Pipeline, trace: &Pipeline, frame: u64, spares: bool, is_slow: bool) {
        let most = if spares { MOST / 2 } else { MOST };
        // On a small chip a turn may take longer.
        let steady = if is_slow { most * 3 / 8 } else { most * 3 / 4 };
        let push = |pass| Push { frame, picked: self.picked.address, most, pass, steady };
        c.dispatch(pick, &push(0), [1, 1, 1]);
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        c.dispatch(pick, &push(1), [(PROBES as u32).div_ceil(64), 1, 1]);
        c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::INDIRECT);
        c.dispatch_indirect(trace, &push(2), &self.picked, 0);
    }
}
