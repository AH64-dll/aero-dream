//! Radiance RGBE (`.hdr` / `.pic`) image decoder.
use crate::error::{CodecError, Result};
use crate::image::{checked_image_bytes, HdrImage};
use aero_math::exp2;

/// Decodes a Radiance RGBE `.hdr` image into linear RGB float pixels.
pub fn decode_hdr(input: &[u8], max_bytes: usize) -> Result<HdrImage> {
    let mut pos = 0usize;
    let first = read_line(input, &mut pos)?;
    if !first.starts_with(b"#?RADIANCE") && !first.starts_with(b"#?RGBE") {
        return Err(CodecError::invalid("missing Radiance HDR magic header"));
    }
    let mut exposure = 1.0f32;
    let mut fmt_ok = false;
    loop {
        let line = read_line(input, &mut pos)?;
        if line.is_empty() {
            break;
        }
        if let Some(rest) = line.strip_prefix(b"FORMAT=") {
            if rest == b"32-bit_rle_rgbe" {
                fmt_ok = true;
            } else {
                return Err(CodecError::unsupported("unsupported HDR format"));
            }
        } else if let Some(rest) = line.strip_prefix(b"EXPOSURE=") {
            if let Ok(s) = std::str::from_utf8(rest) {
                if let Ok(v) = s.trim().parse::<f32>() {
                    if v.is_finite() && v > 0.0 {
                        exposure *= v;
                    }
                }
            }
        }
    }
    if !fmt_ok {
        return Err(CodecError::invalid("HDR header missing FORMAT=32-bit_rle_rgbe"));
    }
    let res_line = read_line(input, &mut pos)?;
    let (width, height, flip_y, flip_x) = parse_resolution(res_line)?;
    let total_bytes = checked_image_bytes(width, height, 12, max_bytes)?;
    let w = width as usize;
    let h = height as usize;
    let mut pixels = vec![0.0f32; total_bytes / 4];
    let mut scan = vec![0u8; w * 4];

    for row in 0..h {
        decode_scanline(input, &mut pos, w, &mut scan)?;
        let dst_y = if flip_y { h - 1 - row } else { row };
        for col in 0..w {
            let dst_x = if flip_x { w - 1 - col } else { col };
            let r = scan[col * 4];
            let g = scan[col * 4 + 1];
            let b = scan[col * 4 + 2];
            let e = scan[col * 4 + 3];
            let o = (dst_y * w + dst_x) * 3;
            if e == 0 {
                pixels[o] = 0.0;
                pixels[o + 1] = 0.0;
                pixels[o + 2] = 0.0;
            } else {
                let scale = exp2(e as f32 - 136.0);
                pixels[o] = r as f32 * scale;
                pixels[o + 1] = g as f32 * scale;
                pixels[o + 2] = b as f32 * scale;
            }
        }
    }
    Ok(HdrImage { width, height, exposure, pixels })
}

fn read_line<'a>(input: &'a [u8], pos: &mut usize) -> Result<&'a [u8]> {
    let start = *pos;
    while *pos < input.len() {
        let b = input[*pos];
        if b == b'\n' {
            let end = if *pos > start && input[*pos - 1] == b'\r' { *pos - 1 } else { *pos };
            *pos += 1;
            return Ok(&input[start..end]);
        }
        *pos += 1;
    }
    Err(CodecError::eof("unterminated HDR header line").at(start))
}

fn parse_resolution(line: &[u8]) -> Result<(u32, u32, bool, bool)> {
    let s = std::str::from_utf8(line).map_err(|_| CodecError::invalid("non-UTF8 HDR resolution"))?;
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 4 {
        return Err(CodecError::invalid("invalid HDR resolution line"));
    }
    let flip_y = match parts[0] {
        "-Y" => false,
        "+Y" => true,
        _ => return Err(CodecError::invalid("HDR resolution must start with -Y or +Y")),
    };
    let h: u32 = parts[1].parse().map_err(|_| CodecError::invalid("bad HDR height"))?;
    let flip_x = match parts[2] {
        "+X" => false,
        "-X" => true,
        _ => return Err(CodecError::invalid("HDR resolution must contain +X or -X")),
    };
    let w: u32 = parts[3].parse().map_err(|_| CodecError::invalid("bad HDR width"))?;
    Ok((w, h, flip_y, flip_x))
}

fn decode_scanline(input: &[u8], pos: &mut usize, w: usize, scan: &mut [u8]) -> Result<()> {
    if *pos + 4 > input.len() {
        return Err(CodecError::eof("HDR scanline truncated").at(*pos));
    }
    let b0 = input[*pos];
    let b1 = input[*pos + 1];
    let b2 = input[*pos + 2];
    let b3 = input[*pos + 3];
    // Adaptive new-style RLE scanline.
    if w >= 8 && w <= 0x7FFF && b0 == 2 && b1 == 2 && (b2 & 0x80) == 0 {
        let sw = ((b2 as usize) << 8) | b3 as usize;
        if sw != w {
            return Err(CodecError::invalid("HDR RLE scanline width mismatch").at(*pos));
        }
        *pos += 4;
        for c in 0..4 {
            let mut x = 0usize;
            while x < w {
                if *pos >= input.len() {
                    return Err(CodecError::eof("HDR RLE data truncated").at(*pos));
                }
                let code = input[*pos];
                *pos += 1;
                if code > 128 {
                    let count = (code - 128) as usize;
                    if *pos >= input.len() || x + count > w {
                        return Err(CodecError::invalid("HDR RLE run out of bounds").at(*pos));
                    }
                    let val = input[*pos];
                    *pos += 1;
                    for k in 0..count {
                        scan[(x + k) * 4 + c] = val;
                    }
                    x += count;
                } else {
                    let count = code as usize;
                    if count == 0 || *pos + count > input.len() || x + count > w {
                        return Err(CodecError::invalid("HDR RLE literal out of bounds").at(*pos));
                    }
                    for k in 0..count {
                        scan[(x + k) * 4 + c] = input[*pos + k];
                    }
                    *pos += count;
                    x += count;
                }
            }
        }
        return Ok(());
    }
    // Uncompressed or old-style RLE scanline.
    let mut x = 0usize;
    let mut rshift = 0u32;
    while x < w {
        if *pos + 4 > input.len() {
            return Err(CodecError::eof("HDR scanline truncated").at(*pos));
        }
        let r = input[*pos];
        let g = input[*pos + 1];
        let b = input[*pos + 2];
        let e = input[*pos + 3];
        *pos += 4;
        if r == 1 && g == 1 && b == 1 {
            if x == 0 {
                return Err(CodecError::invalid("HDR old-RLE repeat at start of scanline"));
            }
            let count = (e as usize) << rshift;
            if x + count > w {
                return Err(CodecError::invalid("HDR old-RLE repeat overflows scanline"));
            }
            let prev = [
                scan[(x - 1) * 4],
                scan[(x - 1) * 4 + 1],
                scan[(x - 1) * 4 + 2],
                scan[(x - 1) * 4 + 3],
            ];
            for k in 0..count {
                scan[(x + k) * 4..((x + k) * 4 + 4)].copy_from_slice(&prev);
            }
            x += count;
            rshift = (rshift + 8).min(24);
        } else {
            scan[x * 4] = r;
            scan[x * 4 + 1] = g;
            scan[x * 4 + 2] = b;
            scan[x * 4 + 3] = e;
            x += 1;
            rshift = 0;
        }
    }
    Ok(())
}
