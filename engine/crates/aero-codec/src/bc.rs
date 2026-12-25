//! BC1, BC3, BC4, and BC5 block texture encoders (parallel via `aero_jobs::Pool`) and decoders.
use crate::error::{CodecError, Result};
use crate::image::{checked_image_bytes, RgbaImage};
use aero_jobs::Pool;

const BC_GRAIN: usize = 64;

/// Block-compressed texture formats supported by `aero-codec`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BcFormat {
    Bc1,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
}

impl BcFormat {
    pub fn block_bytes(self) -> usize {
        match self {
            Self::Bc1 | Self::Bc4 => 8,
            Self::Bc3 | Self::Bc5 | Self::Bc7 => 16,
        }
    }
    pub fn encoded_size(self, width: u32, height: u32) -> Result<usize> {
        let bx = ((width as usize).max(1) + 3) / 4;
        let by = ((height as usize).max(1) + 3) / 4;
        let blocks = bx.checked_mul(by).ok_or_else(|| CodecError::limit("BC block count overflow"))?;
        blocks.checked_mul(self.block_bytes()).ok_or_else(|| CodecError::limit("BC byte size overflow"))
    }
}

pub(crate) fn block_dims(w: u32, h: u32) -> Result<(usize, usize)> {
    if w == 0 || h == 0 {
        return Err(CodecError::invalid("BC texture dimension is zero"));
    }
    Ok((((w as usize) + 3) / 4, ((h as usize) + 3) / 4))
}

pub(crate) fn extract_rgba_block(img: &RgbaImage, bx: usize, by: usize) -> [[u8; 4]; 16] {
    let w = img.width as usize;
    let h = img.height as usize;
    let mut blk = [[0u8; 4]; 16];
    for py in 0..4 {
        let sy = (by * 4 + py).min(h - 1);
        for px in 0..4 {
            let sx = (bx * 4 + px).min(w - 1);
            let o = (sy * w + sx) * 4;
            blk[py * 4 + px] = [
                img.pixels[o],
                img.pixels[o + 1],
                img.pixels[o + 2],
                img.pixels[o + 3],
            ];
        }
    }
    blk
}

fn extract_ch_block(
    data: &[u8], w: usize, h: usize, stride: usize, ch: usize, bx: usize, by: usize,
) -> [u8; 16] {
    let mut blk = [0u8; 16];
    for py in 0..4 {
        let sy = (by * 4 + py).min(h - 1);
        for px in 0..4 {
            let sx = (bx * 4 + px).min(w - 1);
            blk[py * 4 + px] = data[(sy * w + sx) * stride + ch];
        }
    }
    blk
}

#[inline]
pub(crate) fn rgb_to_565(c: [f32; 3]) -> u16 {
    let r = (c[0].clamp(0.0, 255.0) * (31.0 / 255.0)).round() as u16;
    let g = (c[1].clamp(0.0, 255.0) * (63.0 / 255.0)).round() as u16;
    let b = (c[2].clamp(0.0, 255.0) * (31.0 / 255.0)).round() as u16;
    (r << 11) | (g << 5) | b
}

#[inline]
pub(crate) fn rgb565_to_888(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 31) as u8;
    let g = ((c >> 5) & 63) as u8;
    let b = (c & 31) as u8;
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// Computes the dominant axis of a 16-pixel RGB cloud via covariance power iteration.
pub(crate) fn pca_endpoints_rgb(blk: &[[u8; 4]; 16]) -> ([f32; 3], [f32; 3]) {
    let mut mean = [0.0f32; 3];
    for p in blk {
        mean[0] += p[0] as f32;
        mean[1] += p[1] as f32;
        mean[2] += p[2] as f32;
    }
    mean[0] /= 16.0;
    mean[1] /= 16.0;
    mean[2] /= 16.0;

    let mut cov = [0.0f32; 6]; // xx, xy, xz, yy, yz, zz
    for p in blk {
        let d0 = p[0] as f32 - mean[0];
        let d1 = p[1] as f32 - mean[1];
        let d2 = p[2] as f32 - mean[2];
        cov[0] += d0 * d0;
        cov[1] += d0 * d1;
        cov[2] += d0 * d2;
        cov[3] += d1 * d1;
        cov[4] += d1 * d2;
        cov[5] += d2 * d2;
    }
    let mut dir = [1.0f32, 1.0, 1.0];
    for _ in 0..8 {
        let nx = cov[0] * dir[0] + cov[1] * dir[1] + cov[2] * dir[2];
        let ny = cov[1] * dir[0] + cov[3] * dir[1] + cov[4] * dir[2];
        let nz = cov[2] * dir[0] + cov[4] * dir[1] + cov[5] * dir[2];
        let m = nx.abs().max(ny.abs()).max(nz.abs());
        if m < 1e-6 {
            break;
        }
        dir = [nx / m, ny / m, nz / m];
    }
    let mut min_t = f32::MAX;
    let mut max_t = f32::MIN;
    let mut min_c = mean;
    let mut max_c = mean;
    for p in blk {
        let d0 = p[0] as f32 - mean[0];
        let d1 = p[1] as f32 - mean[1];
        let d2 = p[2] as f32 - mean[2];
        let t = d0 * dir[0] + d1 * dir[1] + d2 * dir[2];
        if t < min_t {
            min_t = t;
            min_c = [p[0] as f32, p[1] as f32, p[2] as f32];
        }
        if t > max_t {
            max_t = t;
            max_c = [p[0] as f32, p[1] as f32, p[2] as f32];
        }
    }
    (max_c, min_c)
}

pub(crate) fn bc1_palette(c0: u16, c1: u16) -> [[u8; 4]; 4] {
    let a = rgb565_to_888(c0);
    let b = rgb565_to_888(c1);
    if c0 > c1 {
        [
            [a[0], a[1], a[2], 255],
            [b[0], b[1], b[2], 255],
            [
                ((2 * a[0] as u16 + b[0] as u16 + 1) / 3) as u8,
                ((2 * a[1] as u16 + b[1] as u16 + 1) / 3) as u8,
                ((2 * a[2] as u16 + b[2] as u16 + 1) / 3) as u8,
                255,
            ],
            [
                ((a[0] as u16 + 2 * b[0] as u16 + 1) / 3) as u8,
                ((a[1] as u16 + 2 * b[1] as u16 + 1) / 3) as u8,
                ((a[2] as u16 + 2 * b[2] as u16 + 1) / 3) as u8,
                255,
            ],
        ]
    } else {
        [
            [a[0], a[1], a[2], 255],
            [b[0], b[1], b[2], 255],
            [
                ((a[0] as u16 + b[0] as u16) >> 1) as u8,
                ((a[1] as u16 + b[1] as u16) >> 1) as u8,
                ((a[2] as u16 + b[2] as u16) >> 1) as u8,
                255,
            ],
            [0, 0, 0, 0],
        ]
    }
}

fn fit_bc1_indices(blk: &[[u8; 4]; 16], c0: u16, c1: u16, alpha_mode: bool) -> (u32, u64) {
    let pal = bc1_palette(c0, c1);
    let mut bits = 0u32;
    let mut err = 0u64;
    let count = if alpha_mode { 3 } else { 4 };
    for (i, p) in blk.iter().enumerate() {
        if alpha_mode && p[3] < 128 {
            bits |= 3 << (i * 2);
            continue;
        }
        let mut best_idx = 0usize;
        let mut best_d = u32::MAX;
        for (j, pal_c) in pal[..count].iter().enumerate() {
            let dr = p[0] as i32 - pal_c[0] as i32;
            let dg = p[1] as i32 - pal_c[1] as i32;
            let db = p[2] as i32 - pal_c[2] as i32;
            let d = (dr * dr + dg * dg + db * db) as u32;
            if d < best_d {
                best_d = d;
                best_idx = j;
            }
        }
        bits |= (best_idx as u32) << (i * 2);
        err += best_d as u64;
    }
    (bits, err)
}

fn refine_bc1_endpoints(blk: &[[u8; 4]; 16], bits: u32, alpha_mode: bool) -> Option<(u16, u16)> {
    const W4: [f32; 4] = [0.0, 1.0, 1.0 / 3.0, 2.0 / 3.0];
    const W3: [f32; 3] = [0.0, 1.0, 0.5];
    let mut aa = 0.0f32;
    let mut ab = 0.0f32;
    let mut bb = 0.0f32;
    let mut ax = [0.0f32; 3];
    let mut bx = [0.0f32; 3];
    for (i, p) in blk.iter().enumerate() {
        let idx = ((bits >> (i * 2)) & 3) as usize;
        if alpha_mode && idx == 3 {
            continue;
        }
        let t = if alpha_mode { W3[idx] } else { W4[idx] };
        let s = 1.0 - t;
        aa += s * s;
        ab += s * t;
        bb += t * t;
        for c in 0..3 {
            ax[c] += s * p[c] as f32;
            bx[c] += t * p[c] as f32;
        }
    }
    let det = aa * bb - ab * ab;
    if det.abs() < 1e-4 {
        return None;
    }
    let inv = 1.0 / det;
    let e0 = [
        (bb * ax[0] - ab * bx[0]) * inv,
        (bb * ax[1] - ab * bx[1]) * inv,
        (bb * ax[2] - ab * bx[2]) * inv,
    ];
    let e1 = [
        (-ab * ax[0] + aa * bx[0]) * inv,
        (-ab * ax[1] + aa * bx[1]) * inv,
        (-ab * ax[2] + aa * bx[2]) * inv,
    ];
    let mut c0 = rgb_to_565(e0);
    let mut c1 = rgb_to_565(e1);
    if alpha_mode {
        if c0 > c1 {
            std::mem::swap(&mut c0, &mut c1);
        }
    } else if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    Some((c0, c1))
}

fn encode_bc1_block(blk: &[[u8; 4]; 16], allow_alpha: bool) -> [u8; 8] {
    let has_alpha = allow_alpha && blk.iter().any(|p| p[3] < 128);
    let (e0, e1) = pca_endpoints_rgb(blk);
    let mut c0 = rgb_to_565(e0);
    let mut c1 = rgb_to_565(e1);
    if has_alpha {
        if c0 > c1 {
            std::mem::swap(&mut c0, &mut c1);
        }
    } else if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    } else if c0 == c1 {
        let mut out = [0u8; 8];
        out[0..2].copy_from_slice(&c0.to_le_bytes());
        out[2..4].copy_from_slice(&c1.to_le_bytes());
        if has_alpha {
            let mut bits = 0u32;
            for (i, p) in blk.iter().enumerate() {
                if p[3] < 128 {
                    bits |= 3 << (i * 2);
                }
            }
            out[4..8].copy_from_slice(&bits.to_le_bytes());
        }
        return out;
    }
    let (mut best_bits, mut best_err) = fit_bc1_indices(blk, c0, c1, has_alpha);
    for _ in 0..3 {
        let Some((nc0, nc1)) = refine_bc1_endpoints(blk, best_bits, has_alpha) else { break };
        if nc0 == c0 && nc1 == c1 {
            break;
        }
        let (nb, ne) = fit_bc1_indices(blk, nc0, nc1, has_alpha);
        if ne < best_err {
            c0 = nc0;
            c1 = nc1;
            best_bits = nb;
            best_err = ne;
        } else {
            break;
        }
    }
    if !has_alpha && c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    if has_alpha && c0 > c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    let mut out = [0u8; 8];
    out[0..2].copy_from_slice(&c0.to_le_bytes());
    out[2..4].copy_from_slice(&c1.to_le_bytes());
    out[4..8].copy_from_slice(&best_bits.to_le_bytes());
    out
}

pub(crate) fn bc4_palette(a0: u8, a1: u8) -> [u8; 8] {
    let mut p = [0u8; 8];
    p[0] = a0;
    p[1] = a1;
    let (x, y) = (a0 as u16, a1 as u16);
    if a0 > a1 {
        p[2] = ((6 * x + y + 3) / 7) as u8;
        p[3] = ((5 * x + 2 * y + 3) / 7) as u8;
        p[4] = ((4 * x + 3 * y + 3) / 7) as u8;
        p[5] = ((3 * x + 4 * y + 3) / 7) as u8;
        p[6] = ((2 * x + 5 * y + 3) / 7) as u8;
        p[7] = ((x + 6 * y + 3) / 7) as u8;
    } else {
        p[2] = ((4 * x + y + 2) / 5) as u8;
        p[3] = ((3 * x + 2 * y + 2) / 5) as u8;
        p[4] = ((2 * x + 3 * y + 2) / 5) as u8;
        p[5] = ((x + 4 * y + 2) / 5) as u8;
        p[6] = 0;
        p[7] = 255;
    }
    p
}

fn fit_bc4_mode(vals: &[u8; 16], a0: u8, a1: u8) -> ([u8; 8], u64) {
    let pal = bc4_palette(a0, a1);
    let mut bits = 0u64;
    let mut err = 0u64;
    for (i, &v) in vals.iter().enumerate() {
        let mut bi = 0u64;
        let mut bd = u32::MAX;
        for (j, &pc) in pal.iter().enumerate() {
            let d = (v as i32 - pc as i32).abs() as u32;
            let sq = d * d;
            if sq < bd {
                bd = sq;
                bi = j as u64;
            }
        }
        bits |= bi << (i * 3);
        err += bd as u64;
    }
    let mut out = [0u8; 8];
    out[0] = a0;
    out[1] = a1;
    let bb = bits.to_le_bytes();
    out[2..8].copy_from_slice(&bb[..6]);
    (out, err)
}

fn encode_bc4_block(vals: &[u8; 16]) -> [u8; 8] {
    let mut mn = 255u8;
    let mut mx = 0u8;
    let mut mn_in = 255u8;
    let mut mx_in = 0u8;
    for &v in vals {
        mn = mn.min(v);
        mx = mx.max(v);
        if v > 0 && v < 255 {
            mn_in = mn_in.min(v);
            mx_in = mx_in.max(v);
        }
    }
    let (mut best, mut best_err) = if mx > mn {
        fit_bc4_mode(vals, mx, mn)
    } else {
        fit_bc4_mode(vals, mx, mx)
    };
    if mn_in <= mx_in && (mn == 0 || mx == 255) {
        let (cand, cerr) = fit_bc4_mode(vals, mn_in, mx_in);
        if cerr < best_err {
            best = cand;
            best_err = cerr;
        }
    }
    let _ = best_err;
    best
}

/// Encodes an RGBA8 image into BC1 blocks (with 1-bit punch-through alpha if `alpha_cutout`).
pub fn encode_bc1(img: &RgbaImage, alpha_cutout: bool, pool: &Pool) -> Result<Vec<u8>> {
    let (bx, by) = block_dims(img.width, img.height)?;
    let mut out = vec![0u8; bx * by * 8];
    pool.slices(&mut out, BC_GRAIN * 8, |byte_off, piece| {
        let mut bi = byte_off / 8;
        for slot in piece.chunks_exact_mut(8) {
            let blk = extract_rgba_block(img, bi % bx, bi / bx);
            slot.copy_from_slice(&encode_bc1_block(&blk, alpha_cutout));
            bi += 1;
        }
    });
    Ok(out)
}

/// Encodes an RGBA8 image into BC3 blocks (BC4 alpha + BC1 RGB).
pub fn encode_bc3(img: &RgbaImage, pool: &Pool) -> Result<Vec<u8>> {
    let (bx, by) = block_dims(img.width, img.height)?;
    let mut out = vec![0u8; bx * by * 16];
    pool.slices(&mut out, BC_GRAIN * 16, |byte_off, piece| {
        let mut bi = byte_off / 16;
        for slot in piece.chunks_exact_mut(16) {
            let blk = extract_rgba_block(img, bi % bx, bi / bx);
            let mut a = [0u8; 16];
            for k in 0..16 {
                a[k] = blk[k][3];
            }
            slot[..8].copy_from_slice(&encode_bc4_block(&a));
            slot[8..16].copy_from_slice(&encode_bc1_block(&blk, false));
            bi += 1;
        }
    });
    Ok(out)
}

/// Encodes a single-channel 8-bit image into BC4 blocks.
pub fn encode_bc4(width: u32, height: u32, data: &[u8], pool: &Pool) -> Result<Vec<u8>> {
    let need = checked_image_bytes(width, height, 1, usize::MAX)?;
    if data.len() != need {
        return Err(CodecError::invalid("BC4 input size mismatch"));
    }
    let (bx, by) = block_dims(width, height)?;
    let mut out = vec![0u8; bx * by * 8];
    let (w, h) = (width as usize, height as usize);
    pool.slices(&mut out, BC_GRAIN * 8, |byte_off, piece| {
        let mut bi = byte_off / 8;
        for slot in piece.chunks_exact_mut(8) {
            let blk = extract_ch_block(data, w, h, 1, 0, bi % bx, bi / bx);
            slot.copy_from_slice(&encode_bc4_block(&blk));
            bi += 1;
        }
    });
    Ok(out)
}

/// Encodes a two-channel 8-bit RG image (e.g. normal map XY) into BC5 blocks.
pub fn encode_bc5(width: u32, height: u32, rg: &[u8], pool: &Pool) -> Result<Vec<u8>> {
    let need = checked_image_bytes(width, height, 2, usize::MAX)?;
    if rg.len() != need {
        return Err(CodecError::invalid("BC5 input size mismatch"));
    }
    let (bx, by) = block_dims(width, height)?;
    let mut out = vec![0u8; bx * by * 16];
    let (w, h) = (width as usize, height as usize);
    pool.slices(&mut out, BC_GRAIN * 16, |byte_off, piece| {
        let mut bi = byte_off / 16;
        for slot in piece.chunks_exact_mut(16) {
            let (x, y) = (bi % bx, bi / bx);
            let r = extract_ch_block(rg, w, h, 2, 0, x, y);
            let g = extract_ch_block(rg, w, h, 2, 1, x, y);
            slot[..8].copy_from_slice(&encode_bc4_block(&r));
            slot[8..16].copy_from_slice(&encode_bc4_block(&g));
            bi += 1;
        }
    });
    Ok(out)
}


pub(crate) fn store_block(out: &mut [u8], w: usize, h: usize, bx: usize, by: usize, blk: &[[u8; 4]; 16]) {
    for py in 0..4 {
        let dy = by * 4 + py;
        if dy >= h {
            continue;
        }
        for px in 0..4 {
            let dx = bx * 4 + px;
            if dx >= w {
                continue;
            }
            let o = (dy * w + dx) * 4;
            out[o..o + 4].copy_from_slice(&blk[py * 4 + px]);
        }
    }
}
