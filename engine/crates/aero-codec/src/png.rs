//! PNG decoder (all color types, bit depths 1/2/4/8/16, Adam7, PLTE, tRNS) and encoder.
use crate::error::{CodecError, Result};
use crate::hash::crc32;
use crate::image::{checked_image_bytes, RgbaImage};
use crate::png_filter::{
    adam7_total_bytes, decode_adam7, filter_pred, read_sample, read_u32_be, row_bytes, scale_to_u8,
    unfilter_pass,
};
use crate::zlib_gzip::{zlib_compress, zlib_decompress};

const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
pub(crate) const ADAM7_X0: [usize; 7] = [0, 4, 0, 2, 0, 1, 0];
pub(crate) const ADAM7_Y0: [usize; 7] = [0, 0, 4, 0, 2, 0, 1];
pub(crate) const ADAM7_DX: [usize; 7] = [8, 8, 4, 4, 2, 2, 1];
pub(crate) const ADAM7_DY: [usize; 7] = [8, 8, 8, 4, 4, 2, 2];

/// PNG color format codes matching the PNG specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngColor {
    Gray = 0,
    Rgb = 2,
    Indexed = 3,
    GrayAlpha = 4,
    Rgba = 6,
}

impl PngColor {
    fn from_u8(v: u8) -> Result<Self> {
        match v {
            0 => Ok(Self::Gray),
            2 => Ok(Self::Rgb),
            3 => Ok(Self::Indexed),
            4 => Ok(Self::GrayAlpha),
            6 => Ok(Self::Rgba),
            _ => Err(CodecError::invalid(format!("invalid PNG color type {v}"))),
        }
    }
    fn channels(self) -> usize {
        match self {
            Self::Gray | Self::Indexed => 1,
            Self::GrayAlpha => 2,
            Self::Rgb => 3,
            Self::Rgba => 4,
        }
    }
}

/// Raw decoded PNG preserving bit depth, color type, palette, and transparency chunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngImage {
    pub width: u32,
    pub height: u32,
    pub color_type: PngColor,
    pub bit_depth: u8,
    pub is_srgb: bool,
    pub palette: Vec<[u8; 3]>,
    pub trns: Vec<u8>,
    pub pixels: Vec<u8>,
}

/// Decodes a PNG file into an 8-bit RGBA image, enforcing `max_bytes` on output size.
pub fn decode_png(input: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    let raw = decode_png_raw(input, max_bytes)?;
    raw.to_rgba8(max_bytes)
}

/// Decodes a PNG file while keeping its native color type and bit depth.
pub fn decode_png_raw(input: &[u8], max_bytes: usize) -> Result<PngImage> {
    if input.len() < 8 || input[..8] != PNG_SIG {
        return Err(CodecError::invalid("bad PNG signature"));
    }
    let mut pos = 8usize;
    let mut ihdr: Option<(u32, u32, u8, PngColor, u8)> = None;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut is_srgb = false;
    let mut idat = Vec::new();
    let mut saw_iend = false;

    while pos < input.len() {
        if pos + 12 > input.len() {
            return Err(CodecError::eof("PNG chunk header truncated").at(pos));
        }
        let len = read_u32_be(input, pos) as usize;
        let ctype = &input[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len).ok_or_else(|| CodecError::invalid("PNG chunk len"))?;
        if data_end + 4 > input.len() {
            return Err(CodecError::eof("PNG chunk data truncated").at(pos));
        }
        let data = &input[data_start..data_end];
        let want_crc = read_u32_be(input, data_end);
        let got_crc = crc32(&input[pos + 4..data_end]);
        if got_crc != want_crc {
            return Err(CodecError::checksum("PNG chunk CRC mismatch").at(pos));
        }
        pos = data_end + 4;

        match ctype {
            b"IHDR" => {
                if ihdr.is_some() || data.len() != 13 {
                    return Err(CodecError::invalid("invalid PNG IHDR chunk"));
                }
                let w = read_u32_be(data, 0);
                let h = read_u32_be(data, 4);
                let bd = data[8];
                let ct = PngColor::from_u8(data[9])?;
                let comp = data[10];
                let filt = data[11];
                let interlace = data[12];
                validate_ihdr(w, h, bd, ct, comp, filt, interlace)?;
                ihdr = Some((w, h, bd, ct, interlace));
            }
            b"PLTE" => {
                if ihdr.is_none() || data.is_empty() || data.len() % 3 != 0 || data.len() > 768 {
                    return Err(CodecError::invalid("invalid PNG PLTE chunk"));
                }
                palette.clear();
                for c in data.chunks_exact(3) {
                    palette.push([c[0], c[1], c[2]]);
                }
            }
            b"tRNS" => {
                if ihdr.is_none() {
                    return Err(CodecError::invalid("PNG tRNS before IHDR"));
                }
                trns = data.to_vec();
            }
            b"sRGB" => {
                is_srgb = true;
            }
            b"IDAT" => {
                if ihdr.is_none() {
                    return Err(CodecError::invalid("PNG IDAT before IHDR"));
                }
                if idat.len().saturating_add(data.len()) > max_bytes.saturating_add(1024 * 1024) {
                    return Err(CodecError::limit("PNG IDAT stream exceeds limit"));
                }
                idat.extend_from_slice(data);
            }
            b"IEND" => {
                saw_iend = true;
                break;
            }
            _ => {
                // Unknown ancillary chunk ignored; critical chunks must be rejected.
                if (ctype[0] & 0x20) == 0 {
                    return Err(CodecError::unsupported("unknown critical PNG chunk"));
                }
            }
        }
    }

    let (width, height, bit_depth, color_type, interlace) =
        ihdr.ok_or_else(|| CodecError::invalid("missing PNG IHDR"))?;
    if !saw_iend {
        return Err(CodecError::eof("missing PNG IEND chunk"));
    }
    if color_type == PngColor::Indexed && palette.is_empty() {
        return Err(CodecError::invalid("indexed PNG missing PLTE"));
    }
    let ch = color_type.channels();
    let bpp_bits = ch * bit_depth as usize;
    let bpp_bytes = (bpp_bits + 7) / 8;
    let full_row = row_bytes(width as usize, bpp_bits)?;
    let out_bytes = full_row
        .checked_mul(height as usize)
        .ok_or_else(|| CodecError::limit("PNG buffer overflow"))?;
    if out_bytes > max_bytes {
        return Err(CodecError::limit("PNG decoded size exceeds limit"));
    }
    let expected_raw = if interlace == 0 {
        (full_row + 1)
            .checked_mul(height as usize)
            .ok_or_else(|| CodecError::limit("PNG scanline size overflow"))?
    } else {
        adam7_total_bytes(width as usize, height as usize, bpp_bits)?
    };
    let infl_limit = expected_raw.min(max_bytes.saturating_add(height as usize + 64));
    let inflated = zlib_decompress(&idat, infl_limit)?;
    if inflated.len() != expected_raw {
        return Err(CodecError::invalid("PNG decompressed length mismatch"));
    }

    let mut pixels = vec![0u8; out_bytes];
    if interlace == 0 {
        unfilter_pass(&inflated, width as usize, height as usize, bpp_bits, bpp_bytes, &mut pixels)?;
    } else {
        decode_adam7(&inflated, width as usize, height as usize, bit_depth, ch, &mut pixels)?;
    }
    Ok(PngImage { width, height, color_type, bit_depth, is_srgb, palette, trns, pixels })
}

impl PngImage {
    /// Expands this PNG to tightly packed 8-bit RGBA, applying palette and `tRNS`.
    pub fn to_rgba8(&self, max_bytes: usize) -> Result<RgbaImage> {
        let total = checked_image_bytes(self.width, self.height, 4, max_bytes)?;
        let w = self.width as usize;
        let h = self.height as usize;
        let ch = self.color_type.channels();
        let row_len = row_bytes(w, ch * self.bit_depth as usize)?;
        let mut out = vec![0u8; total];
        let trns_gray = if self.color_type == PngColor::Gray && self.trns.len() >= 2 {
            Some(u16::from_be_bytes([self.trns[0], self.trns[1]]))
        } else {
            None
        };
        let trns_rgb = if self.color_type == PngColor::Rgb && self.trns.len() >= 6 {
            Some([
                u16::from_be_bytes([self.trns[0], self.trns[1]]),
                u16::from_be_bytes([self.trns[2], self.trns[3]]),
                u16::from_be_bytes([self.trns[4], self.trns[5]]),
            ])
        } else {
            None
        };

        for y in 0..h {
            let src = &self.pixels[y * row_len..(y + 1) * row_len];
            let dst = &mut out[y * w * 4..(y + 1) * w * 4];
            match self.color_type {
                PngColor::Gray => {
                    for x in 0..w {
                        let raw = read_sample(src, x, self.bit_depth);
                        let g = scale_to_u8(raw, self.bit_depth);
                        let a = if trns_gray == Some(raw) { 0 } else { 255 };
                        let o = x * 4;
                        dst[o] = g;
                        dst[o + 1] = g;
                        dst[o + 2] = g;
                        dst[o + 3] = a;
                    }
                }
                PngColor::GrayAlpha => {
                    for x in 0..w {
                        let g = scale_to_u8(read_sample(src, x * 2, self.bit_depth), self.bit_depth);
                        let a = scale_to_u8(read_sample(src, x * 2 + 1, self.bit_depth), self.bit_depth);
                        let o = x * 4;
                        dst[o] = g;
                        dst[o + 1] = g;
                        dst[o + 2] = g;
                        dst[o + 3] = a;
                    }
                }
                PngColor::Rgb => {
                    for x in 0..w {
                        let rr = read_sample(src, x * 3, self.bit_depth);
                        let gg = read_sample(src, x * 3 + 1, self.bit_depth);
                        let bb = read_sample(src, x * 3 + 2, self.bit_depth);
                        let a = if trns_rgb == Some([rr, gg, bb]) { 0 } else { 255 };
                        let o = x * 4;
                        dst[o] = scale_to_u8(rr, self.bit_depth);
                        dst[o + 1] = scale_to_u8(gg, self.bit_depth);
                        dst[o + 2] = scale_to_u8(bb, self.bit_depth);
                        dst[o + 3] = a;
                    }
                }
                PngColor::Rgba => {
                    for x in 0..w {
                        let o = x * 4;
                        dst[o] = scale_to_u8(read_sample(src, x * 4, self.bit_depth), self.bit_depth);
                        dst[o + 1] =
                            scale_to_u8(read_sample(src, x * 4 + 1, self.bit_depth), self.bit_depth);
                        dst[o + 2] =
                            scale_to_u8(read_sample(src, x * 4 + 2, self.bit_depth), self.bit_depth);
                        dst[o + 3] =
                            scale_to_u8(read_sample(src, x * 4 + 3, self.bit_depth), self.bit_depth);
                    }
                }
                PngColor::Indexed => {
                    for x in 0..w {
                        let idx = read_sample(src, x, self.bit_depth) as usize;
                        let rgb = self.palette.get(idx).copied().ok_or_else(|| {
                            CodecError::invalid("PNG palette index out of range")
                        })?;
                        let a = self.trns.get(idx).copied().unwrap_or(255);
                        let o = x * 4;
                        dst[o] = rgb[0];
                        dst[o + 1] = rgb[1];
                        dst[o + 2] = rgb[2];
                        dst[o + 3] = a;
                    }
                }
            }
        }
        Ok(RgbaImage { width: self.width, height: self.height, pixels: out })
    }
}

/// Encodes an 8-bit image (`Gray`, `GrayAlpha`, `Rgb`, or `Rgba`) into PNG bytes.
pub fn encode_png(width: u32, height: u32, color: PngColor, data: &[u8]) -> Result<Vec<u8>> {
    if color == PngColor::Indexed {
        return Err(CodecError::unsupported("indexed PNG encoding not supported"));
    }
    let ch = color.channels();
    let expected = checked_image_bytes(width, height, ch, usize::MAX)?;
    if data.len() != expected {
        return Err(CodecError::invalid("PNG encode buffer size mismatch"));
    }
    let w = width as usize;
    let h = height as usize;
    let row_len = w * ch;
    let mut filtered = Vec::with_capacity((row_len + 1) * h);
    let empty = vec![0u8; row_len];
    let mut cand = vec![0u8; row_len];
    for y in 0..h {
        let cur = &data[y * row_len..(y + 1) * row_len];
        let prev = if y == 0 { &empty[..] } else { &data[(y - 1) * row_len..y * row_len] };
        let mut best_f = 0u8;
        let mut best_score = u64::MAX;
        let mut best_row = cur.to_vec();
        for f in 0..5u8 {
            let mut score = 0u64;
            for x in 0..row_len {
                let a = if x >= ch { cur[x - ch] } else { 0 };
                let b = prev[x];
                let c = if x >= ch { prev[x - ch] } else { 0 };
                let pred = filter_pred(f, a, b, c);
                let v = cur[x].wrapping_sub(pred);
                cand[x] = v;
                score += (v as i8).unsigned_abs() as u64;
            }
            if score < best_score {
                best_score = score;
                best_f = f;
                best_row.copy_from_slice(&cand);
            }
        }
        filtered.push(best_f);
        filtered.extend_from_slice(&best_row);
    }
    let compressed = zlib_compress(&filtered, 6);
    let mut out = Vec::with_capacity(64 + compressed.len());
    out.extend_from_slice(&PNG_SIG);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = color as u8;
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &compressed);
    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

/// Encodes an 8-bit RGBA image to PNG bytes.
pub fn encode_png_rgba8(img: &RgbaImage) -> Result<Vec<u8>> {
    encode_png(img.width, img.height, PngColor::Rgba, &img.pixels)
}

fn write_chunk(out: &mut Vec<u8>, ctype: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(ctype);
    out.extend_from_slice(data);
    let c = crc32(&out[start..]);
    out.extend_from_slice(&c.to_be_bytes());
}

fn validate_ihdr(w: u32, h: u32, bd: u8, ct: PngColor, comp: u8, filt: u8, interlace: u8) -> Result<()> {
    if w == 0 || h == 0 {
        return Err(CodecError::invalid("PNG zero dimension"));
    }
    let ok_bd = match ct {
        PngColor::Gray => matches!(bd, 1 | 2 | 4 | 8 | 16),
        PngColor::Rgb | PngColor::GrayAlpha | PngColor::Rgba => matches!(bd, 8 | 16),
        PngColor::Indexed => matches!(bd, 1 | 2 | 4 | 8),
    };
    if !ok_bd || comp != 0 || filt != 0 || interlace > 1 {
        return Err(CodecError::invalid("invalid PNG IHDR parameters"));
    }
    Ok(())
}

