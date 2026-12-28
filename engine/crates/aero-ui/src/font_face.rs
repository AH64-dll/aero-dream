//! TrueType/OpenType font provider backed by `aero-font` with Latin + Arabic shaping and BiDi.
use crate::text::{FontProvider, ShapedGlyph, TextLayout};
use aero_font::{line_breaks, rasterize_coverage, resolve_bidi, shape_text, visual_runs, Font};
use aero_math::Vec2;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

/// Encoded glyph key `(font_slot << 24) | (glyph_id & 0x00ff_ffff)`.
pub const FONT_SLOT_MASK: u32 = 0x00ff_ffff;
const GLYPH_PAD: f32 = 2.0;

/// Returns `true` when `s` contains any Arabic Unicode block character.
pub fn has_arabic(s: &str) -> bool {
    s.chars().any(is_arabic_char)
}

pub fn is_arabic_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
    )
}

#[derive(Clone, Copy, Debug)]
struct CachedOutline {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    has_ink: bool,
}

/// Real font provider using `aero-font` with a prioritized fallback chain (game, built-in, Arabic).
pub struct AeroFont {
    fonts: Vec<Font>,
    metrics: RefCell<BTreeMap<(u32, u32), CachedOutline>>,
}

impl Default for AeroFont {
    fn default() -> Self {
        Self::system_or_builtin(None)
    }
}

impl AeroFont {
    /// Construct from a shared font chain loaded once by the caller (e.g. `aero_assets::load_font_chain`).
    pub fn from_chain(primary: Font, fallbacks: Vec<Font>) -> Self {
        let mut fonts = Vec::with_capacity(1 + fallbacks.len());
        fonts.push(primary);
        fonts.extend(fallbacks);
        Self { fonts, metrics: RefCell::new(BTreeMap::new()) }
    }

    /// Load fonts from optional folder overrides, falling back to system Noto fonts and `Font::builtin()`.
    pub fn system_or_builtin(folder: Option<&Path>) -> Self {
        let latin = try_load_first(folder, &[
            "fonts/ui.ttf",
            "ui.ttf",
            "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf",
            "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf",
        ])
        .unwrap_or_else(Font::builtin);
        let mut fallbacks = Vec::new();
        if let Some(ar) = try_load_first(folder, &[
            "fonts/arabic.ttf",
            "arabic.ttf",
            "/usr/share/fonts/google-noto-vf/NotoSansArabic[wght].ttf",
            "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf",
            "/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf",
        ]) {
            fallbacks.push(ar);
        }
        Self::from_chain(latin, fallbacks)
    }

    pub fn has_arabic_font(&self) -> bool {
        self.fonts.iter().any(|f| f.glyph_id('\u{0628}') != 0 && f.glyph_id('\u{0645}') != 0)
    }

    pub fn font_for_slot(&self, slot: u32) -> &Font {
        self.fonts.get(slot as usize).unwrap_or(&self.fonts[0])
    }

    fn choose_slot(&self, ch: char) -> u32 {
        if is_arabic_char(ch) {
            for (i, f) in self.fonts.iter().enumerate() {
                if f.glyph_id(ch) != 0 {
                    return i as u32;
                }
            }
        }
        for (i, f) in self.fonts.iter().enumerate() {
            if f.glyph_id(ch) != 0 {
                return i as u32;
            }
        }
        0
    }

    fn glyph_bounds(&self, slot: u32, gid: u32) -> CachedOutline {
        if let Some(m) = self.metrics.borrow().get(&(slot, gid)).map(|x| *x) {
            return m;
        }
        let font = self.font_for_slot(slot);
        let coords = default_coords(font);
        let info = match font.outline(gid as u16, &coords) {
            Ok(ol) if !ol.cmds.is_empty() && ol.max.x > ol.min.x && ol.max.y > ol.min.y => CachedOutline {
                min_x: ol.min.x,
                min_y: ol.min.y,
                max_x: ol.max.x,
                max_y: ol.max.y,
                has_ink: true,
            },
            _ => CachedOutline { min_x: 0.0, min_y: 0.0, max_x: 0.0, max_y: 0.0, has_ink: false },
        };
        self.metrics.borrow_mut().insert((slot, gid), info);
        info
    }

    /// Bitmap dimensions `(w, h)` matching `rasterize_packed` for exact 1:1 texel placement.
    fn bitmap_dims(b: CachedOutline, scale: f32) -> (u32, u32) {
        let w = ((b.max_x - b.min_x) * scale + GLYPH_PAD * 2.0).ceil().clamp(2.0, 512.0) as u32;
        let h = ((b.max_y - b.min_y) * scale + GLYPH_PAD * 2.0).ceil().clamp(2.0, 512.0) as u32;
        (w, h)
    }

    /// Rasterize one encoded glyph ID `(slot << 24 | gid)` into tight R8 coverage pixels at `(w, h)`.
    pub fn rasterize_packed(&self, packed_gid: u32, px_size: f32) -> Option<(u32, u32, Vec<u8>)> {
        let slot = packed_gid >> 24;
        let gid = packed_gid & FONT_SLOT_MASK;
        let font = self.font_for_slot(slot);
        let coords = default_coords(font);
        let ol = font.outline(gid as u16, &coords).ok()?;
        if ol.cmds.is_empty() || ol.max.x <= ol.min.x || ol.max.y <= ol.min.y {
            return None;
        }
        let scale = px_size.clamp(4.0, 256.0) / font.units_per_em.max(1) as f32;
        let b = CachedOutline { min_x: ol.min.x, min_y: ol.min.y, max_x: ol.max.x, max_y: ol.max.y, has_ink: true };
        let (w, h) = Self::bitmap_dims(b, scale);
        // `rasterize_coverage` maps y_img = h - (p.y * scale + oy), flipping Y-up to Y-down.
        let ox = GLYPH_PAD - ol.min.x * scale;
        let oy = GLYPH_PAD - ol.min.y * scale;
        let bmp = rasterize_coverage(&ol, w, h, scale, ox, oy);
        Some((bmp.width, bmp.height, bmp.pixels))
    }

    fn font_metrics_px(&self, size: f32, rtl: bool) -> (f32, f32) {
        let f = if rtl {
            self.fonts.iter().find(|f| f.glyph_id('\u{0627}') != 0).unwrap_or(&self.fonts[0])
        } else {
            &self.fonts[0]
        };
        let upm = f.units_per_em.max(1) as f32;
        let asc = f.ascender.max(0) as f32 / upm;
        let desc = (-f.descender.min(0)) as f32 / upm;
        let gap = f.line_gap.max(0) as f32 / upm;
        let span = (asc + desc).max(0.8);
        let line_h = (size * (span + gap).max(1.24)).max(1.0);
        let baseline = size * asc.clamp(0.68, 1.05);
        (baseline, line_h)
    }

    fn shape_line(&self, line: &str, size: f32, rtl_hint: bool) -> (Vec<ShapedGlyph>, f32, f32) {
        let (baseline, _) = self.font_metrics_px(size, rtl_hint);
        if line.is_empty() {
            return (Vec::new(), 0.0, baseline);
        }
        let chars: Vec<char> = line.chars().collect();
        let base_level = if rtl_hint || has_arabic(line) { Some(1) } else { Some(0) };
        let bidi = resolve_bidi(&chars, base_level);
        let runs = visual_runs(&bidi);
        let mut out = Vec::new();
        let mut pen_x = 0.0f32;
        // Match atlas quantization (0.5 px) so glyph boxes match rasterized bitmaps exactly.
        let q_px = (size.clamp(4.0, 256.0) * 2.0).round() * 0.5;
        for run in runs {
            let dir_level = Some(run.level & 1);
            // Pieces of one font each. A space goes with what is before it, or it would cut every phrase in two.
            let mut pieces: Vec<(usize, usize, u32)> = Vec::new();
            for at in run.start..run.end {
                match pieces.last_mut() {
                    Some(last) if chars[at] == ' ' && self.font_for_slot(last.2).glyph_id(' ') != 0 => last.1 = at + 1,
                    last => {
                        let slot = self.choose_slot(chars[at]);
                        match last.filter(|l| l.2 == slot) {
                            Some(last) => last.1 = at + 1,
                            None => pieces.push((at, at + 1, slot)),
                        }
                    }
                }
            }
            if run.level & 1 == 1 {
                pieces.reverse();
            }
            for (sub_start, sub_end, slot) in pieces {
                let sub: String = chars[sub_start..sub_end].iter().collect();
                let font = self.font_for_slot(slot);
                let upm = font.units_per_em.max(1) as f32;
                let scale = size / upm;
                let r_scale = q_px / upm;
                let shaped = shape_text(font, &sub, dir_level);
                for sg in shaped {
                    let b = self.glyph_bounds(slot, sg.glyph_id as u32);
                    let adv = sg.x_advance as f32 * scale;
                    if b.has_ink {
                        let (bw, bh) = Self::bitmap_dims(b, r_scale);
                        let ox_bmp = GLYPH_PAD - b.min_x * r_scale;
                        let oy_bmp = GLYPH_PAD - b.min_y * r_scale;
                        // Align origin `(0, 0)` in font units to exact sub-pixel pen/baseline position.
                        let gx = pen_x + sg.x_offset as f32 * scale - ox_bmp;
                        let gy = baseline - sg.y_offset as f32 * scale - (bh as f32 - oy_bmp);
                        let packed = (slot << 24) | sg.glyph_id as u32;
                        let ch = chars.get(sub_start + sg.cluster as usize).copied().unwrap_or(' ');
                        out.push(ShapedGlyph {
                            glyph_id: packed,
                            ch,
                            pos: Vec2::new(gx, gy),
                            size: Vec2::new(bw as f32, bh as f32),
                            // Store quantized font px in uv_min.x so atlas matches dims 1:1.
                            uv_min: Vec2::new(q_px, baseline),
                            uv_max: Vec2::new(1.0, slot as f32),
                            advance: adv,
                            span_index: 0,
                        });
                    }
                    pen_x += adv;
                }
            }
        }
        (out, pen_x, baseline)
    }

    fn measure_line_width(&self, line: &str, size: f32, rtl: bool) -> f32 {
        self.shape_line(line, size, rtl).1
    }

    fn wrap_paragraph(&self, para: &str, size: f32, max_width: Option<f32>, rtl: bool) -> Vec<String> {
        let Some(mw) = max_width else { return vec![para.to_string()] };
        if mw <= size || para.is_empty() || self.measure_line_width(para, size, rtl) <= mw + 0.5 {
            return vec![para.to_string()];
        }
        let breaks = line_breaks(para);
        let chars: Vec<char> = para.chars().collect();
        let mut lines = Vec::new();
        let mut start = 0usize;
        let mut last_ok: Option<usize> = None;
        for i in 0..chars.len() {
            if matches!(breaks.get(i), Some(aero_font::BreakOpportunity::Allowed)) {
                last_ok = Some(i + 1);
            }
            let cand: String = chars[start..=i].iter().collect();
            if self.measure_line_width(&cand, size, rtl) > mw + 0.5 && i > start {
                let cut = last_ok.filter(|&k| k > start).unwrap_or(i);
                let piece: String = chars[start..cut].iter().collect();
                lines.push(piece.trim_end().to_string());
                start = cut;
                while start < chars.len() && chars[start] == ' ' {
                    start += 1;
                }
                last_ok = None;
            }
        }
        if start < chars.len() {
            let tail: String = chars[start..].iter().collect();
            lines.push(tail.trim_end().to_string());
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines
    }
}

impl FontProvider for AeroFont {
    fn layout_text(&self, text: &str, size: f32, max_width: Option<f32>, rtl: bool) -> TextLayout {
        let rtl_any = rtl || has_arabic(text);
        let (baseline, line_h) = self.font_metrics_px(size, rtl_any);
        let mut glyphs = Vec::new();
        let mut max_w = 0.0f32;
        let mut row = 0usize;
        for para in text.split('\n') {
            let wrapped = self.wrap_paragraph(para, size, max_width, rtl_any);
            for line in wrapped {
                let (mut lg, lw, _) = self.shape_line(&line, size, rtl_any);
                max_w = max_w.max(lw);
                let y = row as f32 * line_h;
                for g in &mut lg {
                    g.pos.y += y;
                }
                glyphs.extend(lg);
                row += 1;
            }
        }
        TextLayout {
            glyphs,
            size: Vec2::new(max_w, (row.max(1) as f32) * line_h),
            baseline,
        }
    }

    fn sample_glyph(&self, ch: char, u: f32, v: f32) -> f32 {
        let _ = (ch, u, v);
        0.0
    }
}

/// Use standard Regular weight (400) on variable fonts so outlines match `hmtx` advances cleanly.
fn default_coords(font: &Font) -> Vec<f32> {
    if font.axes().is_empty() {
        Vec::new()
    } else {
        font.normalize_coords(&[(*b"wght", 400.0)])
    }
}

fn try_load_first(folder: Option<&Path>, paths: &[&str]) -> Option<Font> {
    for &p in paths {
        let candidate = if p.starts_with('/') {
            std::path::PathBuf::from(p)
        } else if let Some(dir) = folder {
            dir.join(p)
        } else {
            continue;
        };
        if let Ok(bytes) = std::fs::read(&candidate) {
            if let Ok(font) = Font::parse(bytes, 0) {
                return Some(font);
            }
        }
    }
    None
}
