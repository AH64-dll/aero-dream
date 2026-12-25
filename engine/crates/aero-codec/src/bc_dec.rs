//! BC1, BC3, BC4, and BC5 block texture decoders.
use crate::bc::{bc1_palette, bc4_palette, block_dims, store_block};
use crate::error::{CodecError, Result};
use crate::image::{checked_image_bytes, RgbaImage};

fn decode_bc4_block(b: &[u8]) -> [u8; 16] {
    let pal = bc4_palette(b[0], b[1]);
    let bits = u64::from_le_bytes([b[2], b[3], b[4], b[5], b[6], b[7], 0, 0]);
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = pal[((bits >> (i * 3)) & 7) as usize];
    }
    out
}

fn decode_bc1_block(b: &[u8]) -> [[u8; 4]; 16] {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    let bits = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let pal = bc1_palette(c0, c1);
    let mut out = [[0u8; 4]; 16];
    for i in 0..16 {
        out[i] = pal[((bits >> (i * 2)) & 3) as usize];
    }
    out
}

/// Decodes BC1 blocks into an RGBA8 image.
pub fn decode_bc1(width: u32, height: u32, data: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    let total = checked_image_bytes(width, height, 4, max_bytes)?;
    let (bx, by) = block_dims(width, height)?;
    if data.len() != bx * by * 8 {
        return Err(CodecError::invalid("BC1 data length mismatch"));
    }
    let mut pixels = vec![0u8; total];
    for y in 0..by {
        for x in 0..bx {
            let blk = decode_bc1_block(&data[(y * bx + x) * 8..][..8]);
            store_block(&mut pixels, width as usize, height as usize, x, y, &blk);
        }
    }
    Ok(RgbaImage { width, height, pixels })
}

/// Decodes BC3 blocks into an RGBA8 image.
pub fn decode_bc3(width: u32, height: u32, data: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    let total = checked_image_bytes(width, height, 4, max_bytes)?;
    let (bx, by) = block_dims(width, height)?;
    if data.len() != bx * by * 16 {
        return Err(CodecError::invalid("BC3 data length mismatch"));
    }
    let mut pixels = vec![0u8; total];
    for y in 0..by {
        for x in 0..bx {
            let b = &data[(y * bx + x) * 16..][..16];
            let a = decode_bc4_block(&b[..8]);
            let mut blk = decode_bc1_block(&b[8..16]);
            for k in 0..16 {
                blk[k][3] = a[k];
            }
            store_block(&mut pixels, width as usize, height as usize, x, y, &blk);
        }
    }
    Ok(RgbaImage { width, height, pixels })
}

/// Decodes BC4 blocks into a grayscale RGBA8 image.
pub fn decode_bc4(width: u32, height: u32, data: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    let total = checked_image_bytes(width, height, 4, max_bytes)?;
    let (bx, by) = block_dims(width, height)?;
    if data.len() != bx * by * 8 {
        return Err(CodecError::invalid("BC4 data length mismatch"));
    }
    let mut pixels = vec![0u8; total];
    for y in 0..by {
        for x in 0..bx {
            let r = decode_bc4_block(&data[(y * bx + x) * 8..][..8]);
            let mut blk = [[0u8; 4]; 16];
            for k in 0..16 {
                blk[k] = [r[k], r[k], r[k], 255];
            }
            store_block(&mut pixels, width as usize, height as usize, x, y, &blk);
        }
    }
    Ok(RgbaImage { width, height, pixels })
}

/// Decodes BC5 blocks into an RGBA8 image (R, G, 0, 255).
pub fn decode_bc5(width: u32, height: u32, data: &[u8], max_bytes: usize) -> Result<RgbaImage> {
    let total = checked_image_bytes(width, height, 4, max_bytes)?;
    let (bx, by) = block_dims(width, height)?;
    if data.len() != bx * by * 16 {
        return Err(CodecError::invalid("BC5 data length mismatch"));
    }
    let mut pixels = vec![0u8; total];
    for y in 0..by {
        for x in 0..bx {
            let b = &data[(y * bx + x) * 16..][..16];
            let r = decode_bc4_block(&b[..8]);
            let g = decode_bc4_block(&b[8..16]);
            let mut blk = [[0u8; 4]; 16];
            for k in 0..16 {
                blk[k] = [r[k], g[k], 0, 255];
            }
            store_block(&mut pixels, width as usize, height as usize, x, y, &blk);
        }
    }
    Ok(RgbaImage { width, height, pixels })
}

