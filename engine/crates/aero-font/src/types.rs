//! Shared error, geometry, metric, bitmap, and shaping types for `aero-font`.
use aero_math::Vec2;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontError {
    pub message: String,
}

impl FontError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FontError {}

pub type Result<T> = std::result::Result<T, FontError>;

/// Four-byte OpenType tag (e.g. `*b"wght"`, `*b"arab"`).
pub type Tag = [u8; 4];

/// Vector outline command in font design units (Y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(Vec2),
    LineTo(Vec2),
    QuadTo(Vec2, Vec2),
    CubicTo(Vec2, Vec2, Vec2),
    Close,
}

/// Complete glyph vector outline plus design-unit bounding box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub cmds: Vec<PathCmd>,
    pub min: Vec2,
    pub max: Vec2,
}

impl Outline {
    pub fn compute_bounds(&mut self) {
        let mut mn = Vec2::splat(f32::MAX);
        let mut mx = Vec2::splat(f32::MIN);
        let mut any = false;
        let mut visit = |p: Vec2| {
            mn = mn.min(p);
            mx = mx.max(p);
            any = true;
        };
        for &c in &self.cmds {
            match c {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => visit(p),
                PathCmd::QuadTo(a, b) => {
                    visit(a);
                    visit(b);
                }
                PathCmd::CubicTo(a, b, c) => {
                    visit(a);
                    visit(b);
                    visit(c);
                }
                PathCmd::Close => {}
            }
        }
        if any {
            self.min = mn;
            self.max = mx;
        } else {
            self.min = Vec2::ZERO;
            self.max = Vec2::ZERO;
        }
    }
}

/// Horizontal glyph advance and left side bearing in design units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlyphMetrics {
    pub advance: u16,
    pub lsb: i16,
}

/// Variable font axis descriptor from `fvar`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VariationAxis {
    pub tag: Tag,
    pub min: f32,
    pub default: f32,
    pub max: f32,
}

/// Single-channel 8-bit anti-aliased coverage bitmap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverageBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Multi-channel signed distance field bitmap (`RGB8`, distance normalized to `[0, 1]`, edge at 0.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsdfBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// One shaped and positioned glyph in visual order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapedGlyph {
    pub glyph_id: u16,
    pub cluster: u32,
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}

#[inline]
pub(crate) fn u16_be(b: &[u8], off: usize) -> Result<u16> {
    let s = b.get(off..off + 2).ok_or_else(|| FontError::new("truncated u16"))?;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}

#[inline]
pub(crate) fn i16_be(b: &[u8], off: usize) -> Result<i16> {
    Ok(u16_be(b, off)? as i16)
}

#[inline]
pub(crate) fn u32_be(b: &[u8], off: usize) -> Result<u32> {
    let s = b.get(off..off + 4).ok_or_else(|| FontError::new("truncated u32"))?;
    Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
pub(crate) fn i32_be(b: &[u8], off: usize) -> Result<i32> {
    Ok(u32_be(b, off)? as i32)
}

#[allow(dead_code)]
#[inline]
pub(crate) fn u24_be(b: &[u8], off: usize) -> Result<u32> {
    let s = b.get(off..off + 3).ok_or_else(|| FontError::new("truncated u24"))?;
    Ok(((s[0] as u32) << 16) | ((s[1] as u32) << 8) | s[2] as u32)
}

#[inline]
pub(crate) fn tag_at(b: &[u8], off: usize) -> Result<Tag> {
    let s = b.get(off..off + 4).ok_or_else(|| FontError::new("truncated tag"))?;
    Ok([s[0], s[1], s[2], s[3]])
}
