//! Truevision TGA image decoder (uncompressed and RLE: color-mapped, true-color, grayscale).
use crate::error::{CodecError, Result};
use crate::image::{checked_image_bytes, RgbaImage};

/// Decodes a TGA image into tightly packed top-left RGBA8, enforcing `max_bytes`.
pub fn decode_tga(input: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    if input.len() < 18 {
        return Err(CodecError::eof("TGA header truncated"));
    }
    let id_len = input[0] as usize;
    let cmap_type = input[1];
    let img_type = input[2];
    let cmap_first = u16::from_le_bytes([input[3], input[4]]) as usize;
    let cmap_len = u16::from_le_bytes([input[5], input[6]]) as usize;
    let cmap_bits = input[7];
    let width = u16::from_le_bytes([input[12], input[13]]) as u32;
    let height = u16::from_le_bytes([input[14], input[15]]) as u32;
    let bpp = input[16];
    let desc = input[17];
    let flip_x = (desc & 0x10) != 0;
    let top_origin = (desc & 0x20) != 0;

    let total_bytes = checked_image_bytes(width, height, 4, max_bytes)?;
    let pixel_bytes = match bpp {
        8 => 1usize,
        15 | 16 => 2,
        24 => 3,
        32 => 4,
        _ => return Err(CodecError::invalid(format!("unsupported TGA pixel depth {bpp}"))),
    };
    let rle = match img_type {
        1 | 2 | 3 => false,
        9 | 10 | 11 => true,
        _ => return Err(CodecError::unsupported(format!("unsupported TGA image type {img_type}"))),
    };
    let base_type = if rle { img_type - 8 } else { img_type };

    let mut pos = 18usize.checked_add(id_len).ok_or_else(|| CodecError::invalid("TGA ID overflow"))?;
    if pos > input.len() {
        return Err(CodecError::eof("TGA image ID truncated"));
    }
    let mut palette: Vec<[u8; 4]> = Vec::new();
    if cmap_type == 1 {
        let cb = match cmap_bits {
            15 | 16 => 2usize,
            24 => 3,
            32 => 4,
            _ => return Err(CodecError::invalid("unsupported TGA colormap entry size")),
        };
        let clen_bytes = cmap_len.checked_mul(cb).ok_or_else(|| CodecError::invalid("TGA cmap overflow"))?;
        if pos + clen_bytes > input.len() {
            return Err(CodecError::eof("TGA colormap truncated"));
        }
        palette.reserve(cmap_len);
        for i in 0..cmap_len {
            let s = &input[pos + i * cb..pos + (i + 1) * cb];
            palette.push(decode_color_entry(s, cmap_bits));
        }
        pos += clen_bytes;
    } else if cmap_type != 0 {
        return Err(CodecError::invalid("invalid TGA colormap type"));
    }
    if base_type == 1 && palette.is_empty() {
        return Err(CodecError::invalid("color-mapped TGA missing colormap"));
    }

    let w = width as usize;
    let h = height as usize;
    let count = w * h;
    let mut out = vec![0u8; total_bytes];
    let mut raw_px = [0u8; 4];

    let mut p = 0usize;
    if !rle {
        let need = count.checked_mul(pixel_bytes).ok_or_else(|| CodecError::invalid("TGA size overflow"))?;
        if pos + need > input.len() {
            return Err(CodecError::eof("TGA pixel data truncated"));
        }
        while p < count {
            raw_px[..pixel_bytes].copy_from_slice(&input[pos..pos + pixel_bytes]);
            pos += pixel_bytes;
            let rgba = convert_pixel(&raw_px[..pixel_bytes], bpp, base_type, &palette, cmap_first)?;
            store_pixel(&mut out, w, h, p, flip_x, top_origin, rgba);
            p += 1;
        }
    } else {
        while p < count {
            if pos >= input.len() {
                return Err(CodecError::eof("TGA RLE packet truncated").at(pos));
            }
            let hdr = input[pos];
            pos += 1;
            let run = (hdr & 0x7F) as usize + 1;
            if p + run > count {
                return Err(CodecError::invalid("TGA RLE overflows image").at(pos));
            }
            if (hdr & 0x80) != 0 {
                if pos + pixel_bytes > input.len() {
                    return Err(CodecError::eof("TGA RLE pixel truncated").at(pos));
                }
                raw_px[..pixel_bytes].copy_from_slice(&input[pos..pos + pixel_bytes]);
                pos += pixel_bytes;
                let rgba = convert_pixel(&raw_px[..pixel_bytes], bpp, base_type, &palette, cmap_first)?;
                for _ in 0..run {
                    store_pixel(&mut out, w, h, p, flip_x, top_origin, rgba);
                    p += 1;
                }
            } else {
                let need = run * pixel_bytes;
                if pos + need > input.len() {
                    return Err(CodecError::eof("TGA raw RLE run truncated").at(pos));
                }
                for _ in 0..run {
                    raw_px[..pixel_bytes].copy_from_slice(&input[pos..pos + pixel_bytes]);
                    pos += pixel_bytes;
                    let rgba =
                        convert_pixel(&raw_px[..pixel_bytes], bpp, base_type, &palette, cmap_first)?;
                    store_pixel(&mut out, w, h, p, flip_x, top_origin, rgba);
                    p += 1;
                }
            }
        }
    }
    Ok(RgbaImage { width, height, pixels: out })
}

fn decode_color_entry(s: &[u8], bits: u8) -> [u8; 4] {
    match bits {
        15 | 16 => {
            let v = u16::from_le_bytes([s[0], s[1]]);
            let r = (((v >> 10) & 0x1F) * 255 / 31) as u8;
            let g = (((v >> 5) & 0x1F) * 255 / 31) as u8;
            let b = ((v & 0x1F) * 255 / 31) as u8;
            let a = if bits == 16 && (v & 0x8000) == 0 { 0 } else { 255 };
            [r, g, b, a]
        }
        24 => [s[2], s[1], s[0], 255],
        _ => [s[2], s[1], s[0], s[3]],
    }
}

fn convert_pixel(
    s: &[u8],
    bpp: u8,
    base_type: u8,
    palette: &[[u8; 4]],
    cmap_first: usize,
) -> Result<[u8; 4]> {
    match base_type {
        1 => {
            let idx = match bpp {
                8 => s[0] as usize,
                16 => u16::from_le_bytes([s[0], s[1]]) as usize,
                _ => return Err(CodecError::invalid("invalid colormapped TGA bpp")),
            };
            let rel = idx.checked_sub(cmap_first).ok_or_else(|| CodecError::invalid("TGA cmap idx"))?;
            palette.get(rel).copied().ok_or_else(|| CodecError::invalid("TGA cmap index out of bounds"))
        }
        2 => Ok(decode_color_entry(s, bpp)),
        3 => {
            let g = s[0];
            let a = if bpp == 16 { s[1] } else { 255 };
            Ok([g, g, g, a])
        }
        _ => Err(CodecError::invalid("invalid TGA base type")),
    }
}

#[inline]
fn store_pixel(
    out: &mut [u8],
    w: usize,
    h: usize,
    idx: usize,
    flip_x: bool,
    top_origin: bool,
    rgba: [u8; 4],
) {
    let sx = idx % w;
    let sy = idx / w;
    let x = if flip_x { w - 1 - sx } else { sx };
    let y = if top_origin { sy } else { h - 1 - sy };
    let o = (y * w + x) * 4;
    out[o..o + 4].copy_from_slice(&rgba);
}
