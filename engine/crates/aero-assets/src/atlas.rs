//! Dynamic runtime sprite atlas (`RGBA8`) and SDF font atlas implementing `aero_draw::SdfFont`.
use aero_draw::sdf_font::SdfGlyph;
use aero_draw::SdfFont;
use aero_font::{generate_msdf, shape_text, Font};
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

/// Cached unit-scaled glyph metrics and UV inside `DynamicSdfFont`.
#[derive(Clone, Copy, Debug)]
struct CachedGlyph {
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
    pub glyph_id: u16,
    pub cluster: u32,
    pub x: f32,
    pub y: f32,
    pub glyph: SdfGlyph,
}

/// Runtime SDF font atlas backed by `aero_font::Font` (TTF/OTF) and implementing `aero_draw::SdfFont`.
pub struct DynamicSdfFont {
    font: Font,
    atlas_w: u32,
    atlas_h: u32,
    cell: u32,
    px_range: f32,
    pixels: Vec<u8>,
    glyphs: BTreeMap<u16, CachedGlyph>,
    cursor_x: u32,
    cursor_y: u32,
}

impl DynamicSdfFont {
    /// Creates an SDF atlas and pre-populates printable ASCII glyphs (`0x20..=0x7E`).
    pub fn new(font: Font, atlas_w: u32, atlas_h: u32, cell: u32) -> Self {
        let aw = atlas_w.max(64);
        let ah = atlas_h.max(64);
        let c = cell.max(16).min(aw).min(ah);
        let mut s = Self {
            font,
            atlas_w: aw,
            atlas_h: ah,
            cell: c,
            px_range: 4.0,
            pixels: vec![0u8; (aw as usize) * (ah as usize)],
            glyphs: BTreeMap::new(),
            cursor_x: 0,
            cursor_y: 0,
        };
        for code in 32u32..=126 {
            if let Some(ch) = char::from_u32(code) {
                let gid = s.font.glyph_id(ch);
                let _ = s.ensure_glyph(gid);
            }
        }
        s
    }

    pub fn font(&self) -> &Font {
        &self.font
    }

    pub fn cached_count(&self) -> usize {
        self.glyphs.len()
    }

    /// Ensures every character in `text` (and shaped Arabic/OpenType glyphs) is rasterized in the atlas.
    pub fn prepare_text(&mut self, text: &str, base_dir: Option<u8>) {
        let shaped = shape_text(&self.font, text, base_dir);
        for g in shaped {
            let _ = self.ensure_glyph(g.glyph_id);
        }
        for ch in text.chars() {
            let gid = self.font.glyph_id(ch);
            let _ = self.ensure_glyph(gid);
        }
    }

    /// Shapes `text` with Arabic joining, marks, and BiDi, populating the SDF atlas as needed.
    pub fn shape_text(&mut self, text: &str, size: f32, base_dir: Option<u8>) -> Vec<PositionedGlyph> {
        let shaped = shape_text(&self.font, text, base_dir);
        let scale = size / self.font.units_per_em.max(1) as f32;
        let mut pen_x = 0.0f32;
        let mut pen_y = 0.0f32;
        let mut out = Vec::with_capacity(shaped.len());
        for sg in shaped {
            let cg = self.ensure_glyph(sg.glyph_id).unwrap_or(CachedGlyph {
                uv: [0.0; 4],
                w_em: 0.0,
                h_em: 0.0,
                ox_em: 0.0,
                oy_em: 0.0,
                adv_em: sg.x_advance as f32 / self.font.units_per_em.max(1) as f32,
            });
            let glyph = SdfGlyph {
                uv: cg.uv,
                w: cg.w_em * size,
                h: cg.h_em * size,
                offset_x: cg.ox_em * size,
                offset_y: cg.oy_em * size,
                advance: sg.x_advance as f32 * scale,
            };
            out.push(PositionedGlyph {
                glyph_id: sg.glyph_id,
                cluster: sg.cluster,
                x: pen_x + sg.x_offset as f32 * scale,
                y: pen_y + sg.y_offset as f32 * scale,
                glyph,
            });
            pen_x += sg.x_advance as f32 * scale;
            pen_y += sg.y_advance as f32 * scale;
        }
        out
    }

    /// Inserts glyph `gid` into the R8 SDF atlas if not already present.
    fn ensure_glyph(&mut self, gid: u16) -> Option<CachedGlyph> {
        if let Some(&cg) = self.glyphs.get(&gid) {
            return Some(cg);
        }
        let metrics = self.font.glyph_metrics(gid);
        let upem = self.font.units_per_em.max(1) as f32;
        let outline = self.font.outline(gid, &[]).ok();
        let has_geo = outline.as_ref().is_some_and(|o| !o.cmds.is_empty() && o.max.x > o.min.x);
        if !has_geo {
            let cg = CachedGlyph {
                uv: [0.0; 4],
                w_em: 0.0,
                h_em: 0.0,
                ox_em: 0.0,
                oy_em: 0.0,
                adv_em: metrics.advance as f32 / upem,
            };
            self.glyphs.insert(gid, cg);
            return Some(cg);
        }
        if self.cursor_x + self.cell > self.atlas_w {
            self.cursor_x = 0;
            self.cursor_y += self.cell;
        }
        if self.cursor_y + self.cell > self.atlas_h {
            return None;
        }
        let ol = outline.unwrap();
        let pad = 4.0f32;
        let bw = (ol.max.x - ol.min.x).max(1.0);
        let bh = (ol.max.y - ol.min.y).max(1.0);
        let inner = (self.cell as f32 - pad * 2.0).max(4.0);
        let scale = (inner / bw.max(bh)).max(1e-5);
        let ox = pad - ol.min.x * scale + (inner - bw * scale) * 0.5;
        let oy = pad - ol.min.y * scale + (inner - bh * scale) * 0.5;
        let msdf = generate_msdf(&ol, self.cell, self.cell, scale, ox, oy, self.px_range);
        let dx = self.cursor_x as usize;
        let dy = self.cursor_y as usize;
        let aw = self.atlas_w as usize;
        for py in 0..self.cell as usize {
            for px in 0..self.cell as usize {
                let s = (py * self.cell as usize + px) * 3;
                let med = median3(msdf.pixels[s], msdf.pixels[s + 1], msdf.pixels[s + 2]);
                self.pixels[(dy + py) * aw + (dx + px)] = med;
            }
        }
        let fw = self.atlas_w as f32;
        let fh = self.atlas_h as f32;
        let uv = [
            dx as f32 / fw,
            dy as f32 / fh,
            (dx + self.cell as usize) as f32 / fw,
            (dy + self.cell as usize) as f32 / fh,
        ];
        let cg = CachedGlyph {
            uv,
            w_em: (self.cell as f32 / scale) / upem,
            h_em: (self.cell as f32 / scale) / upem,
            ox_em: (-ox / scale) / upem,
            oy_em: (-oy / scale) / upem,
            adv_em: metrics.advance as f32 / upem,
        };
        self.cursor_x += self.cell;
        self.glyphs.insert(gid, cg);
        Some(cg)
    }
}

impl SdfFont for DynamicSdfFont {
    fn glyph_sdf(&self, ch: char, size: f32) -> SdfGlyph {
        let gid = self.font.glyph_id(ch);
        if let Some(cg) = self.glyphs.get(&gid) {
            SdfGlyph {
                uv: cg.uv,
                w: cg.w_em * size,
                h: cg.h_em * size,
                offset_x: cg.ox_em * size,
                offset_y: cg.oy_em * size,
                advance: cg.adv_em * size,
            }
        } else {
            let m = self.font.glyph_metrics(gid);
            let adv = (m.advance as f32 / self.font.units_per_em.max(1) as f32) * size;
            SdfGlyph { uv: [0.0; 4], w: 0.0, h: 0.0, offset_x: 0.0, offset_y: 0.0, advance: adv }
        }
    }

    fn atlas_r8(&self) -> (u32, u32, &[u8]) {
        (self.atlas_w, self.atlas_h, &self.pixels)
    }
}

#[inline]
fn median3(a: u8, b: u8, c: u8) -> u8 {
    a.min(b).max(a.max(b).min(c))
}

/// Pre-bakes a compact ASCII R8 SDF atlas for disk cache storage.
pub fn bake_font_atlas(bytes: &[u8], atlas_w: u32, atlas_h: u32, cell: u32) -> Option<(u32, u32, Vec<u8>)> {
    let font = Font::parse(bytes.to_vec(), 0).ok()?;
    let sdf = DynamicSdfFont::new(font, atlas_w, atlas_h, cell);
    Some((sdf.atlas_w, sdf.atlas_h, sdf.pixels))
}
