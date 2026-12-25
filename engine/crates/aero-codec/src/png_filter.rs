//! PNG scanline unfiltering, Adam7 de-interlacing, and sub-byte/16-bit sample helpers.
use crate::error::{CodecError, Result};
use crate::png::{ADAM7_DX, ADAM7_DY, ADAM7_X0, ADAM7_Y0};

pub(crate) fn row_bytes(width: usize, bpp_bits: usize) -> Result<usize> {
    let bits = width.checked_mul(bpp_bits).ok_or_else(|| CodecError::limit("PNG row overflow"))?;
    Ok((bits + 7) / 8)
}

pub(crate) fn adam7_total_bytes(w: usize, h: usize, bpp_bits: usize) -> Result<usize> {
    let mut total = 0usize;
    for p in 0..7 {
        let pw = if w > ADAM7_X0[p] { (w - ADAM7_X0[p] + ADAM7_DX[p] - 1) / ADAM7_DX[p] } else { 0 };
        let ph = if h > ADAM7_Y0[p] { (h - ADAM7_Y0[p] + ADAM7_DY[p] - 1) / ADAM7_DY[p] } else { 0 };
        if pw > 0 && ph > 0 {
            let r = row_bytes(pw, bpp_bits)?;
            let pb = (r + 1).checked_mul(ph).ok_or_else(|| CodecError::limit("PNG Adam7 overflow"))?;
            total = total.checked_add(pb).ok_or_else(|| CodecError::limit("PNG Adam7 overflow"))?;
        }
    }
    Ok(total)
}

pub(crate) fn unfilter_pass(
    src: &[u8],
    w: usize,
    h: usize,
    bpp_bits: usize,
    bpp_bytes: usize,
    dst: &mut [u8],
) -> Result<()> {
    let row = row_bytes(w, bpp_bits)?;
    for y in 0..h {
        let f = src[y * (row + 1)];
        let srow = &src[y * (row + 1) + 1..(y + 1) * (row + 1)];
        let d_off = y * row;
        for x in 0..row {
            let a = if x >= bpp_bytes { dst[d_off + x - bpp_bytes] } else { 0 };
            let b = if y > 0 { dst[d_off - row + x] } else { 0 };
            let c = if y > 0 && x >= bpp_bytes { dst[d_off - row + x - bpp_bytes] } else { 0 };
            let pred = match f {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) >> 1) as u8,
                4 => paeth(a, b, c),
                _ => return Err(CodecError::invalid(format!("invalid PNG filter {f}"))),
            };
            dst[d_off + x] = srow[x].wrapping_add(pred);
        }
    }
    Ok(())
}

pub(crate) fn decode_adam7(
    src: &[u8],
    w: usize,
    h: usize,
    bit_depth: u8,
    ch: usize,
    dst: &mut [u8],
) -> Result<()> {
    let bpp_bits = ch * bit_depth as usize;
    let bpp_bytes = (bpp_bits + 7) / 8;
    let full_row = row_bytes(w, bpp_bits)?;
    let mut off = 0usize;
    for p in 0..7 {
        let pw = if w > ADAM7_X0[p] { (w - ADAM7_X0[p] + ADAM7_DX[p] - 1) / ADAM7_DX[p] } else { 0 };
        let ph = if h > ADAM7_Y0[p] { (h - ADAM7_Y0[p] + ADAM7_DY[p] - 1) / ADAM7_DY[p] } else { 0 };
        if pw == 0 || ph == 0 {
            continue;
        }
        let prow = row_bytes(pw, bpp_bits)?;
        let plen = (prow + 1) * ph;
        let mut pbuf = vec![0u8; prow * ph];
        unfilter_pass(&src[off..off + plen], pw, ph, bpp_bits, bpp_bytes, &mut pbuf)?;
        off += plen;
        for py in 0..ph {
            let dy = ADAM7_Y0[p] + py * ADAM7_DY[p];
            let srow = &pbuf[py * prow..(py + 1) * prow];
            let drow = &mut dst[dy * full_row..(dy + 1) * full_row];
            for px in 0..pw {
                let dx = ADAM7_X0[p] + px * ADAM7_DX[p];
                if bit_depth >= 8 {
                    let sb = px * bpp_bytes;
                    let db = dx * bpp_bytes;
                    drow[db..db + bpp_bytes].copy_from_slice(&srow[sb..sb + bpp_bytes]);
                } else {
                    let val = read_sample(srow, px, bit_depth) as u8;
                    write_subbyte(drow, dx, bit_depth, val);
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn filter_pred(f: u8, a: u8, b: u8, c: u8) -> u8 {
    match f {
        0 => 0,
        1 => a,
        2 => b,
        3 => ((a as u16 + b as u16) >> 1) as u8,
        _ => paeth(a, b, c),
    }
}

#[inline]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i32 + b as i32 - c as i32;
    let pa = (p - a as i32).abs();
    let pb = (p - b as i32).abs();
    let pc = (p - c as i32).abs();
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

#[inline]
pub(crate) fn read_sample(row: &[u8], idx: usize, bd: u8) -> u16 {
    match bd {
        1 => ((row[idx >> 3] >> (7 - (idx & 7))) & 1) as u16,
        2 => ((row[idx >> 2] >> ((3 - (idx & 3)) * 2)) & 3) as u16,
        4 => ((row[idx >> 1] >> ((1 - (idx & 1)) * 4)) & 15) as u16,
        8 => row[idx] as u16,
        16 => u16::from_be_bytes([row[idx * 2], row[idx * 2 + 1]]),
        _ => 0,
    }
}

fn write_subbyte(row: &mut [u8], idx: usize, bd: u8, val: u8) {
    let (byte, shift, mask) = match bd {
        1 => (idx >> 3, 7 - (idx & 7), 1u8),
        2 => (idx >> 2, (3 - (idx & 3)) * 2, 3u8),
        _ => (idx >> 1, (1 - (idx & 1)) * 4, 15u8),
    };
    row[byte] = (row[byte] & !(mask << shift)) | ((val & mask) << shift);
}

#[inline]
pub(crate) fn scale_to_u8(v: u16, bd: u8) -> u8 {
    match bd {
        1 => if v != 0 { 255 } else { 0 },
        2 => (v as u8) * 85,
        4 => (v as u8) * 17,
        8 => v as u8,
        16 => (v >> 8) as u8,
        _ => 0,
    }
}

#[inline]
pub(crate) fn read_u32_be(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
