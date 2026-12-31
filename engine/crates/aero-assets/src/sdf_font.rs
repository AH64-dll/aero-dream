//! Growing, paged, LRU-evicting `DynamicSdfFont` with font fallback chain & async MSDF worker.
use crate::sdf_page::{rasterize_job, AtlasPage, RasterDone, RasterJob};
use aero_draw::sdf_font::SdfGlyph;
use aero_draw::SdfFont;
use aero_font::{resolve_bidi, shape_text, visual_runs, Font};
use aero_jobs::Pool;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Cached unit-scaled glyph metrics and page/UV inside `DynamicSdfFont`.
#[derive(Clone, Copy, Debug)]
struct CachedGlyph {
    page: u16,
    uv: [f32; 4],
    w_em: f32,
    h_em: f32,
    ox_em: f32,
    oy_em: f32,
    adv_em: f32,
}

/// One shaped, atlas-backed SDF glyph positioned in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    pub page: u16,
    pub glyph_id: u16,
    pub cluster: u32,
    pub x: f32,
    pub y: f32,
    pub glyph: SdfGlyph,
}

/// Paged, growing runtime SDF font atlas with fallback chain and non-stalling background worker.
pub struct DynamicSdfFont {
    fonts: Vec<Arc<Font>>,
    /// Those that are only used where somebody names them.
    named: BTreeSet<usize>,
    page_w: u32,
    page_h: u32,
    cell: u32,
    px_range: f32,
    max_pages: usize,
    pages: Vec<AtlasPage>,
    glyphs: BTreeMap<(u16, u16), CachedGlyph>,
    pending: BTreeSet<(u16, u16)>,
    frame: u64,
    evictions: usize,
    total_uploaded: usize,
    job_tx: Sender<RasterJob>,
    done_rx: Receiver<RasterDone>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl DynamicSdfFont {
    /// Creates a paged SDF atlas starting with 1 page and pre-populating printable ASCII.
    pub fn new(font: Font, page_w: u32, page_h: u32, cell: u32) -> Self {
        Self::new_with_max_pages(font, page_w, page_h, cell, 8)
    }

    /// Creates a paged SDF atlas capped at `max_pages` pages (evicting LRU once full).
    pub fn new_with_max_pages(
        font: Font, page_w: u32, page_h: u32, cell: u32, max_pages: usize,
    ) -> Self {
        let pw = page_w.max(64);
        let ph = page_h.max(64);
        let c = cell.max(16).min(pw).min(ph);
        let (job_tx, job_rx) = mpsc::channel::<RasterJob>();
        let (done_tx, done_rx) = mpsc::channel::<RasterDone>();
        let stop = Arc::new(AtomicBool::new(false));
        let wstop = stop.clone();
        let worker = std::thread::spawn(move || {
            let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
            let pool = Pool::new((cores / 2).clamp(1, 4));
            let mut batch: Vec<RasterJob> = Vec::with_capacity(64);
            while !wstop.load(Ordering::Acquire) {
                match job_rx.recv_timeout(Duration::from_millis(15)) {
                    Ok(first) => {
                        batch.clear();
                        batch.push(first);
                        while batch.len() < 64 {
                            match job_rx.try_recv() {
                                Ok(j) => batch.push(j),
                                Err(_) => break,
                            }
                        }
                        let mut results: Vec<Option<RasterDone>> = (0..batch.len()).map(|_| None).collect();
                        let bref = &batch;
                        pool.slices(&mut results, 2, |start, slice| {
                            for (i, slot) in slice.iter_mut().enumerate() {
                                *slot = Some(rasterize_job(&bref[start + i]));
                            }
                        });
                        for r in results.into_iter().flatten() {
                            if done_tx.send(r).is_err() {
                                return;
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let mut s = Self {
            fonts: vec![Arc::new(font)],
            named: BTreeSet::new(),
            page_w: pw,
            page_h: ph,
            cell: c,
            px_range: 4.0,
            max_pages: max_pages.max(1),
            pages: vec![AtlasPage::new(pw, ph)],
            glyphs: BTreeMap::new(),
            pending: BTreeSet::new(),
            frame: 1,
            evictions: 0,
            total_uploaded: 0,
            job_tx,
            done_rx,
            stop,
            worker: Some(worker),
        };
        for code in 32u32..=126 {
            if let Some(ch) = char::from_u32(code) {
                let gid = s.fonts[0].glyph_id(ch);
                let done = rasterize_job(&RasterJob {
                    font: s.fonts[0].clone(),
                    key: (0, gid),
                    cell: s.cell,
                    px_range: s.px_range,
                });
                s.insert_done(done);
            }
        }
        s
    }

    /// Creates a `DynamicSdfFont` using the embedded 'Aero Sans' built-in display font.
    pub fn with_builtin(page_w: u32, page_h: u32, cell: u32) -> Self {
        Self::new(Font::builtin(), page_w, page_h, cell)
    }

    pub fn with_builtin_max_pages(page_w: u32, page_h: u32, cell: u32, max_pages: usize) -> Self {
        Self::new_with_max_pages(Font::builtin(), page_w, page_h, cell, max_pages)
    }

    /// Appends a fallback font searched when earlier fonts lack a character.
    pub fn add_fallback(&mut self, font: Font) {
        if self.fonts.len() < u16::MAX as usize {
            self.fonts.push(Arc::new(font));
        }
    }

    /// Adds a font that never stands in for others. Its number is for `shape_text_in`.
    pub fn add_named(&mut self, font: Font) -> Option<usize> {
        let number = self.fonts.len();
        (number < u16::MAX as usize).then(|| {
            self.fonts.push(Arc::new(font));
            self.named.insert(number);
            number
        })
    }

    /// Whoever shows letters again without asking for them keeps their pages alive.
    pub fn keep_page(&mut self, page: u16) {
        if let Some(page) = self.pages.get_mut(page as usize) {
            page.last_used = self.frame;
        }
    }

    pub fn set_max_pages(&mut self, max_pages: usize) {
        self.max_pages = max_pages.max(1);
    }

    pub fn font(&self) -> &Font { &self.fonts[0] }
    pub fn font_count(&self) -> usize { self.fonts.len() }
    pub fn page_count(&self) -> usize { self.pages.len() }
    pub fn evictions(&self) -> usize { self.evictions }
    pub fn total_uploaded(&self) -> usize { self.total_uploaded }
    pub fn cached_count(&self) -> usize { self.glyphs.len() }
    pub fn pending_count(&self) -> usize { self.pending.len() }

    pub fn begin_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    pub fn page_r8(&self, page: usize) -> Option<(u32, u32, &[u8])> {
        let p = self.pages.get(page)?;
        Some((p.width, p.height, &p.pixels))
    }

    pub fn take_dirty_pages(&mut self) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, p) in self.pages.iter_mut().enumerate() {
            if p.dirty {
                p.dirty = false;
                out.push(i);
            }
        }
        out
    }

    /// Queues missing glyphs for background rasterization without stalling the frame thread.
    pub fn prepare_text(&mut self, text: &str, base_dir: Option<u8>) {
        let _ = self.shape_text(text, 16.0, base_dir);
    }

    /// Drains ready background glyph rasters into atlas pages within `budget_us` microseconds.
    pub fn poll_uploads(&mut self, budget_us: u64) -> usize {
        let start = Instant::now();
        let mut uploaded = 0usize;
        while let Ok(done) = self.done_rx.try_recv() {
            self.pending.remove(&done.key);
            self.insert_done(done);
            uploaded += 1;
            if start.elapsed().as_micros() as u64 >= budget_us {
                break;
            }
        }
        uploaded
    }

    /// Waits until all currently queued glyphs finish rasterizing and uploading (for offline/tests).
    pub fn flush_all(&mut self, timeout: Duration) {
        let start = Instant::now();
        while !self.pending.is_empty() && start.elapsed() < timeout {
            self.poll_uploads(50_000);
            if !self.pending.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// Shapes `text` across the fallback chain with BiDi and Arabic joining; never stalls on MSDF.
    pub fn shape_text(&mut self, text: &str, size: f32, base_dir: Option<u8>) -> Vec<PositionedGlyph> {
        self.shape_text_in(text, size, base_dir, None)
    }

    /// The same with one font before all others.
    pub fn shape_text_in(&mut self, text: &str, size: f32, base_dir: Option<u8>, first: Option<usize>) -> Vec<PositionedGlyph> {
        if text.is_empty() {
            return Vec::new();
        }
        let chars: Vec<char> = text.chars().collect();
        let bidi = resolve_bidi(&chars, base_dir);
        let runs = visual_runs(&bidi);
        let mut pen_x = 0.0f32;
        let mut pen_y = 0.0f32;
        let mut out = Vec::with_capacity(chars.len());

        for run in runs {
            let run_chars = &chars[run.start..run.end];
            let run_dir = Some(if run.is_rtl() { 1u8 } else { 0u8 });
            let mut sub_runs: Vec<(usize, usize, usize)> = Vec::new();
            let mut sub_start = 0usize;
            while sub_start < run_chars.len() {
                let ch0 = run_chars[sub_start];
                let fi = if ch0 == ' ' {
                    sub_runs
                        .last()
                        .map(|&(_, _, prev)| prev)
                        .filter(|&prev| self.fonts[prev].glyph_id(' ') != 0)
                        .unwrap_or_else(|| self.pick_font(ch0, first))
                } else {
                    self.pick_font(ch0, first)
                };
                let mut sub_end = sub_start + 1;
                while sub_end < run_chars.len() {
                    let ch = run_chars[sub_end];
                    let same = if ch == ' ' && self.fonts[fi].glyph_id(' ') != 0 {
                        true
                    } else {
                        self.pick_font(ch, first) == fi
                    };
                    if !same {
                        break;
                    }
                    sub_end += 1;
                }
                sub_runs.push((sub_start, sub_end, fi));
                sub_start = sub_end;
            }
            // In RTL runs, shape_text reverses glyphs within each sub-run; reverse the sub-run order too.
            if run.is_rtl() {
                sub_runs.reverse();
            }
            for (sub_start, sub_end, fi) in sub_runs {
                let sub_chars = &run_chars[sub_start..sub_end];
                let font = self.fonts[fi].clone();
                let upem = font.units_per_em.max(1) as f32;
                let scale = size / upem;
                // Pure CJK ideograph runs bypass heavy OpenType GSUB/GPOS table scans so the
                // frame thread stays well under 1 ms even on huge CJK variable fonts.
                let is_pure_cjk = sub_chars.iter().all(|&c| is_cjk_simple(c));
                if is_pure_cjk {
                    for (k, &ch) in sub_chars.iter().enumerate() {
                        let gid = font.glyph_id(ch);
                        let adv = font.glyph_metrics(gid).advance as f32 * scale;
                        let key = (fi as u16, gid);
                        let (page, glyph) = self.fetch_or_queue(key, size, adv);
                        out.push(PositionedGlyph {
                            page,
                            glyph_id: gid,
                            cluster: (run.start + sub_start + k) as u32,
                            x: pen_x,
                            y: pen_y,
                            glyph,
                        });
                        pen_x += adv;
                    }
                    continue;
                }
                let sub_str: String = sub_chars.iter().collect();
                let shaped = shape_text(&font, &sub_str, run_dir);
                for sg in shaped {
                    let key = (fi as u16, sg.glyph_id);
                    let adv = sg.x_advance as f32 * scale;
                    let (page, glyph) = self.fetch_or_queue(key, size, adv);
                    out.push(PositionedGlyph {
                        page,
                        glyph_id: sg.glyph_id,
                        cluster: sg.cluster + (run.start + sub_start) as u32,
                        x: pen_x + sg.x_offset as f32 * scale,
                        y: pen_y + sg.y_offset as f32 * scale,
                        glyph,
                    });
                    pen_x += adv;
                    pen_y += sg.y_advance as f32 * scale;
                }
            }
        }
        out
    }

    fn fetch_or_queue(&mut self, key: (u16, u16), size: f32, advance: f32) -> (u16, SdfGlyph) {
        if let Some(&cg) = self.glyphs.get(&key) {
            self.pages[cg.page as usize].last_used = self.frame;
            (
                cg.page,
                SdfGlyph {
                    uv: cg.uv,
                    w: cg.w_em * size,
                    h: cg.h_em * size,
                    offset_x: cg.ox_em * size,
                    offset_y: cg.oy_em * size,
                    advance,
                },
            )
        } else {
            self.queue_glyph(key.0, key.1);
            (0, SdfGlyph { uv: [0.0; 4], w: 0.0, h: 0.0, offset_x: 0.0, offset_y: 0.0, advance })
        }
    }

    fn pick_font(&self, ch: char, first: Option<usize>) -> usize {
        let has = |i: &usize| self.fonts.get(*i).is_some_and(|f| f.glyph_id(ch) != 0);
        first.filter(has).or_else(|| (0..self.fonts.len()).filter(|i| !self.named.contains(i)).find(has)).unwrap_or(0)
    }

    fn queue_glyph(&mut self, font_idx: u16, gid: u16) {
        let key = (font_idx, gid);
        if self.pending.insert(key) {
            let _ = self.job_tx.send(RasterJob {
                font: self.fonts[font_idx as usize].clone(),
                key,
                cell: self.cell,
                px_range: self.px_range,
            });
        }
    }

    fn insert_done(&mut self, done: RasterDone) {
        if self.glyphs.contains_key(&done.key) {
            return;
        }
        if done.r8.is_empty() {
            self.total_uploaded += 1;
            self.glyphs.insert(
                done.key,
                CachedGlyph {
                    page: 0, uv: [0.0; 4], w_em: 0.0, h_em: 0.0,
                    ox_em: 0.0, oy_em: 0.0, adv_em: done.adv_em,
                },
            );
            return;
        }
        let (page_idx, dx, dy) = self.alloc_slot();
        let page = &mut self.pages[page_idx];
        let pw = page.width as usize;
        let c = self.cell as usize;
        for py in 0..c {
            let dst = (dy as usize + py) * pw + dx as usize;
            let src = py * c;
            page.pixels[dst..dst + c].copy_from_slice(&done.r8[src..src + c]);
        }
        page.last_used = self.frame;
        page.dirty = true;
        page.keys.push(done.key);
        let fw = page.width as f32;
        let fh = page.height as f32;
        // Only the part with ink is shown: joined Arabic letters are much wider than high.
        let [left, top, right, bottom] = done.ink;
        let uv = [(dx + left) as f32 / fw, (dy + top) as f32 / fh, (dx + right) as f32 / fw, (dy + bottom) as f32 / fh];
        self.total_uploaded += 1;
        self.glyphs.insert(
            done.key,
            CachedGlyph {
                page: page_idx as u16,
                uv,
                w_em: done.w_em,
                h_em: done.h_em,
                ox_em: done.ox_em,
                oy_em: done.oy_em,
                adv_em: done.adv_em,
            },
        );
    }

    fn alloc_slot(&mut self) -> (usize, u32, u32) {
        for i in 0..self.pages.len() {
            if let Some((x, y)) = self.pages[i].alloc_cell(self.cell) {
                return (i, x, y);
            }
        }
        if self.pages.len() < self.max_pages {
            let mut p = AtlasPage::new(self.page_w, self.page_h);
            let (x, y) = p.alloc_cell(self.cell).unwrap_or((0, 0));
            let idx = self.pages.len();
            self.pages.push(p);
            return (idx, x, y);
        }
        // Evict the least-recently-used page.
        let mut victim = 0usize;
        for i in 1..self.pages.len() {
            if self.pages[i].last_used < self.pages[victim].last_used {
                victim = i;
            }
        }
        let evicted = std::mem::take(&mut self.pages[victim].keys);
        for k in evicted {
            self.glyphs.remove(&k);
        }
        self.pages[victim].clear();
        self.evictions += 1;
        let (x, y) = self.pages[victim].alloc_cell(self.cell).unwrap_or((0, 0));
        (victim, x, y)
    }
}

impl Drop for DynamicSdfFont {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
    }
}

impl SdfFont for DynamicSdfFont {
    fn glyph_sdf(&self, ch: char, size: f32) -> SdfGlyph {
        let fi = self.pick_font(ch, None);
        let gid = self.fonts[fi].glyph_id(ch);
        if let Some(cg) = self.glyphs.get(&(fi as u16, gid)) {
            SdfGlyph {
                uv: cg.uv,
                w: cg.w_em * size,
                h: cg.h_em * size,
                offset_x: cg.ox_em * size,
                offset_y: cg.oy_em * size,
                advance: cg.adv_em * size,
            }
        } else {
            let m = self.fonts[fi].glyph_metrics(gid);
            let adv = (m.advance as f32 / self.fonts[fi].units_per_em.max(1) as f32) * size;
            SdfGlyph { uv: [0.0; 4], w: 0.0, h: 0.0, offset_x: 0.0, offset_y: 0.0, advance: adv }
        }
    }

    fn atlas_r8(&self) -> (u32, u32, &[u8]) {
        let p = &self.pages[0];
        (p.width, p.height, &p.pixels)
    }
}

/// Pre-bakes a compact ASCII R8 SDF atlas for disk cache storage.
pub fn bake_font_atlas(bytes: &[u8], atlas_w: u32, atlas_h: u32, cell: u32) -> Option<(u32, u32, Vec<u8>)> {
    let font = Font::parse(bytes.to_vec(), 0).ok()?;
    let sdf = DynamicSdfFont::new(font, atlas_w, atlas_h, cell);
    Some((sdf.page_w, sdf.page_h, sdf.pages[0].pixels.clone()))
}

fn is_cjk_simple(ch: char) -> bool {
    matches!(ch as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF)
}
