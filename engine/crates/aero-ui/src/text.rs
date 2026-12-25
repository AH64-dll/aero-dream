//! Text shaping/measurement trait for `aero-font` integration plus a built-in 5x7 test font.
use aero_math::Vec2;

/// Metrics for a single positioned glyph returned by a `FontProvider`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapedGlyph {
    pub glyph_id: u32,
    pub ch: char,
    pub pos: Vec2,
    pub size: Vec2,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
    pub advance: f32,
    pub span_index: usize,
}

/// Measured dimensions of a laid-out run of text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLayout {
    pub glyphs: Vec<ShapedGlyph>,
    pub size: Vec2,
    pub baseline: f32,
}

/// Horizontal alignment within a text box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

/// One styled run inside a rich-text widget.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpan {
    pub text: String,
    pub color: [f32; 4],
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

impl TextSpan {
    pub fn plain(text: impl Into<String>, size: f32, color: [f32; 4]) -> Self {
        Self { text: text.into(), color, size, bold: false, italic: false, underline: false }
    }
}

/// Font trait implemented by `aero-font` (or `BitmapTestFont` in tests and headless tools).
pub trait FontProvider {
    /// Measure and position `text` at `size` pixels, wrapping at `max_width` if provided.
    fn layout_text(
        &self,
        text: &str,
        size: f32,
        max_width: Option<f32>,
        rtl: bool,
    ) -> TextLayout;

    /// Sample coverage `0..=1` for a glyph emitted by `layout_text` (used by software rasterizer).
    fn sample_glyph(&self, ch: char, u: f32, v: f32) -> f32 {
        let _ = (ch, u, v);
        0.0
    }
}

/// Built-in 5x7 monochrome bitmap font covering ASCII `0x20..=0x7E` for tests and UI tools.
#[derive(Clone, Copy, Debug, Default)]
pub struct BitmapTestFont;

impl FontProvider for BitmapTestFont {
    fn layout_text(
        &self,
        text: &str,
        size: f32,
        max_width: Option<f32>,
        rtl: bool,
    ) -> TextLayout {
        let cell_w = (size * 0.62).max(1.0);
        let line_h = (size * 1.25).max(1.0);
        let mut lines: Vec<Vec<char>> = vec![Vec::new()];
        for ch in text.chars() {
            if ch == '\n' {
                lines.push(Vec::new());
                continue;
            }
            let cur_w = lines.last().unwrap().len() as f32 * cell_w;
            if let Some(mw) = max_width {
                if mw > cell_w && cur_w + cell_w > mw && !lines.last().unwrap().is_empty() {
                    lines.push(Vec::new());
                }
            }
            lines.last_mut().unwrap().push(ch);
        }
        let mut glyphs = Vec::with_capacity(text.len());
        let mut max_line_w = 0.0f32;
        for (li, line) in lines.iter().enumerate() {
            let lw = line.len() as f32 * cell_w;
            max_line_w = max_line_w.max(lw);
            let y = li as f32 * line_h;
            for (ci, &ch) in line.iter().enumerate() {
                let draw_ci = if rtl { line.len() - 1 - ci } else { ci };
                glyphs.push(ShapedGlyph {
                    glyph_id: ch as u32,
                    ch,
                    pos: Vec2::new(draw_ci as f32 * cell_w, y),
                    size: Vec2::new(cell_w * 0.85, size),
                    uv_min: Vec2::ZERO,
                    uv_max: Vec2::ONE,
                    advance: cell_w,
                    span_index: 0,
                });
            }
        }
        TextLayout {
            glyphs,
            size: Vec2::new(max_line_w, lines.len() as f32 * line_h),
            baseline: size * 0.82,
        }
    }

    fn sample_glyph(&self, ch: char, u: f32, v: f32) -> f32 {
        let gx = (u * 5.0).floor() as i32;
        let gy = (v * 7.0).floor() as i32;
        if !(0..5).contains(&gx) || !(0..7).contains(&gy) {
            return 0.0;
        }
        let rows = glyph_5x7(ch);
        let mask = 1u8 << (4 - gx);
        if rows[gy as usize] & mask != 0 { 1.0 } else { 0.0 }
    }
}

/// Lay out a sequence of rich `TextSpan`s sequentially, preserving per-span indices.
pub fn layout_rich_text(
    spans: &[TextSpan],
    font: &dyn FontProvider,
    max_width: Option<f32>,
    rtl: bool,
) -> TextLayout {
    if spans.len() == 1 {
        return font.layout_text(&spans[0].text, spans[0].size, max_width, rtl);
    }
    let mut glyphs = Vec::new();
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut row_h = 0.0f32;
    let mut max_w = 0.0f32;
    let mut baseline = 0.0f32;
    for (si, sp) in spans.iter().enumerate() {
        let rem = max_width.map(|mw| (mw - x).max(sp.size));
        let sub = font.layout_text(&sp.text, sp.size, rem, rtl);
        if baseline == 0.0 {
            baseline = sub.baseline;
        }
        for mut g in sub.glyphs {
            g.pos.x += x;
            g.pos.y += y;
            g.span_index = si;
            glyphs.push(g);
        }
        if sp.text.contains('\n') {
            y += sub.size.y;
            x = 0.0;
            row_h = 0.0;
        } else {
            x += sub.size.x;
            row_h = row_h.max(sub.size.y);
            max_w = max_w.max(x);
        }
    }
    TextLayout { glyphs, size: Vec2::new(max_w, y + row_h), baseline }
}

/// Minimal 5x7 bitmaps for readable text in the software rasterizer test font.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        '[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
        ']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00010, 0b00100],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '&' => [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
        '|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '<' => [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
        '>' => [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        '\'' => [0b00100, 0b00100, 0b01000, 0b00000, 0b00000, 0b00000, 0b00000],
        _ => [0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111],
    }
}
