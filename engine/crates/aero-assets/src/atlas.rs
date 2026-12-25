//! Dynamic runtime sprite atlas (`RGBA8`); re-exports paged `DynamicSdfFont`.
pub use crate::sdf_font::{bake_font_atlas, DynamicSdfFont, PositionedGlyph};
use std::collections::BTreeMap;

/// Dynamic shelf-packed `RGBA8` sprite atlas filled at runtime.
pub struct SpriteAtlas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    entries: BTreeMap<String, ([u32; 4], [f32; 4])>,
    cursor_x: u32,
    cursor_y: u32,
    row_h: u32,
}

impl SpriteAtlas {
    pub fn new(width: u32, height: u32) -> Self {
        let w = width.max(16);
        let h = height.max(16);
        Self {
            width: w,
            height: h,
            pixels: vec![0u8; (w as usize) * (h as usize) * 4],
            entries: BTreeMap::new(),
            cursor_x: 1,
            cursor_y: 1,
            row_h: 0,
        }
    }

    /// Inserts or returns an existing sprite's UV rect `[u0, v0, u1, v1]` with 1-px padding.
    pub fn insert(&mut self, name: &str, w: u32, h: u32, rgba: &[u8]) -> Option<[f32; 4]> {
        if let Some(&(_, uv)) = self.entries.get(name) {
            return Some(uv);
        }
        if w == 0 || h == 0 || rgba.len() < (w as usize) * (h as usize) * 4 {
            return None;
        }
        let pw = w + 2;
        let ph = h + 2;
        if pw > self.width || ph > self.height {
            return None;
        }
        if self.cursor_x + w + 1 > self.width {
            self.cursor_x = 1;
            self.cursor_y += self.row_h + 2;
            self.row_h = 0;
        }
        if self.cursor_y + h + 1 > self.height {
            return None;
        }
        let dx = self.cursor_x;
        let dy = self.cursor_y;
        for row in 0..h {
            let src = (row as usize) * (w as usize) * 4;
            let dst = ((dy + row) as usize * self.width as usize + dx as usize) * 4;
            self.pixels[dst..dst + w as usize * 4].copy_from_slice(&rgba[src..src + w as usize * 4]);
        }
        let fw = self.width as f32;
        let fh = self.height as f32;
        let uv = [dx as f32 / fw, dy as f32 / fh, (dx + w) as f32 / fw, (dy + h) as f32 / fh];
        self.entries.insert(name.to_string(), ([dx, dy, w, h], uv));
        self.cursor_x += w + 2;
        self.row_h = self.row_h.max(h);
        Some(uv)
    }

    pub fn get_uv(&self, name: &str) -> Option<[f32; 4]> {
        self.entries.get(name).map(|&(_, uv)| uv)
    }

    pub fn sprite_count(&self) -> usize {
        self.entries.len()
    }

    pub fn clear(&mut self) {
        self.pixels.fill(0);
        self.entries.clear();
        self.cursor_x = 1;
        self.cursor_y = 1;
        self.row_h = 0;
    }
}
