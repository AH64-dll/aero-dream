//! GPU-steered material texture streaming backed by `TextureStreamer`.
//!
//! Base mips (`<= 64x64`) load asynchronously first on a worker thread. Each frame, an optional
//! triple-buffered feedback buffer records `(texture_id, wanted_mip)` for a rotating sample per
//! 8x8 block; two frames later it is read back without waiting to drive `TextureStreamer::request`.
//! Uploads are capped at 0.5 ms CPU/frame (when not waiting), and newly promoted mips fade in
//! smoothly via a per-texture `min_lod` value clamped in the shader.
use crate::Result;
use aero_assets::{AtexHeader, BcFormat, PictureFile, TextureHandle, TextureStreamer};
use aero_gpu::{Buffer, Commands, Format, Gpu, Image, ImageDesc, Memory};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// Resident streaming budget across all material textures (256 MiB).
const DEFAULT_BUDGET_BYTES: u64 = 256 << 20;
/// Maximum GPU bytes uploaded per frame when not waiting.
const MOST_NEW_BYTES: usize = 16 << 20;
/// Maximum CPU time spent uploading mips per frame (0.5 ms).
const CPU_UPLOAD_BUDGET_US: u64 = 500;
/// Frames per step when fading `min_lod` from `1.0` to `0.0` on a newly promoted mip.
const FADE_STEP: f32 = 0.125;
/// Maximum active texture descriptor entries tracked for `min_lod`.
const MAX_MIN_LODS: usize = 4096;
/// Frames before an unused texture is eligible for eviction.
const KEEPS: u32 = 1200;

struct BaseReady {
    path: PathBuf,
    header: AtexHeader,
    base_mips: Vec<Vec<u8>>,
}

type BaseAnswer = std::result::Result<BaseReady, (PathBuf, String)>;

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

/// Triple-buffered readback ring so GPU feedback is always read two frames late without waiting.
struct FeedbackRing {
    buffers: [Option<Buffer>; 3],
    tiles: u32,
    wrote_frame: [u64; 3],
}

impl Default for FeedbackRing {
    fn default() -> Self {
        Self { buffers: [None, None, None], tiles: 0, wrote_frame: [u64::MAX; 3] }
    }
}

pub(crate) struct Textures {
    streamer: TextureStreamer,
    known: BTreeMap<PathBuf, Kept>,
    by_handle: BTreeMap<u32, PathBuf>,
    by_tex_id: BTreeMap<u32, TextureHandle>,
    ask_base: Sender<PathBuf>,
    base_rx: Receiver<BaseAnswer>,
    min_lods: Vec<f32>,
    feedback: FeedbackRing,
    feedback_active: bool,
    bytes: u64,
    frame: u64,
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

impl Default for Textures {
    fn default() -> Self {
        let (ask_base, asked) = channel();
        let (tx, base_rx) = channel();
        std::thread::spawn(move || read_bases(asked, tx));
        Self {
            streamer: TextureStreamer::new(DEFAULT_BUDGET_BYTES as usize),
            known: BTreeMap::new(),
            by_handle: BTreeMap::new(),
            by_tex_id: BTreeMap::new(),
            ask_base,
            base_rx,
            min_lods: vec![0.0; MAX_MIN_LODS],
            feedback: FeedbackRing::default(),
            feedback_active: false,
            bytes: 0,
            frame: 0,
            troubles: Vec::new(),
        }
    }
}

impl Textures {
    #[allow(dead_code)]
    pub fn set_budget_bytes(&mut self, bytes: u64) {
        self.streamer.set_budget_bytes(bytes as usize);
    }

    /// Shader descriptor number for `file`, or `0` while its base tail (`<= 64x64`) is loading.
    pub fn number(&mut self, file: &PictureFile) -> u32 {
        let PictureFile::Ready(path) = file else { return 0 };
        if let Some(kept) = self.known.get_mut(path) {
            kept.seen = self.frame as u32;
            // Fallback demand when caller has not bound the GPU feedback buffer this frame.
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
    #[allow(dead_code)]
    pub fn min_lods(&self) -> &[f32] {
        &self.min_lods
    }

    /// Ensures the triple-buffered 8x8-tile feedback buffer exists and returns this frame's GPU address.
    #[allow(dead_code)]
    pub fn prepare_feedback(&mut self, gpu: &mut Gpu, width: u32, height: u32) -> Result<(u64, u32, u32)> {
        let tw = width.div_ceil(8).max(1);
        let th = height.div_ceil(8).max(1);
        let tiles = tw * th;
        if self.feedback.tiles != tiles {
            for slot in &mut self.feedback.buffers {
                if let Some(old) = slot.take() {
                    gpu.destroy_buffer(&old);
                }
            }
            self.feedback.tiles = tiles;
            self.feedback.wrote_frame = [u64::MAX; 3];
        }
        let slot = (self.frame % 3) as usize;
        if self.feedback.buffers[slot].is_none() {
            let bytes = (tiles as u64 * 4).max(16);
            self.feedback.buffers[slot] = Some(gpu.buffer(bytes, Memory::Readback)?);
        }
        self.feedback.wrote_frame[slot] = self.frame;
        self.feedback_active = true;
        let addr = self.feedback.buffers[slot].as_ref().unwrap().address;
        Ok((addr, tw, th))
    }

    /// Reads feedback recorded two frames earlier without waiting and steers `TextureStreamer`.
    #[allow(dead_code)]
    pub fn consume_feedback(&mut self) {
        if self.frame < 2 {
            return;
        }
        let slot = ((self.frame + 1) % 3) as usize;
        if self.feedback.wrote_frame[slot] + 2 != self.frame {
            return;
        }
        let Some(buf) = &self.feedback.buffers[slot] else { return };
        let samples = buf.read::<u32>(0, self.feedback.tiles as usize);
        let mut wanted: BTreeMap<u32, u32> = BTreeMap::new();
        for &entry in &samples {
            if entry == 0 {
                continue;
            }
            let tex_id = entry >> 8;
            let mip = entry & 0xFF;
            if let Some(&h) = self.by_tex_id.get(&tex_id) {
                wanted
                    .entry(h.0)
                    .and_modify(|m| *m = (*m).min(mip))
                    .or_insert(mip);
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

    /// Uploads base tails and streamed mips within the per-frame 0.5 ms CPU budget.
    pub fn load(&mut self, c: &mut Commands, waits: bool) -> Result<()> {
        let start = Instant::now();
        self.frame += 1;

        // Smoothly decay min_lod clamps for all textures that recently promoted a mip.
        for k in self.known.values_mut() {
            if k.min_lod > 0.0 {
                k.min_lod = (k.min_lod - FADE_STEP).max(0.0);
                if let Some(img) = k.image {
                    if (img.texture as usize) < self.min_lods.len() {
                        self.min_lods[img.texture as usize] = k.min_lod;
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

        // 2. Step `TextureStreamer` and apply uploads/evictions within byte and CPU budgets.
        let max_bytes = if waits { usize::MAX } else { MOST_NEW_BYTES };
        let max_loads = if waits { 64 } else { 8 };
        let rounds = if waits { 12 } else { 1 };
        for _ in 0..rounds {
            let step = self.streamer.update(max_loads, max_bytes);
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
                    self.rebuild_image(c, &path, up.mip, Some(up.bytes), true)?;
                }
                if !waits && start.elapsed().as_micros() as u64 >= CPU_UPLOAD_BUDGET_US {
                    break;
                }
            }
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
        kept.ready = true;
        self.by_handle.insert(handle.0, base.path.clone());
        self.rebuild_image(c, &base.path, base.header.base_mip, None, false)?;
        if let Some(k) = self.known.get(&base.path) {
            if let Some(img) = k.image {
                self.by_tex_id.insert(img.texture, handle);
            }
        }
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
        if let Some(data) = new_bytes {
            if (new_mip as usize) < kept.mips.len() {
                kept.mips[new_mip as usize] = data;
            }
        }
        // Release finer mips above `new_mip` on eviction to free CPU RAM as well as GPU VRAM.
        for i in 0..(new_mip as usize).min(kept.mips.len()) {
            kept.mips[i] = Vec::new();
        }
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
        // Read any already-resident levels below `new_mip` directly from disk rather than
        // retaining full mip pyramids on the CPU between promotions.
        for i in 0..mips_count {
            let level_idx = new_mip as usize + i as usize;
            let loaded_buf;
            let level: &[u8] = if !kept.mips[level_idx].is_empty() {
                &kept.mips[level_idx]
            } else {
                loaded_buf = hdr.read_mip_from_file(path, level_idx).map_err(|e| e.to_string())?;
                &loaded_buf
            };
            if let Err(e) = c.write_image(&image, i, 0, level) {
                c.gpu.destroy_image(&image);
                return Err(e);
            }
        }
        // Release streamed mips above the tiny base tail (`<= 64x64`) after GPU upload.
        for i in 0..(hdr.base_mip as usize).min(kept.mips.len()) {
            kept.mips[i] = Vec::new();
        }
        c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
        if let Some(old) = kept.image.replace(image) {
            self.by_tex_id.remove(&old.texture);
            c.gpu.destroy_image(&old);
        }
        if let Some(h) = kept.handle {
            self.by_tex_id.insert(image.texture, h);
        }
        let bytes: u64 = hdr.mips[new_mip as usize..].iter().map(|m| m.len).sum();
        self.bytes = self.bytes.saturating_sub(kept.bytes) + bytes;
        kept.bytes = bytes;
        kept.current_mip = new_mip;
        kept.min_lod = if fade_in { 1.0 } else { 0.0 };
        if (image.texture as usize) < self.min_lods.len() {
            self.min_lods[image.texture as usize] = kept.min_lod;
        }
        Ok(())
    }

    fn forget(&mut self, gpu: &mut Gpu) {
        let now = self.frame as u32;
        let bytes = &mut self.bytes;
        let by_tex = &mut self.by_tex_id;
        let by_handle = &mut self.by_handle;
        self.known.retain(|_, k| {
            let stays = !k.ready || now.wrapping_sub(k.seen) < KEEPS;
            if !stays {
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

fn gpu_format(hdr: &AtexHeader) -> Format {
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
