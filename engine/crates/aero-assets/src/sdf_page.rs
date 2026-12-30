//! Atlas page allocation and background MSDF raster job helpers for `DynamicSdfFont`.
use aero_font::{generate_msdf, Font};
use std::sync::Arc;

pub(crate) struct AtlasPage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub cursor_x: u32,
    pub cursor_y: u32,
    pub last_used: u64,
    pub dirty: bool,
    pub keys: Vec<(u16, u16)>,
}

impl AtlasPage {
    pub fn new(w: u32, h: u32) -> Self {
        Self {
            width: w,
            height: h,
            pixels: vec![0u8; (w as usize) * (h as usize)],
            cursor_x: 0,
            cursor_y: 0,
            last_used: 0,
            dirty: false,
            keys: Vec::new(),
        }
    }

    pub fn alloc_cell(&mut self, cell: u32) -> Option<(u32, u32)> {
        if self.cursor_x + cell > self.width {
            self.cursor_x = 0;
            self.cursor_y += cell;
        }
        if self.cursor_y + cell > self.height {
            return None;
        }
        let pos = (self.cursor_x, self.cursor_y);
        self.cursor_x += cell;
        Some(pos)
    }

    pub fn clear(&mut self) {
        self.pixels.fill(0);
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.keys.clear();
        self.dirty = true;
    }
}

pub(crate) struct RasterJob {
    pub font: Arc<Font>,
    pub key: (u16, u16),
    pub cell: u32,
    pub px_range: f32,
}

pub(crate) struct RasterDone {
    pub key: (u16, u16),
    pub r8: Vec<u8>,
    /// The part of the cell with the letter and its outline: left, top, right, bottom.
    pub ink: [u32; 4],
    pub w_em: f32,
    pub h_em: f32,
    pub ox_em: f32,
    pub oy_em: f32,
    pub adv_em: f32,
}

pub(crate) fn rasterize_job(job: &RasterJob) -> RasterDone {
    let metrics = job.font.glyph_metrics(job.key.1);
    let upem = job.font.units_per_em.max(1) as f32;
    let adv_em = metrics.advance as f32 / upem;
    let outline = job.font.outline(job.key.1, &[]).ok();
    let Some(ol) = outline.filter(|o| !o.cmds.is_empty() && o.max.x > o.min.x) else {
        return RasterDone {
            key: job.key, r8: Vec::new(), ink: [0; 4], w_em: 0.0, h_em: 0.0, ox_em: 0.0, oy_em: 0.0, adv_em,
        };
    };
    let pad = 4.0f32;
    let bw = (ol.max.x - ol.min.x).max(1.0);
    let bh = (ol.max.y - ol.min.y).max(1.0);
    let inner = (job.cell as f32 - pad * 2.0).max(4.0);
    let scale = (inner / bw.max(bh)).max(1e-5);
    let extra_x = (inner - bw * scale) * 0.5;
    let extra_y = (inner - bh * scale) * 0.5;
    // Place glyph centered inside the cell in Y-up outline space, then flip rows to Y-down atlas.
    let ox = pad - ol.min.x * scale + extra_x;
    let oy = pad - ol.min.y * scale + extra_y;
    let msdf = generate_msdf(&ol, job.cell, job.cell, scale, ox, oy, job.px_range);
    let cell = job.cell as usize;
    let mut r8 = Vec::with_capacity(cell * cell);
    for i in 0..(cell * cell) {
        let s = i * 3;
        let a = msdf.pixels[s];
        let b = msdf.pixels[s + 1];
        let c = msdf.pixels[s + 2];
        r8.push(a.min(b).max(a.max(b).min(c)));
    }
    // Three pixels around the letter: two that know how far it is, and one to be mixed with.
    let around = |from: f32, long: f32| [(from - 3.0).floor().max(0.0), (from + long + 3.0).ceil().min(job.cell as f32)];
    let ([left, right], [top, bottom]) = (around(pad + extra_x, bw * scale), around(pad + extra_y, bh * scale));
    let em = 1.0 / (scale * upem);
    RasterDone {
        key: job.key,
        r8,
        ink: [left, top, right, bottom].map(|v| v as u32),
        w_em: (right - left) * em,
        h_em: (bottom - top) * em,
        ox_em: ol.min.x / upem + (left - pad - extra_x) * em,
        oy_em: -ol.max.y / upem + (top - pad - extra_y) * em,
        adv_em,
    }
}
