//! Plain decoded image and audio buffers plus checked dimension helpers.
use crate::error::{CodecError, Result};

/// Tightly packed 8-bit RGBA image, row-major from top-left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Tightly packed linear 32-bit float RGB HDR image, row-major from top-left.
#[derive(Clone, Debug, PartialEq)]
pub struct HdrImage {
    pub width: u32,
    pub height: u32,
    pub exposure: f32,
    pub pixels: Vec<f32>,
}

impl HdrImage {
    /// Converts RGB f32 pixels into RGBA f32 with alpha = 1.0.
    pub fn to_rgba_f32(&self) -> Vec<f32> {
        let count = (self.width as usize) * (self.height as usize);
        let mut out = Vec::with_capacity(count * 4);
        for i in 0..count {
            let o = i * 3;
            out.push(self.pixels[o]);
            out.push(self.pixels[o + 1]);
            out.push(self.pixels[o + 2]);
            out.push(1.0);
        }
        out
    }
}

/// Interleaved floating-point PCM audio buffer (`[-1.0, 1.0]` for nominal full scale).
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl AudioBuffer {
    pub fn frames(&self) -> usize {
        if self.channels == 0 { 0 } else { self.samples.len() / self.channels as usize }
    }
}

/// Checks non-zero dimensions and returns `width * height * bytes_per_pixel` if within `max_bytes`.
pub(crate) fn checked_image_bytes(
    width: u32,
    height: u32,
    bytes_per_pixel: usize,
    max_bytes: usize,
) -> Result<usize> {
    if width == 0 || height == 0 {
        return Err(CodecError::invalid("image dimension is zero"));
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| CodecError::limit("image dimensions overflow"))?;
    let bytes = pixels
        .checked_mul(bytes_per_pixel)
        .ok_or_else(|| CodecError::limit("image byte size overflow"))?;
    if bytes > max_bytes {
        return Err(CodecError::limit(format!("image needs {bytes} bytes, limit is {max_bytes}")));
    }
    Ok(bytes)
}
