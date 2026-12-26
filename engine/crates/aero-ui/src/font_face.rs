//! TrueType/OpenType font provider backed by `aero-font` with Latin + Arabic shaping and BiDi.
use crate::text::{FontProvider, ShapedGlyph, TextLayout};
use aero_font::{line_breaks, rasterize_coverage, resolve_bidi, shape_text, visual_runs, Font};
use aero_math::Vec2;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;

/// Encoded glyph key `(font_slot << 24) | (glyph_id & 0x00ff_ffff)`.
pub const FONT_SLOT_MASK: u32 = 0x00ff_ffff;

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

/// Real font provider using `aero-font` (Latin + optional Arabic fallback, BiDi, word-wrapping).
pub struct AeroFont {
    latin: Font,
    arabic: Option<Font>,
    metrics: RefCell<BTreeMap<(u32, u32), CachedOutline>>,
}

impl Default for AeroFont {
    fn default() -> Self {
        Self::system_or_builtin(None)
    }
}

impl AeroFont {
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
        let arabic = try_load_first(folder, &[
            "fonts/arabic.ttf",
            "arabic.ttf",
            "/usr/share/fonts/google-noto-vf/NotoSansArabic[wght].ttf",
            "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf",
            "/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf",
        ]);
        Self { latin, arabic, metrics: RefCell::new(BTreeMap::new()) }
    }

    pub fn has_arabic_font(&self) -> bool {
        self.arabic.is_some()
    }

    pub fn font_for_slot(&self, slot: u32) -> &Font {
        if slot == 1 {
            self.arabic.as_ref().unwrap_or(&self.latin)
        } else {
            &self.latin
        }
    }

    fn choose_slot(&self, ch: char) -> u32 {
        if is_arabic_char(ch) && self.arabic.is_some() {
            1
        } else if self.latin.glyph_id(ch) != 0 {
            0
        } else if self.arabic.as_ref().is_some_and(|ar| ar.glyph_id(ch) != 0) {
            1
        } else {
            0
        }
    }

    fn glyph_bounds(&self, slot: u32, gid: u32) -> CachedOutline {
        if let Some(m) = self.metrics.borrow().get(&(slot, gid)).copied() {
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
        let pad = 1.0f32;
        let w = ((ol.max.x - ol.min.x) * scale + pad * 2.0).ceil().clamp(2.0, 512.0) as u32;
        let h = ((ol.max.y - ol.min.y) * scale + pad * 2.0).ceil().clamp(2.0, 512.0) as u32;
        // Shift outline so (min_x, max_y) maps to (pad, pad) in Y-down bitmap coordinates.
        let ox = pad - ol.min.x * scale;
        let oy = pad + ol.max.y * scale;
        let mut ol_flipped = ol;
        for cmd in &mut ol_flipped.cmds {
            match cmd {
                aero_font::PathCmd::MoveTo(p) | aero_font::PathCmd::LineTo(p) => p.y = -p.y,
                aero_font::PathCmd::QuadTo(c, p) => {
                    c.y = -c.y;
                    p.y = -p.y;
                }
                aero_font::PathCmd::CubicTo(c1, c2, p) => {
                    c1.y = -c1.y;
                    c2.y = -c2.y;
                    p.y = -p.y;
                }
                aero_font::PathCmd::Close => {}
            }
        }
        let bmp = rasterize_coverage(&ol_flipped, w, h, scale, ox, oy);
        Some((bmp.width, bmp.height, bmp.pixels))
    }

    fn shape_line(&self, line: &str, size: f32, rtl_hint: bool) -> (Vec<ShapedGlyph>, f32) {
        if line.is_empty() {
            return (Vec::new(), 0.0);
        }
        let chars: Vec<char> = line.chars().collect();
        let base_level = if rtl_hint || has_arabic(line) { Some(1) } else { Some(0) };
        let bidi = resolve_bidi(&chars, base_level);
        let runs = visual_runs(&bidi);
        let mut out = Vec::new();
        let mut pen_x = 0.0f32;
        let baseline = size * 0.84;
        for run in runs {
            let dir_level = Some(run.level);
            // Group contiguous chars sharing the same font slot within this visual run.
            let mut sub_start = run.start;
            while sub_start < run.end {
                let slot = self.choose_slot(chars[sub_start]);
                let mut sub_end = sub_start + 1;
                while sub_end < run.end && self.choose_slot(chars[sub_end]) == slot {
                    sub_end += 1;
                }
                let sub: String = chars[sub_start..sub_end].iter().collect();
                let font = self.font_for_slot(slot);
                let scale = size / font.units_per_em.max(1) as f32;
                let shaped = shape_text(font, &sub, dir_level);
                for sg in shaped {
                    let b = self.glyph_bounds(slot, sg.glyph_id as u32);
                    let adv = sg.x_advance as f32 * scale;
                    if b.has_ink {
                        let gx = pen_x + sg.x_offset as f32 * scale + b.min_x * scale - 1.0;
                        let gy = baseline - sg.y_offset as f32 * scale - b.max_y * scale - 1.0;
                        let gw = ((b.max_x - b.min_x) * scale + 2.0).max(2.0);
                        let gh = ((b.max_y - b.min_y) * scale + 2.0).max(2.0);
                        let packed = (slot << 24) | sg.glyph_id as u32;
                        let ch = chars.get(sub_start + sg.cluster as usize).copied().unwrap_or(' ');
                        out.push(ShapedGlyph {
                            glyph_id: packed,
                            ch,
                            pos: Vec2::new(gx, gy),
                            size: Vec2::new(gw, gh),
                            // Store font pixel size in uv_min.x so atlas rasterizes exact target px.
                            uv_min: Vec2::new(size, baseline),
                            uv_max: Vec2::new(1.0, slot as f32),
                            advance: adv,
                            span_index: 0,
                        });
                    }
                    pen_x += adv;
                }
                sub_start = sub_end;
            }
        }
        (out, pen_x)
    }

    fn measure_line_width(&self, line: &str, size: f32, rtl: bool) -> f32 {
        self.shape_line(line, size, rtl).1
    }

    fn wrap_paragraph(&self, para: &str, size: f32, max_width: Option<f32>, rtl: bool) -> Vec<String> {
        let Some(mw) = max_width else { return vec![para.to_string()] };
        if mw <= size || para.is_empty() || self.measure_line_width(para, size, rtl) <= mw {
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
            if self.measure_line_width(&cand, size, rtl) > mw && i > start {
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
        let line_h = (size * 1.32).max(1.0);
        let mut glyphs = Vec::new();
        let mut max_w = 0.0f32;
        let mut row = 0usize;
        let rtl_any = rtl || has_arabic(text);
        for para in text.split('\n') {
            let wrapped = self.wrap_paragraph(para, size, max_width, rtl_any);
            for line in wrapped {
                let (mut lg, lw) = self.shape_line(&line, size, rtl_any);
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
            baseline: size * 0.84,
        }
    }

    fn sample_glyph(&self, ch: char, u: f32, v: f32) -> f32 {
        let _ = (ch, u, v);
        0.0
    }
}

fn default_coords(font: &Font) -> Vec<f32> {
    if font.axes().is_empty() {
        Vec::new()
    } else {
        font.normalize_coords(&[(*b"wght", 500.0)])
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
