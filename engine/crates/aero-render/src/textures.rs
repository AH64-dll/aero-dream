//! GPU-steered material texture streaming backed by `TextureStreamer`.
//!
//! Base mips (`<= 64x64`) load on a background thread; finer mips are read on a separate worker
//! thread and applied within a 0.5 ms CPU budget per frame. When a texture changes resolution,
//! all overlapping mip levels are copied directly on the GPU from the previous image so the render
//! thread never reads lower levels from disk. Each frame clears and writes a triple-buffered 8x8
//! feedback buffer encoding signed relative mip levels (`rel_lod + 16`), decoded two frames later
//! using the exact `current_mip` snapshot from the recording frame.
use crate::Result;
use aero_assets::{AtexHeader, BcFormat, PictureFile, StreamStats, TextureHandle, TextureStreamer};
use aero_gpu::{Buffer, Commands, Format, Gpu, Image, ImageDesc, Memory};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// Resident streaming budget across all material textures (256 MiB).
const DEFAULT_BUDGET_BYTES: u64 = 256 << 20;
/// Maximum GPU bytes uploaded per frame when not waiting (fits comfortably in the 16 MiB arena).
const MOST_NEW_BYTES: usize = 8 << 20;
/// Maximum CPU time spent uploading mips per frame (0.5 ms).
const CPU_UPLOAD_BUDGET_US: u64 = 500;
/// Maximum concurrent background mip reads queued per frame.
const MAX_QUEUED_MIPS: usize = 8;
/// Frames per step when fading `min_lod` from `1.0` to `0.0` on a newly promoted mip.
const FADE_STEP: f32 = 0.125;
/// Bias added to signed relative mip levels in the feedback buffer (`0..=31` encodes `-16..=+15`).
const REL_LOD_BIAS: i32 = 16;
/// Upper bound on bindless texture descriptor table slots tracked for `min_lod` and `current_mip`.
const MAX_TRACKED_TEX: usize = 32_768;
/// Frames before an unused texture is eligible to be forgotten.
const KEEPS: u32 = 1200;

struct BaseReady {
    path: PathBuf,
    header: AtexHeader,
    base_mips: Vec<Vec<u8>>,
}

type BaseAnswer = std::result::Result<BaseReady, (PathBuf, String)>;

struct MipReadReq {
    handle: TextureHandle,
    mip: u32,
    path: PathBuf,
    header: AtexHeader,
}

struct MipReadDone {
    handle: TextureHandle,
    mip: u32,
    data: std::result::Result<Vec<u8>, String>,
}

struct Kept {
    handle: Option<TextureHandle>,
    header: Option<AtexHeader>,
    mips: Vec<Vec<u8>>,
    image: Option<Image>,
    current_mip: u32,
    bytes: u64,
    has_holes: bool,
    seen: u32,
    min_lod: f32,
    ready: bool,
}

/// Triple-buffered readback ring so GPU feedback is read back without waiting.
struct FeedbackRing {
    buffers: [Option<Buffer>; 3],
    snapshots: [BTreeMap<u32, (TextureHandle, u32)>; 3],
    tiles: u32,
    wrote_frame: [u64; 3],
    sent_frame: [u64; 3],
    consumed: [bool; 3],
}

impl Default for FeedbackRing {
    fn default() -> Self {
        Self {
            buffers: [None, None, None],
            snapshots: [BTreeMap::new(), BTreeMap::new(), BTreeMap::new()],
            tiles: 0,
            wrote_frame: [u64::MAX; 3],
            sent_frame: [u64::MAX; 3],
            consumed: [true; 3],
        }
    }
}

pub(crate) struct Textures {
    streamer: TextureStreamer,
    known: BTreeMap<PathBuf, Kept>,
    by_handle: BTreeMap<u32, PathBuf>,
    by_tex_id: BTreeMap<u32, (TextureHandle, u32)>,
    ask_base: Sender<PathBuf>,
    base_rx: Receiver<BaseAnswer>,
    ask_mip: Sender<MipReadReq>,
    mip_rx: Receiver<MipReadDone>,
    in_flight_mips: BTreeSet<(TextureHandle, u32)>,
    min_lods: Vec<f32>,
    current_mips: Vec<u32>,
    feedback: FeedbackRing,
    feedback_active: bool,
    bytes: u64,
    frame: u64,
    /// Another number whenever `number` or `has_holes` may give another answer.
    pub changes: u64,
    pub troubles: Vec<String>,
}

fn read_bases(asked: Receiver<PathBuf>, answers: Sender<BaseAnswer>) {
    while let Ok(path) = asked.recv() {
        match AtexHeader::read_base_from_file(&path) {
            Ok((header, base_mips)) => {
                let _ = answers.send(Ok(BaseReady { path, header, base_mips }));
            }
            Err(e) => {
                let _ = answers.send(Err((path, e.to_string())));
            }
        }
    }
}

fn read_mips(asked: Receiver<MipReadReq>, answers: Sender<MipReadDone>) {
    while let Ok(req) = asked.recv() {
        let data = req.header.read_mip_from_file(&req.path, req.mip as usize).map_err(|e| e.to_string());
        let _ = answers.send(MipReadDone { handle: req.handle, mip: req.mip, data });
    }
}

impl Default for Textures {
    fn default() -> Self {
        let (ask_base, asked_base) = channel();
        let (base_tx, base_rx) = channel();
        std::thread::spawn(move || read_bases(asked_base, base_tx));
        let (ask_mip, asked_mip) = channel();
        let (mip_tx, mip_rx) = channel();
        std::thread::spawn(move || read_mips(asked_mip, mip_tx));
        Self {
            streamer: TextureStreamer::new(DEFAULT_BUDGET_BYTES as usize),
            known: BTreeMap::new(),
            by_handle: BTreeMap::new(),
            by_tex_id: BTreeMap::new(),
            ask_base,
            base_rx,
            ask_mip,
            mip_rx,
            in_flight_mips: BTreeSet::new(),
            min_lods: vec![0.0; 16],
            current_mips: vec![0u32; 16],
            feedback: FeedbackRing::default(),
            feedback_active: false,
            bytes: 0,
            frame: 0,
            changes: 1,
            troubles: Vec::new(),
        }
    }
}

impl Textures {
    pub fn set_budget_bytes(&mut self, bytes: u64) {
        self.streamer.set_budget_bytes(bytes as usize);
    }

    pub fn resident_bytes(&self) -> u64 {
        self.bytes
    }

    #[allow(dead_code)]
    pub fn streamer_stats(&self) -> StreamStats {
        self.streamer.stats()
    }

    #[allow(dead_code)]
    pub fn current_mip(&self, file: &PictureFile) -> Option<u32> {
        let PictureFile::Ready(path) = file else { return None };
        self.known.get(path).map(|k| k.current_mip)
    }

    /// Shader descriptor number for `file`, or `0` while its base tail (`<= 64x64`) is loading.
    pub fn number(&mut self, file: &PictureFile) -> u32 {
        let PictureFile::Ready(path) = file else { return 0 };
        if let Some(kept) = self.known.get_mut(path) {
            kept.seen = self.frame as u32;
            // Fallback demand only when GPU feedback has not been bound yet.
            if !self.feedback_active {
                if let Some(h) = kept.handle {
                    self.streamer.request(h, 0, 1.0);
                }
            }
            return kept.image.map_or(0, |i| i.texture);
        }
        let _ = self.ask_base.send(path.clone());
        self.known.insert(
            path.clone(),
            Kept {
                handle: None,
                header: None,
                mips: Vec::new(),
                image: None,
                current_mip: u32::MAX,
                bytes: 0,
                has_holes: false,
                seen: self.frame as u32,
                min_lod: 0.0,
                ready: false,
            },
        );
        0
    }

    pub fn has_holes(&self, file: &PictureFile) -> bool {
        matches!(file, PictureFile::Ready(path) if self.known.get(path).is_some_and(|k| k.has_holes))
    }

    /// Per-texture `min_lod` clamp values for smooth mip fade-in (`0.0` once settled).
    pub fn min_lods(&self) -> &[f32] {
        &self.min_lods
    }

    /// Per-texture currently loaded top mip index (relative to the full texture pyramid).
    pub fn current_mips(&self) -> &[u32] {
        &self.current_mips
    }

    /// Clears and prepares this frame's 8x8-tile feedback buffer and snapshots live mip levels.
    pub fn prepare_feedback(
        &mut self,
        c: &mut Commands,
        width: u32,
        height: u32,
    ) -> Result<(u64, u32, u32)> {
        let tw = width.div_ceil(8).max(1);
        let th = height.div_ceil(8).max(1);
        let tiles = tw * th;
        if self.feedback.tiles != tiles {
            for slot in &mut self.feedback.buffers {
                if let Some(old) = slot.take() {
                    c.gpu.destroy_buffer(&old);
                }
            }
            self.feedback.tiles = tiles;
            self.feedback.wrote_frame = [u64::MAX; 3];
            self.feedback.sent_frame = [u64::MAX; 3];
            self.feedback.consumed = [true; 3];
            for snap in &mut self.feedback.snapshots {
                snap.clear();
            }
        }
        let slot = (self.frame % 3) as usize;
        if self.feedback.buffers[slot].is_none() {
            let bytes = (tiles as u64 * 4).max(16);
            self.feedback.buffers[slot] = Some(c.gpu.buffer(bytes, Memory::Readback)?);
        }
        let buf = self.feedback.buffers[slot].as_ref().unwrap();
        let addr = buf.address;
        c.fill(buf, 0);
        c.barrier(Commands::COPY, Commands::COMPUTE);
        self.feedback.snapshots[slot] = self.by_tex_id.clone();
        self.feedback.wrote_frame[slot] = self.frame;
        self.feedback.sent_frame[slot] = c.gpu.sent() + 1;
        self.feedback.consumed[slot] = false;
        self.feedback_active = true;
        Ok((addr, tw, th))
    }

    /// Decodes completed signed feedback buffers without waiting, using each frame's `current_mip`.
    pub fn consume_feedback(&mut self, gpu: &Gpu) {
        let mut latest_slot: Option<(u64, usize)> = None;
        for slot in 0..3 {
            if self.feedback.consumed[slot] || self.feedback.wrote_frame[slot] == u64::MAX {
                continue;
            }
            let sent = self.feedback.sent_frame[slot];
            if sent == u64::MAX || !gpu.is_done(sent) {
                continue;
            }
            let wf = self.feedback.wrote_frame[slot];
            if latest_slot.is_none_or(|(best, _)| wf > best) {
                latest_slot = Some((wf, slot));
            }
        }
        let Some((_, slot)) = latest_slot else { return };
        // Mark all older completed slots consumed so stale feedback cannot override newer views.
        let picked_frame = self.feedback.wrote_frame[slot];
        for s in 0..3 {
            if !self.feedback.consumed[s] && self.feedback.wrote_frame[s] <= picked_frame {
                self.feedback.consumed[s] = true;
            }
        }
        let Some(buf) = &self.feedback.buffers[slot] else { return };
        let samples = buf.read::<u32>(0, self.feedback.tiles as usize);
        let snap = &self.feedback.snapshots[slot];
        let mut wanted: BTreeMap<u32, u32> = BTreeMap::new();
        for &entry in &samples {
            if entry == 0 {
                continue;
            }
            let tex_id = entry >> 8;
            let rel_mip = (entry & 0xFF) as i32 - REL_LOD_BIAS;
            if let Some(&(h, cur_mip)) = snap.get(&tex_id) {
                let abs_mip = (cur_mip as i32 + rel_mip).clamp(0, 15) as u32;
                wanted
                    .entry(h.0)
                    .and_modify(|m| *m = (*m).min(abs_mip))
                    .or_insert(abs_mip);
            }
        }
        if !wanted.is_empty() {
            let pairs: Vec<(u32, u32)> = wanted.into_iter().collect();
            self.streamer.submit_gpu_feedback(&pairs);
        }
    }

    fn is_waiting(&self) -> bool {
        self.known.values().any(|k| !k.ready)
    }

    fn ensure_tex_slot(&mut self, tex_id: u32) {
        let idx = (tex_id as usize).min(MAX_TRACKED_TEX - 1);
        if idx >= self.min_lods.len() {
            let new_len = (idx + 1).next_power_of_two().min(MAX_TRACKED_TEX);
            self.min_lods.resize(new_len, 0.0);
            self.current_mips.resize(new_len, 0);
        }
    }

    /// Uploads base tails and streamed mips without disk reads on the render thread during play.
    pub fn load(&mut self, c: &mut Commands, waits: bool) -> Result<()> {
        let start = Instant::now();
        self.frame += 1;

        for k in self.known.values_mut() {
            if k.min_lod > 0.0 {
                k.min_lod = (k.min_lod - FADE_STEP).max(0.0);
                if let Some(img) = k.image {
                    let idx = img.texture as usize;
                    if idx < self.min_lods.len() {
                        self.min_lods[idx] = k.min_lod;
                    }
                }
            }
        }

        // 1. Drain newly ready base tails (`<= 64x64`).
        loop {
            let next = if waits && self.is_waiting() {
                self.base_rx.recv_timeout(Duration::from_secs(20)).ok()
            } else {
                self.base_rx.try_recv().ok()
            };
            match next {
                Some(Ok(base)) => {
                    self.install_base(c, base)?;
                    if !waits && start.elapsed().as_micros() as u64 >= CPU_UPLOAD_BUDGET_US {
                        return Ok(());
                    }
                }
                Some(Err((path, why))) => {
                    self.troubles.push(format!("{}: {why}", path.display()));
                    if let Some(k) = self.known.get_mut(&path) {
                        k.ready = true;
                    }
                }
                None => break,
            }
        }

        if waits {
            // The feedback ring describes a previous camera. For a synchronous
            // picture, start with the materials used by this scene and refresh
            // their requests every substep (each streamer update advances time).
            let mut wanted: Vec<_> = self.known.values()
                .filter(|k| k.seen == self.frame.wrapping_sub(1) as u32)
                .filter_map(|k| k.handle).collect();
            wanted.sort_unstable_by_key(|h| h.0);
            let mut remaining = MOST_NEW_BYTES;
            for _ in 0..12 {
                for &h in &wanted {
                    self.streamer.request(h, 0, 1.0);
                }
                let step = self.streamer.update(64, remaining);
                remaining = remaining.saturating_sub(step.uploads.iter().map(|u| u.bytes.len()).sum::<usize>());
                if step.uploads.is_empty() && step.evictions.is_empty() {
                    break;
                }
                for ev in step.evictions {
                    if let Some(path) = self.by_handle.get(&ev.handle.0).cloned() {
                        self.rebuild_image(c, &path, ev.new_current_mip, None, false)?;
                    }
                }
                for up in step.uploads {
                    if let Some(path) = self.by_handle.get(&up.handle.0).cloned() {
                        self.rebuild_image(c, &path, up.mip, Some(up.bytes), false)?;
                    }
                }
                if remaining == 0 {
                    break;
                }
            }
        } else {
            // Live gameplay path: zero disk reads on the render thread.
            let mut uploaded_bytes = 0usize;
            while uploaded_bytes < MOST_NEW_BYTES
                && (start.elapsed().as_micros() as u64) < CPU_UPLOAD_BUDGET_US
            {
                let Ok(done) = self.mip_rx.try_recv() else { break };
                self.in_flight_mips.remove(&(done.handle, done.mip));
                let data = match done.data {
                    Ok(bytes) => bytes,
                    Err(why) => {
                        if let Some(p) = self.by_handle.get(&done.handle.0) {
                            self.troubles.push(format!("{}: {why}", p.display()));
                        }
                        continue;
                    }
                };
                let dlen = data.len();
                let Some(step) = self.streamer.apply_ready_mip(
                    done.handle,
                    done.mip,
                    data,
                    MOST_NEW_BYTES.saturating_sub(uploaded_bytes).max(dlen),
                ) else {
                    continue;
                };
                for ev in step.evictions {
                    if let Some(path) = self.by_handle.get(&ev.handle.0).cloned() {
                        self.rebuild_image(c, &path, ev.new_current_mip, None, false)?;
                    }
                }
                for up in step.uploads {
                    uploaded_bytes += up.bytes.len();
                    if let Some(path) = self.by_handle.get(&up.handle.0).cloned() {
                        self.rebuild_image(c, &path, up.mip, Some(up.bytes), true)?;
                    }
                }
            }
            let room = MAX_QUEUED_MIPS.saturating_sub(self.in_flight_mips.len());
            if room > 0 {
                for (handle, mip, path, header) in self.streamer.next_upgrades(room) {
                    if self.in_flight_mips.insert((handle, mip)) {
                        let _ = self.ask_mip.send(MipReadReq { handle, mip, path, header });
                    }
                }
            }
            self.streamer.advance_frame();
        }

        if self.frame % 64 == 0 {
            self.forget(c.gpu);
        }
        Ok(())
    }

    fn install_base(&mut self, c: &mut Commands, base: BaseReady) -> Result<()> {
        let Some(kept) = self.known.get_mut(&base.path) else { return Ok(()) };
        let (handle, _) = match self.streamer.register_file(base.path.clone()) {
            Ok(pair) => pair,
            Err(e) => {
                self.troubles.push(format!("{}: {e}", base.path.display()));
                kept.ready = true;
                return Ok(());
            }
        };
        let total = base.header.mip_count();
        let mut mips = vec![Vec::new(); total];
        let bm = base.header.base_mip as usize;
        for (i, data) in base.base_mips.into_iter().enumerate() {
            if bm + i < total {
                mips[bm + i] = data;
            }
        }
        kept.handle = Some(handle);
        kept.header = Some(base.header.clone());
        kept.mips = mips;
        kept.has_holes = base.header.cutout_alpha();
        self.changes += 1;
        kept.ready = true;
        self.by_handle.insert(handle.0, base.path.clone());
        self.rebuild_image(c, &base.path, base.header.base_mip, None, false)?;
        Ok(())
    }

    fn rebuild_image(
        &mut self,
        c: &mut Commands,
        path: &PathBuf,
        new_mip: u32,
        new_bytes: Option<Vec<u8>>,
        fade_in: bool,
    ) -> Result<()> {
        let Some(kept) = self.known.get_mut(path) else { return Ok(()) };
        let Some(hdr) = kept.header.as_ref() else { return Ok(()) };
        self.changes += 1;
        let old_image = kept.image;
        let old_mip = kept.current_mip;
        let format = gpu_format(hdr);
        let top = &hdr.mips[new_mip as usize];
        let mips_count = (hdr.mip_count() - new_mip as usize) as u32;
        let desc = ImageDesc {
            width: top.width,
            height: top.height,
            mips: mips_count,
            format,
            ..Default::default()
        };
        let image = match c.gpu.image(&desc) {
            Ok(img) => img,
            Err(why) => {
                self.troubles.push(format!("{}: {why}", path.display()));
                return Ok(());
            }
        };

        // Ensure prior copies to `old_image` in this same command list are visible before copying out.
        if old_image.is_some() {
            c.barrier(Commands::COPY, Commands::COPY);
        }

        let mut uploaded = false;
        for i in 0..mips_count {
            let abs_level = new_mip + i;
            let result = if abs_level == new_mip && new_bytes.is_some() {
                c.write_image(&image, i, 0, new_bytes.as_deref().unwrap())
            } else if let Some(old) = old_image.filter(|_| abs_level >= old_mip) {
                let src_mip = abs_level - old_mip;
                c.copy_image(&old, src_mip, 0, &image, i, 0)
            } else if !kept.mips[abs_level as usize].is_empty() {
                c.write_image(&image, i, 0, &kept.mips[abs_level as usize])
            } else {
                // Only hit if jumping across multiple unloaded levels (never happens during 1-step streaming).
                let buf = hdr.read_mip_from_file(path, abs_level as usize).map_err(|e| e.to_string())?;
                c.write_image(&image, i, 0, &buf)
            };
            if let Err(e) = result {
                c.gpu.destroy_image(&image);
                return Err(e);
            }
            uploaded = true;
        }
        // Release base-tail CPU copies once uploaded; future resizes copy directly on the GPU.
        for buf in &mut kept.mips {
            if !buf.is_empty() {
                *buf = Vec::new();
            }
        }
        if uploaded {
            c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
        }
        if let Some(old) = kept.image.replace(image) {
            self.by_tex_id.remove(&old.texture);
            c.gpu.destroy_image(&old);
        }
        let handle = kept.handle;
        let bytes: u64 = hdr.mips[new_mip as usize..].iter().map(|m| m.len).sum();
        self.bytes = self.bytes.saturating_sub(kept.bytes) + bytes;
        kept.bytes = bytes;
        kept.current_mip = new_mip;
        kept.min_lod = if fade_in { 1.0 } else { 0.0 };
        let min_lod = kept.min_lod;
        if let Some(h) = handle {
            self.by_tex_id.insert(image.texture, (h, new_mip));
        }
        self.ensure_tex_slot(image.texture);
        if (image.texture as usize) < self.min_lods.len() {
            self.min_lods[image.texture as usize] = min_lod;
            self.current_mips[image.texture as usize] = new_mip;
        }
        Ok(())
    }

    fn forget(&mut self, gpu: &mut Gpu) {
        let now = self.frame as u32;
        let bytes = &mut self.bytes;
        let by_tex = &mut self.by_tex_id;
        let by_handle = &mut self.by_handle;
        let changes = &mut self.changes;
        self.known.retain(|_, k| {
            let at_base = k.header.as_ref().is_none_or(|h| k.current_mip >= h.base_mip);
            let stays = !k.ready || !at_base || now.wrapping_sub(k.seen) < KEEPS;
            if !stays {
                *changes += 1;
                if let Some(img) = k.image.take() {
                    by_tex.remove(&img.texture);
                    gpu.destroy_image(&img);
                }
                if let Some(h) = k.handle {
                    by_handle.remove(&h.0);
                }
                *bytes = bytes.saturating_sub(k.bytes);
            }
            stays
        });
    }

    pub fn destroy(mut self, gpu: &mut Gpu) {
        for slot in &mut self.feedback.buffers {
            if let Some(b) = slot.take() {
                gpu.destroy_buffer(&b);
            }
        }
        self.known.values().filter_map(|k| k.image.as_ref()).for_each(|i| gpu.destroy_image(i));
    }
}

pub(crate) fn gpu_format(hdr: &AtexHeader) -> Format {
    match (hdr.format, hdr.srgb()) {
        (Some(BcFormat::Bc7), true) => Format::Bc7Srgb,
        (Some(BcFormat::Bc7), false) => Format::Bc7,
        (Some(BcFormat::Bc5), _) => Format::Bc5,
        (Some(BcFormat::Bc4), _) => Format::Bc4,
        (Some(BcFormat::Bc3), _) => Format::Bc3Srgb,
        (Some(BcFormat::Bc1), _) => Format::Bc1Srgb,
        (None, true) => Format::Rgba8Srgb,
        (None, false) => Format::Rgba8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn mean_rgb_of_mip(hdr: &AtexHeader, path: &Path, mip: usize) -> [f32; 3] {
        let m = &hdr.mips[mip];
        let bytes = hdr.read_mip_from_file(path, mip).expect("read mip");
        let rgba = match hdr.format {
            Some(BcFormat::Bc7) => aero_codec::decode_bc7(m.width, m.height, &bytes, 64 << 20).expect("bc7"),
            None => aero_codec::RgbaImage { width: m.width, height: m.height, pixels: bytes },
            other => panic!("unexpected color format {other:?} in {}", path.display()),
        };
        let mut sum = [0.0f64; 3];
        let mut wsum = 0.0f64;
        for px in rgba.pixels.chunks_exact(4) {
            let w = if hdr.cutout_alpha() { px[3] as f64 / 255.0 } else { 1.0 };
            if w > 0.0 {
                sum[0] += px[0] as f64 * w;
                sum[1] += px[1] as f64 * w;
                sum[2] += px[2] as f64 * w;
                wsum += w;
            }
        }
        let inv = if wsum > 0.0 { 1.0 / wsum } else { 0.0 };
        [(sum[0] * inv) as f32, (sum[1] * inv) as f32, (sum[2] * inv) as f32]
    }

    #[test]
    fn engine_color_pictures_keep_consistent_mean_across_mips() {
        // Exercise the real production cookers on a clean checkout. The old
        // test depended on someone having played Hills on this machine.
        let dir = std::env::temp_dir().join(format!("aero-mip-check-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        let cache = aero_assets::DiskCache::new(&dir);
        let pool = aero_jobs::Pool::new(2);
        for (_,recipe,_) in aero_assets::paint_tex::DEFAULT_GROUND_RECIPES {
            aero_assets::cook_painted_material(recipe,aero_assets::paint_tex::DEFAULT_PAINT_SIZE,&cache,&pool).unwrap();
        }
        crate::plant_atlas::ensure_plant_atlases(&dir).unwrap();
        let roots = [dir.join("pa"),dir.join("la")];
        let mut checked = 0usize;
        for root in roots {
            let Ok(entries) = std::fs::read_dir(&root) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !name.ends_with("-c.atex") {
                    continue;
                }
                let (hdr, _) = AtexHeader::read_base_from_file(&path).expect("atex header");
                assert!(hdr.srgb(), "{name} color texture must be marked sRGB");
                assert!(!hdr.is_normal() && !hdr.is_orm(), "{name} color texture has wrong flags");
                let top = mean_rgb_of_mip(&hdr, &path, 0);
                // Compare every level down to 4x4 against mip 0.
                let tol = if hdr.cutout_alpha() { 42.0 } else { 12.0 };
                for mip in 1..hdr.mip_count() {
                    if hdr.mips[mip].width < 4 || hdr.mips[mip].height < 4 {
                        break;
                    }
                    let cur = mean_rgb_of_mip(&hdr, &path, mip);
                    for c in 0..3 {
                        assert!(
                            (cur[c] - top[c]).abs() <= tol,
                            "{name} mip {mip} ch {c}: mean={cur:?} vs mip0={top:?} (tol {tol})"
                        );
                    }
                }
                checked += 1;
            }
        }
        assert!(checked >= 10, "expected eight ground looks and two plant atlases, found {checked}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
