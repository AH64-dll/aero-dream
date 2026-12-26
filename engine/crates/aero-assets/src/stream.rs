//! Priority-based mip streamer with byte budget, GPU feedback input, and anti-thrashing eviction.
use crate::stream_tex::AtexHeader;
use crate::types::Result;
use std::path::PathBuf;
use std::sync::Arc;

/// Index into the streamer and shader texture descriptor table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureHandle(pub u32);

/// One mip uploaded to the GPU during a streamer tick.
#[derive(Clone, Debug)]
pub struct MipUpload {
    pub handle: TextureHandle,
    pub mip: u32,
    pub bytes: Vec<u8>,
}

/// One mip downgrade performed to satisfy the byte budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MipEviction {
    pub handle: TextureHandle,
    pub new_current_mip: u32,
    pub freed_bytes: usize,
}

/// Results returned by [`TextureStreamer::update`] for the renderer to apply on the GPU.
#[derive(Clone, Debug, Default)]
pub struct StreamStep {
    pub uploads: Vec<MipUpload>,
    pub evictions: Vec<MipEviction>,
    pub resident_bytes: usize,
    pub pending: usize,
}

/// Streaming telemetry for tests and profiling.
#[derive(Clone, Debug, Default)]
pub struct StreamStats {
    pub total_uploads: usize,
    pub total_evictions: usize,
    pub peak_bytes: usize,
    pub resident_bytes: usize,
    pub budget_bytes: usize,
    /// Number of frames where each texture was coarser than requested by the GPU.
    pub too_coarse_frames: Vec<u32>,
}

enum MipSource {
    File(PathBuf),
    Memory(Vec<Vec<u8>>),
    Virtual(Arc<dyn Fn(u32) -> Vec<u8> + Send + Sync>),
}

struct StreamSlot {
    header: AtexHeader,
    source: MipSource,
    /// Finest currently resident mip (`0` = full resolution, `base_mip` = `<= 64x64`).
    current_mip: u32,
    /// Best mip requested this frame (or `u32::MAX` if not requested).
    wanted_mip: u32,
    priority: f32,
    last_requested_frame: u64,
    last_loaded_frame: u64,
    streak_frames: u32,
    resident_bytes: usize,
    too_coarse_frames: u32,
    base_bytes: usize,
}

/// Manages streaming mips for textures whose base tail (`<= 64x64`) is always resident.
pub struct TextureStreamer {
    slots: Vec<StreamSlot>,
    budget_bytes: usize,
    resident_bytes: usize,
    peak_bytes: usize,
    frame: u64,
    /// Minimum frames a loaded/requested mip stays protected from eviction (prevents thrashing).
    pub min_resident_frames: u64,
    /// Under high memory pressure, require consecutive frames of demand before promoting.
    pub promote_streak: u32,
    total_uploads: usize,
    total_evictions: usize,
}

impl TextureStreamer {
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            slots: Vec::new(),
            budget_bytes,
            resident_bytes: 0,
            peak_bytes: 0,
            frame: 0,
            min_resident_frames: 24,
            promote_streak: 2,
            total_uploads: 0,
            total_evictions: 0,
        }
    }

    pub fn set_budget_bytes(&mut self, budget_bytes: usize) {
        self.budget_bytes = budget_bytes;
    }

    /// Registers an `ATEX` file on disk, immediately reading and returning the base tail (`<= 64x64`).
    pub fn register_file(&mut self, path: PathBuf) -> Result<(TextureHandle, Vec<Vec<u8>>)> {
        let (header, base_mips) = AtexHeader::read_base_from_file(&path)?;
        let base_bytes = header.base_bytes as usize;
        let current_mip = header.base_mip;
        let handle = TextureHandle(self.slots.len() as u32);
        self.resident_bytes += base_bytes;
        self.peak_bytes = self.peak_bytes.max(self.resident_bytes);
        self.slots.push(StreamSlot {
            header,
            source: MipSource::File(path),
            current_mip,
            wanted_mip: current_mip,
            priority: 0.0,
            last_requested_frame: 0,
            last_loaded_frame: 0,
            streak_frames: 0,
            resident_bytes: base_bytes,
            too_coarse_frames: 0,
            base_bytes,
        });
        Ok((handle, base_mips))
    }

    /// Registers an in-memory texture whose mips are already decoded/compressed (`0` = finest).
    pub fn register_memory(&mut self, header: AtexHeader, mips: Vec<Vec<u8>>) -> TextureHandle {
        let base_bytes = header.base_bytes as usize;
        let current_mip = header.base_mip;
        let handle = TextureHandle(self.slots.len() as u32);
        self.resident_bytes += base_bytes;
        self.peak_bytes = self.peak_bytes.max(self.resident_bytes);
        self.slots.push(StreamSlot {
            header,
            source: MipSource::Memory(mips),
            current_mip,
            wanted_mip: current_mip,
            priority: 0.0,
            last_requested_frame: 0,
            last_loaded_frame: 0,
            streak_frames: 0,
            resident_bytes: base_bytes,
            too_coarse_frames: 0,
            base_bytes,
        });
        handle
    }

    /// Registers a lazily-supplied texture (useful for large simulations without disk bloat).
    pub fn register_virtual(
        &mut self,
        header: AtexHeader,
        loader: Arc<dyn Fn(u32) -> Vec<u8> + Send + Sync>,
    ) -> TextureHandle {
        let base_bytes = header.base_bytes as usize;
        let current_mip = header.base_mip;
        let handle = TextureHandle(self.slots.len() as u32);
        self.resident_bytes += base_bytes;
        self.peak_bytes = self.peak_bytes.max(self.resident_bytes);
        self.slots.push(StreamSlot {
            header,
            source: MipSource::Virtual(loader),
            current_mip,
            wanted_mip: current_mip,
            priority: 0.0,
            last_requested_frame: 0,
            last_loaded_frame: 0,
            streak_frames: 0,
            resident_bytes: base_bytes,
            too_coarse_frames: 0,
            base_bytes,
        });
        handle
    }

    /// Requests mip `wanted_mip` (0 = finest) for `handle` with explicit `priority`.
    pub fn request(&mut self, handle: TextureHandle, wanted_mip: u32, priority: f32) {
        let Some(slot) = self.slots.get_mut(handle.0 as usize) else { return };
        let clamped = wanted_mip.min(slot.header.base_mip);
        if slot.last_requested_frame != self.frame {
            slot.streak_frames = if slot.last_requested_frame + 1 == self.frame {
                slot.streak_frames.saturating_add(1)
            } else {
                1
            };
            slot.wanted_mip = clamped;
            slot.priority = priority.max(0.0);
            slot.last_requested_frame = self.frame;
        } else {
            if clamped < slot.wanted_mip {
                slot.wanted_mip = clamped;
            }
            if priority > slot.priority {
                slot.priority = priority;
            }
        }
    }

    /// Applies a GPU mip feedback list of `(texture_number, wanted_mip)` pairs for the current frame.
    pub fn submit_gpu_feedback(&mut self, feedback: &[(u32, u32)]) {
        for &(tex_id, wanted_mip) in feedback {
            let Some(slot) = self.slots.get(tex_id as usize) else { continue };
            let deficit = slot.current_mip.saturating_sub(wanted_mip);
            let prio = if deficit > 0 { 1.0 + deficit as f32 } else { 0.25 };
            self.request(TextureHandle(tex_id), wanted_mip, prio);
        }
    }

    pub fn current_mip(&self, handle: TextureHandle) -> Option<u32> {
        self.slots.get(handle.0 as usize).map(|s| s.current_mip)
    }

    pub fn resident_bytes(&self) -> usize {
        self.resident_bytes
    }

    pub fn stats(&self) -> StreamStats {
        StreamStats {
            total_uploads: self.total_uploads,
            total_evictions: self.total_evictions,
            peak_bytes: self.peak_bytes,
            resident_bytes: self.resident_bytes,
            budget_bytes: self.budget_bytes,
            too_coarse_frames: self.slots.iter().map(|s| s.too_coarse_frames).collect(),
        }
    }

    /// Advances one frame: evicts cold mips when needed and loads highest-priority finer mips.
    pub fn update(&mut self, max_loads: usize, max_bytes: usize) -> StreamStep {
        let mut step = StreamStep::default();
        let now = self.frame;

        // First collect requested promotions ordered by `(priority desc, deficit desc, handle asc)`.
        let mut reqs: Vec<(f32, u32, usize)> = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.last_requested_frame == now && slot.wanted_mip < slot.current_mip {
                let deficit = slot.current_mip - slot.wanted_mip;
                reqs.push((slot.priority, deficit, i));
            }
        }
        reqs.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
        });

        let mut loaded = 0usize;
        let mut loaded_bytes = 0usize;
        let high_water = (self.budget_bytes * 4) / 5;

        for (_, _, idx) in reqs {
            if loaded >= max_loads || loaded_bytes >= max_bytes {
                break;
            }
            // Anti-thrash: under memory pressure require sustained demand before promoting.
            if self.resident_bytes >= high_water && self.slots[idx].streak_frames < self.promote_streak {
                continue;
            }
            // Step coarsest-to-finest one mip at a time so partial progress is immediately visible.
            let next_mip = self.slots[idx].current_mip - 1;
            let need = self.slots[idx].header.mips[next_mip as usize].len as usize;
            if need > self.budget_bytes || self.slots[idx].resident_bytes + need > self.budget_bytes {
                continue;
            }
            if loaded_bytes + need > max_bytes && loaded > 0 {
                continue;
            }
            // Evict cold non-protected finest mips until `need` fits within budget.
            if !self.make_room(need, idx, now, &mut step.evictions) {
                continue;
            }
            let bytes = self.fetch_mip(idx, next_mip);
            let Ok(data) = bytes else { continue };
            let dlen = data.len();
            let slot = &mut self.slots[idx];
            slot.current_mip = next_mip;
            slot.last_loaded_frame = now;
            slot.resident_bytes += dlen;
            self.resident_bytes += dlen;
            self.peak_bytes = self.peak_bytes.max(self.resident_bytes);
            self.total_uploads += 1;
            loaded += 1;
            loaded_bytes += dlen;
            step.uploads.push(MipUpload { handle: TextureHandle(idx as u32), mip: next_mip, bytes: data });
        }

        // Count frames each requested texture remains coarser than wanted.
        let mut pending = 0usize;
        for slot in &mut self.slots {
            if slot.last_requested_frame == now && slot.wanted_mip < slot.current_mip {
                slot.too_coarse_frames += 1;
                pending += 1;
            }
        }
        step.resident_bytes = self.resident_bytes;
        step.pending = pending;
        self.frame += 1;
        step
    }

    /// Returns up to `max_loads` next mips to pre-read on a worker thread (highest priority first).
    pub fn next_upgrades(&self, max_loads: usize) -> Vec<(TextureHandle, u32, PathBuf, AtexHeader)> {
        let now = self.frame;
        let high_water = (self.budget_bytes * 4) / 5;
        let mut reqs: Vec<(f32, u32, usize)> = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.last_requested_frame == now && slot.wanted_mip < slot.current_mip {
                if self.resident_bytes >= high_water && slot.streak_frames < self.promote_streak {
                    continue;
                }
                reqs.push((slot.priority, slot.current_mip - slot.wanted_mip, i));
            }
        }
        reqs.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
        let mut out = Vec::new();
        for (_, _, idx) in reqs.into_iter().take(max_loads) {
            let slot = &self.slots[idx];
            if let MipSource::File(path) = &slot.source {
                let next_mip = slot.current_mip - 1;
                out.push((TextureHandle(idx as u32), next_mip, path.clone(), slot.header.clone()));
            }
        }
        out
    }

    /// Applies a pre-loaded mip without disk I/O, evicting cold or excess mips to stay in budget.
    pub fn apply_ready_mip(
        &mut self,
        handle: TextureHandle,
        mip: u32,
        data: Vec<u8>,
        max_bytes: usize,
    ) -> Option<StreamStep> {
        let idx = handle.0 as usize;
        let now = self.frame;
        let (current_mip, need, resident_slot) = {
            let s = self.slots.get(idx)?;
            (s.current_mip, data.len(), s.resident_bytes)
        };
        if current_mip == 0 || mip + 1 != current_mip {
            return None;
        }
        if need > self.budget_bytes || resident_slot + need > self.budget_bytes || need > max_bytes {
            return None;
        }
        let mut step = StreamStep::default();
        if !self.make_room(need, idx, now, &mut step.evictions) {
            return None;
        }
        let slot = &mut self.slots[idx];
        slot.current_mip = mip;
        slot.last_loaded_frame = now;
        slot.resident_bytes += need;
        self.resident_bytes += need;
        self.peak_bytes = self.peak_bytes.max(self.resident_bytes);
        self.total_uploads += 1;
        step.uploads.push(MipUpload { handle, mip, bytes: data });
        step.resident_bytes = self.resident_bytes;
        Some(step)
    }

    /// Advances the streamer's frame counter when using async [`Self::next_upgrades`] / [`Self::apply_ready_mip`].
    pub fn advance_frame(&mut self) {
        let now = self.frame;
        for slot in &mut self.slots {
            if slot.last_requested_frame == now && slot.wanted_mip < slot.current_mip {
                slot.too_coarse_frames += 1;
            }
        }
        self.frame += 1;
    }

    fn make_room(&mut self, need: usize, protect_idx: usize, now: u64, evictions: &mut Vec<MipEviction>) -> bool {
        while self.resident_bytes + need > self.budget_bytes {
            // Tier 0: unseen textures past cooldown. Tier 1: visible textures holding excess finer mips.
            let mut best: Option<(u8, u64, u32, usize)> = None;
            for (i, s) in self.slots.iter().enumerate() {
                if i == protect_idx || s.current_mip >= s.header.base_mip {
                    continue;
                }
                if now.saturating_sub(s.last_loaded_frame) < self.min_resident_frames {
                    continue;
                }
                let unseen = now.saturating_sub(s.last_requested_frame) >= self.min_resident_frames;
                let excess = s.last_requested_frame == now
                    && s.wanted_mip != u32::MAX
                    && s.current_mip < s.wanted_mip;
                let (tier, age, excess_levels) = if unseen {
                    (0u8, s.last_requested_frame, s.header.base_mip - s.current_mip)
                } else if excess {
                    (1u8, s.last_requested_frame, s.wanted_mip - s.current_mip)
                } else {
                    continue;
                };
                let better = match best {
                    None => true,
                    Some((bt, ba, be, bi)) => {
                        tier < bt
                            || (tier == bt && age < ba)
                            || (tier == bt && age == ba && excess_levels > be)
                            || (tier == bt && age == ba && excess_levels == be && i < bi)
                    }
                };
                if better {
                    best = Some((tier, age, excess_levels, i));
                }
            }
            let Some((_, _, _, victim)) = best else {
                // No cold or excess texture can be evicted without thrashing -> defer promotion cleanly.
                return false;
            };
            let s = &mut self.slots[victim];
            let freed = s.header.mips[s.current_mip as usize].len as usize;
            s.current_mip += 1;
            s.resident_bytes = s.resident_bytes.saturating_sub(freed).max(s.base_bytes);
            self.resident_bytes = self.resident_bytes.saturating_sub(freed);
            self.total_evictions += 1;
            evictions.push(MipEviction {
                handle: TextureHandle(victim as u32),
                new_current_mip: s.current_mip,
                freed_bytes: freed,
            });
        }
        true
    }

    fn fetch_mip(&self, idx: usize, mip: u32) -> Result<Vec<u8>> {
        let slot = &self.slots[idx];
        match &slot.source {
            MipSource::File(path) => slot.header.read_mip_from_file(path, mip as usize),
            MipSource::Memory(mips) => Ok(mips.get(mip as usize).cloned().unwrap_or_default()),
            MipSource::Virtual(f) => Ok(f(mip)),
        }
    }
}

#[cfg(test)]
mod tests_2gb {
    use super::*;
    use crate::stream_tex::encode_atex;
    use aero_codec::BcFormat;

    #[test]
    fn stream_2gb_virtual_pool_within_256mb_budget() {
        // 1,600 x 1024x1024 BC7 textures = ~2.13 GB total with full mip chains.
        let mut dims = Vec::new();
        let (mut cw, mut ch) = (1024u32, 1024u32);
        let mut dummy_mips = Vec::new();
        for _ in 0..11 {
            let sz = BcFormat::Bc7.encoded_size(cw, ch).unwrap();
            dims.push(sz);
            dummy_mips.push(vec![0u8; sz]);
            cw = (cw / 2).max(1);
            ch = (ch / 2).max(1);
        }
        let template_bytes = encode_atex(1024, 1024, Some(BcFormat::Bc7), 1, &dummy_mips);
        let (hdr, _) = AtexHeader::from_bytes_base(&template_bytes).unwrap();
        let per_tex_total: usize = dims.iter().sum();
        let count = (2usize * 1024 * 1024 * 1024 + per_tex_total - 1) / per_tex_total;
        assert!(count * per_tex_total >= 2 * 1024 * 1024 * 1024);

        let budget = 256 * 1024 * 1024;
        let mut s = TextureStreamer::new(budget);
        let sizes = Arc::new(dims);
        let handles: Vec<_> = (0..count)
            .map(|_| {
                let sz = sizes.clone();
                s.register_virtual(hdr.clone(), Arc::new(move |m| vec![0u8; sz[m as usize]]))
            })
            .collect();

        // Simulate 40 visible textures requesting mip 0 while camera sweeps across chunks.
        for frame in 0..60u32 {
            let base = ((frame / 30) as usize) * 80;
            let fb: Vec<(u32, u32)> = (0..40).map(|i| ((base + i) as u32, 0)).collect();
            s.submit_gpu_feedback(&fb);
            let step = s.update(16, 16 * 1024 * 1024);
            assert!(step.resident_bytes <= budget, "exceeded 256 MB budget: {}", step.resident_bytes);
        }
        // Visible textures in the steady view should all reach mip 0 with zero loss.
        let reached = (80..120).filter(|&i| s.current_mip(handles[i]) == Some(0)).count();
        assert_eq!(reached, 40, "visible set did not reach full resolution ({reached}/40)");
        let st = s.stats();
        assert!(st.peak_bytes <= budget);
        println!(
            "2GB stream: {} textures ({:.2} GB), peak={:.1} MB / 256 MB, uploads={}, evictions={}",
            count,
            (count * per_tex_total) as f64 / (1024.0 * 1024.0 * 1024.0),
            st.peak_bytes as f64 / (1024.0 * 1024.0),
            st.total_uploads,
            st.total_evictions,
        );
    }
}
