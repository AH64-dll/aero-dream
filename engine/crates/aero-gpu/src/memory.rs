//! Hands out pieces of large blocks of GPU memory, since a driver allows only a few thousand allocations.
use crate::vk::{self, DeviceTable, InstanceTable};
use crate::{check, Result};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

const BLOCK: u64 = 64 << 20;

/// A piece of a block. `kind` and `block` find it again when it is freed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Piece {
    pub memory: u64,
    pub offset: u64,
    pub size: u64,
    /// Where the CPU sees it, or 0.
    pub mapped: usize,
    kind: u32,
    block: u32,
}

/// The free parts of one block, by offset. Neighbours are always joined.
#[derive(Default)]
pub(crate) struct Space {
    free: Vec<(u64, u64)>,
}

impl Space {
    pub fn new(size: u64) -> Self {
        Self { free: vec![(0, size)] }
    }

    /// The smallest free part that fits, to keep large ones whole.
    pub fn take(&mut self, size: u64, align: u64) -> Option<u64> {
        let mut best: Option<(usize, u64, u64)> = None;
        for (i, &(start, length)) in self.free.iter().enumerate() {
            let at = start.next_multiple_of(align);
            let fits = at.checked_add(size).is_some_and(|end| end <= start + length);
            if fits && best.map_or(true, |(_, _, least)| length < least) {
                best = Some((i, at, length));
            }
        }
        let (i, at, length) = best?;
        let start = self.free[i].0;
        let (before, after) = (at - start, start + length - (at + size));
        match (before > 0, after > 0) {
            (true, true) => {
                self.free[i].1 = before;
                self.free.insert(i + 1, (at + size, after));
            }
            (true, false) => self.free[i].1 = before,
            (false, true) => self.free[i] = (at + size, after),
            (false, false) => {
                self.free.remove(i);
            }
        }
        Some(at)
    }

    pub fn give(&mut self, start: u64, size: u64) {
        let i = self.free.iter().position(|f| f.0 > start).unwrap_or(self.free.len());
        self.free.insert(i, (start, size));
        if i + 1 < self.free.len() && start + size == self.free[i + 1].0 {
            self.free[i].1 += self.free[i + 1].1;
            self.free.remove(i + 1);
        }
        if i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == start {
            self.free[i - 1].1 += self.free[i].1;
            self.free.remove(i);
        }
    }

    pub fn is_whole(&self, size: u64) -> bool {
        self.free.len() == 1 && self.free[0] == (0, size)
    }
}

struct Block {
    memory: u64,
    size: u64,
    mapped: usize,
    space: Space,
}

pub(crate) struct Allocator {
    types: Vec<u32>,
    heaps: Vec<u64>,
    /// Two lists for each memory type: buffers, then images, which can't be close neighbours.
    blocks: Vec<Vec<Option<Block>>>,
    pub used: u64,
}

impl Allocator {
    pub fn new(it: &InstanceTable, physical: *mut c_void) -> Self {
        let mut p = vk::PhysicalDeviceMemoryProperties::default();
        (it.get_physical_device_memory_properties)(physical, &mut p);
        let types: Vec<u32> = p.memory_types[..p.memory_type_count as usize].iter().map(|t| t.property_flags).collect();
        let heaps =
            p.memory_types[..types.len()].iter().map(|t| p.memory_heaps[t.heap_index as usize].size).collect();
        let blocks = (0..types.len() * 2).map(|_| Vec::new()).collect();
        Self { types, heaps, blocks, used: 0 }
    }

    /// The first type with all of these properties, or else with the last fallback's.
    fn pick(&self, allowed: u32, wishes: &[u32]) -> Option<usize> {
        for wish in wishes {
            for (i, flags) in self.types.iter().enumerate() {
                // A small window onto the card's memory is too precious for whole blocks.
                let small = flags & 3 == 3 && self.heaps[i] < 1 << 30;
                if allowed >> i & 1 == 1 && flags & wish == *wish && !small {
                    return Some(i);
                }
            }
        }
        None
    }

    pub fn take(
        &mut self,
        dt: &DeviceTable,
        device: *mut c_void,
        needs: &vk::MemoryRequirements,
        wishes: &[u32],
        image: bool,
    ) -> Result<Piece> {
        let kind = self.pick(needs.memory_type_bits, wishes).ok_or("this GPU has no fitting memory")?;
        let align = needs.alignment.max(256);
        // When the card is full, any memory has to do that shaders can reach, and that the CPU can write if it must.
        let cpu = self.types[kind] & (vk::MEMORY_PROPERTY_HOST_VISIBLE_BIT | vk::MEMORY_PROPERTY_HOST_COHERENT_BIT);
        let others = (0..self.types.len()).filter(|i| *i != kind && needs.memory_type_bits >> i & 1 == 1 && self.types[*i] & cpu == cpu);
        let mut full = None;
        for kind in [kind].into_iter().chain(others.collect::<Vec<_>>()) {
            let list = kind * 2 + image as usize;
            if let Some(piece) = self.find(list, needs.size, align) {
                return Ok(piece);
            }
            let size = if needs.size <= BLOCK / 4 { BLOCK } else { needs.size };
            let block = match self.allocate(dt, device, kind, size) {
                Err(why) if full.is_none() => {
                    full = Some(why);
                    self.trim(dt, device);
                    self.allocate(dt, device, kind, size)
                }
                other => other,
            };
            let Ok(block) = block else { continue };
            match self.blocks[list].iter().position(Option::is_none) {
                Some(i) => self.blocks[list][i] = Some(block),
                None => self.blocks[list].push(Some(block)),
            }
            return self.find(list, needs.size, align).ok_or("a new block is too small".into());
        }
        Err(full.unwrap_or("this GPU has no memory left".into()))
    }

    /// Room in a block that is there. Large pieces only go into blocks of their own.
    fn find(&mut self, list: usize, size: u64, align: u64) -> Option<Piece> {
        for (i, block) in self.blocks[list].iter_mut().enumerate() {
            let Some(block) = block else { continue };
            if size > BLOCK / 4 && !(block.size == size && block.space.is_whole(size)) {
                continue;
            }
            if let Some(offset) = block.space.take(size, align) {
                self.used += size;
                let mapped = if block.mapped == 0 { 0 } else { block.mapped + offset as usize };
                return Some(Piece { memory: block.memory, offset, size, mapped, kind: list as u32, block: i as u32 });
            }
        }
        None
    }

    /// Gives back the blocks that nobody uses.
    fn trim(&mut self, dt: &DeviceTable, device: *mut c_void) {
        for slot in self.blocks.iter_mut().flatten() {
            if let Some(block) = slot.take_if(|b| b.space.is_whole(b.size)) {
                (dt.free_memory)(device, block.memory, null());
            }
        }
    }

    fn allocate(&self, dt: &DeviceTable, device: *mut c_void, kind: usize, size: u64) -> Result<Block> {
        let flags = vk::MemoryAllocateFlagsInfo { flags: vk::MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT, ..Default::default() };
        let info = vk::MemoryAllocateInfo {
            next: &flags as *const _ as *const c_void,
            allocation_size: size,
            memory_type_index: kind as u32,
            ..Default::default()
        };
        let mut memory = 0;
        let what = format!("allocating {} MB on the GPU", size >> 20);
        check((dt.allocate_memory)(device, &info, null(), &mut memory), &what)?;
        let mut at: *mut c_void = null_mut();
        if self.types[kind] & vk::MEMORY_PROPERTY_HOST_VISIBLE_BIT != 0 {
            let place = &mut at as *mut *mut c_void;
            check((dt.map_memory)(device, memory, 0, vk::WHOLE_SIZE, 0, place as _), "mapping GPU memory")?;
        }
        Ok(Block { memory, size, mapped: at as usize, space: Space::new(size) })
    }

    pub fn give(&mut self, dt: &DeviceTable, device: *mut c_void, piece: &Piece) {
        self.used -= piece.size;
        let slot = &mut self.blocks[piece.kind as usize][piece.block as usize];
        if let Some(block) = slot {
            block.space.give(piece.offset, piece.size);
            // Ordinary blocks stay for the next allocation. Large ones go back.
            if block.size != BLOCK && block.space.is_whole(block.size) {
                (dt.free_memory)(device, block.memory, null());
                *slot = None;
            }
        }
    }

    pub fn destroy(&mut self, dt: &DeviceTable, device: *mut c_void) {
        for block in self.blocks.iter_mut().flatten().flatten() {
            (dt.free_memory)(device, block.memory, null());
        }
        self.blocks.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Rng;

    #[test]
    fn pieces_never_overlap_and_all_come_back() {
        let (mut space, mut rng, mut held) = (Space::new(1 << 20), Rng::new(3), Vec::<(u64, u64)>::new());
        for _ in 0..20_000 {
            if rng.chance(0.55) {
                let (size, align) = (1 + rng.below(9000) as u64, 1 << rng.below(12));
                if let Some(at) = space.take(size, align) {
                    assert!(at % align == 0 && at + size <= 1 << 20);
                    assert!(held.iter().all(|h| at + size <= h.0 || h.0 + h.1 <= at));
                    held.push((at, size));
                }
            } else if !held.is_empty() {
                let (at, size) = held.swap_remove(rng.below(held.len() as u32) as usize);
                space.give(at, size);
            }
        }
        for (at, size) in held {
            space.give(at, size);
        }
        assert!(space.is_whole(1 << 20));
    }
}
