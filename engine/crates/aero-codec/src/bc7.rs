//! Fast BC7 block encoder (modes 1, 5, and 6) using projection binning, top-k partitions, and Pool.
use crate::bc::{block_dims, extract_rgba_block};
pub(crate) use crate::bc7_common::*;
pub(crate) use crate::bc7_tables::{ANCHOR2, ANCHOR3_2, ANCHOR3_3, PART2, PART3};
use crate::error::Result;
use crate::image::RgbaImage;
use aero_jobs::Pool;

/// Encodes an RGBA8 image into BC7 blocks using modes 1, 5, and 6 via `aero_jobs::Pool`.
pub fn encode_bc7(img: &RgbaImage, pool: &Pool) -> Result<Vec<u8>> {
    let (bx, by) = block_dims(img.width, img.height)?;
    let (w, h) = (img.width as usize, img.height as usize);
    let mut out = vec![0u8; bx * by * 16];
    pool.slices(&mut out, 512 * 16, |byte_off, piece| {
        let mut bi = byte_off / 16;
        for slot in piece.chunks_exact_mut(16) {
            let (x, y) = (bi % bx, bi / bx);
            let blk = if x * 4 + 4 <= w && y * 4 + 4 <= h {
                extract_rgba_block_fast(&img.pixels, w, x * 4, y * 4)
            } else {
                extract_rgba_block(img, x, y)
            };
            slot.copy_from_slice(&encode_bc7_block(&blk));
            bi += 1;
        }
    });
    Ok(out)
}

#[inline]
fn extract_rgba_block_fast(pixels: &[u8], w: usize, sx: usize, sy: usize) -> [[u8; 4]; 16] {
    let mut blk = [[0u8; 4]; 16];
    for py in 0..4 {
        let row = ((sy + py) * w + sx) * 4;
        for px in 0..4 {
            let o = row + px * 4;
            blk[py * 4 + px] = [pixels[o], pixels[o + 1], pixels[o + 2], pixels[o + 3]];
        }
    }
    blk
}

fn encode_bc7_block(blk: &[[u8; 4]; 16]) -> [u8; 16] {
    let p0 = blk[0];
    let p0u = u32::from_ne_bytes(p0);
    let mut solid = true;
    let mut opaque = p0[3] == 255;
    for p in &blk[1..] {
        if u32::from_ne_bytes(*p) != p0u {
            solid = false;
        }
        opaque &= p[3] == 255;
    }
    if solid {
        return pack_mode6_solid(p0);
    }
    let simd = BlockSimd::from_blk(blk);
    if !opaque {
        let (m5, e5) = encode_mode5(blk, &simd);
        if e5 <= 128 {
            return m5;
        }
        let (m6, e6) = encode_mode6(blk, &simd, false);
        return if e5 < e6 { m5 } else { m6 };
    }
    let (mut best, best_err) = encode_mode6(blk, &simd, true);
    if best_err <= 64 {
        return best;
    }
    let (m1, e1) = encode_mode1(blk, &simd, best_err);
    if e1 < best_err {
        best = m1;
    }
    best
}

fn pack_mode6_solid(p: [u8; 4]) -> [u8; 16] {
    let mut q0 = [0u8; 4];
    let mut best_err = u32::MAX;
    let mut best_pb = 0u8;
    for pb in 0..=1u8 {
        let mut tq = [0u8; 4];
        let mut err = 0u32;
        for c in 0..4 {
            tq[c] = quant_ep(p[c] as f32, 7, Some(pb));
            let u = (tq[c] << 1) | pb;
            let d = p[c] as i32 - u as i32;
            err += (d * d) as u32;
        }
        if err < best_err {
            best_err = err;
            q0 = tq;
            best_pb = pb;
        }
    }
    let mut bo = BitOut::default();
    bo.write(1 << 6, 7);
    for c in 0..4 {
        bo.write(q0[c] as u32, 7);
        bo.write(q0[c] as u32, 7);
    }
    bo.write(best_pb as u32, 1);
    bo.write(best_pb as u32, 1);
    bo.finish()
}

fn eval_mode6_pair(
    simd: &BlockSimd,
    e0f: [f32; 4],
    e1f: [f32; 4],
    p0: u8,
    p1: u8,
    opaque: bool,
) -> ([u8; 4], [u8; 4], [u8; 16], u64) {
    let (mut q0, mut q1) = ([127u8; 4], [127u8; 4]);
    let (mut u0, mut u1) = ([255u8; 4], [255u8; 4]);
    let dims = if opaque { 3 } else { 4 };
    for c in 0..dims {
        q0[c] = quant_ep(e0f[c], 7, Some(p0));
        q1[c] = quant_ep(e1f[c], 7, Some(p1));
        u0[c] = (q0[c] << 1) | p0;
        u1[c] = (q1[c] << 1) | p1;
    }
    let (idxs, err) = simd.fit_full(u0, u1, 15, !opaque);
    (q0, q1, idxs, err)
}

fn encode_mode6(blk: &[[u8; 4]; 16], simd: &BlockSimd, opaque: bool) -> ([u8; 16], u64) {
    let (e0f, e1f) = simd.pca_full(!opaque);
    let p_guess = pick_pair_pbit(e0f, e1f, 7, opaque);
    let (q0, q1, idxs, mut best_err) = eval_mode6_pair(simd, e0f, e1f, p_guess, p_guess, opaque);
    let mut best_cfg = (q0, q1, p_guess, p_guess, idxs);
    if best_err > 8 {
        let alt = 1 - p_guess;
        let (aq0, aq1, aidxs, aerr) = eval_mode6_pair(simd, e0f, e1f, alt, alt, opaque);
        if aerr < best_err {
            best_err = aerr;
            best_cfg = (aq0, aq1, alt, alt, aidxs);
        }
    }
    if best_err > 512 && opaque {
        if let Some((r0, r1)) = refine_ls(blk, &best_cfg.4, &W4, 0xFFFF, 1, false) {
            let (p0, p1) = (best_cfg.2, best_cfg.3);
            let (q0, q1, idxs, err) = eval_mode6_pair(simd, r0, r1, p0, p1, true);
            if err < best_err {
                best_err = err;
                best_cfg = (q0, q1, p0, p1, idxs);
            }
        }
    }
    let (mut q0, mut q1, mut p0, mut p1, mut idxs) = best_cfg;
    if idxs[0] >= 8 {
        std::mem::swap(&mut q0, &mut q1);
        std::mem::swap(&mut p0, &mut p1);
        for v in &mut idxs {
            *v = 15 - *v;
        }
    }
    let mut bo = BitOut::default();
    bo.write(1 << 6, 7);
    for c in 0..4 {
        bo.write(q0[c] as u32, 7);
        bo.write(q1[c] as u32, 7);
    }
    bo.write(p0 as u32, 1);
    bo.write(p1 as u32, 1);
    bo.write(idxs[0] as u32, 3);
    for &idx in &idxs[1..] {
        bo.write(idx as u32, 4);
    }
    (bo.finish(), best_err)
}

#[inline]
fn pick_pair_pbit(e0: [f32; 4], e1: [f32; 4], bits: u32, opaque: bool) -> u8 {
    let dims = if opaque { 3 } else { 4 };
    let mut err0 = 0.0f32;
    let mut err1 = 0.0f32;
    for c in 0..dims {
        let u0 = ((quant_ep(e0[c], bits, Some(0)) << 1) as f32) - e0[c];
        let v0 = ((quant_ep(e1[c], bits, Some(0)) << 1) as f32) - e1[c];
        let u1 = (((quant_ep(e0[c], bits, Some(1)) << 1) | 1) as f32) - e0[c];
        let v1 = (((quant_ep(e1[c], bits, Some(1)) << 1) | 1) as f32) - e1[c];
        err0 += u0 * u0 + v0 * v0;
        err1 += u1 * u1 + v1 * v1;
    }
    if err1 < err0 { 1 } else { 0 }
}

#[inline]
fn fit_mode5_alpha(rblk: &[[u8; 4]; 16]) -> (u8, u8, [u8; 16], u64) {
    let (mut a0, mut a1) = (255u8, 0u8);
    for p in rblk {
        a0 = a0.min(p[3]);
        a1 = a1.max(p[3]);
    }
    let mut aidx = [0u8; 16];
    if a0 == a1 {
        return (a0, a1, aidx, 0);
    }
    let p1 = interp(a0, a1, W2[1]) as i32;
    let p2 = interp(a0, a1, W2[2]) as i32;
    let pal = [a0 as i32, p1, p2, a1 as i32];
    let m01 = (pal[0] + pal[1]) >> 1;
    let m12 = (pal[1] + pal[2]) >> 1;
    let m23 = (pal[2] + pal[3]) >> 1;
    let mut aerr = 0u64;
    for (i, p) in rblk.iter().enumerate() {
        let a = p[3] as i32;
        let bi = if a <= m01 {
            0
        } else if a <= m12 {
            1
        } else if a <= m23 {
            2
        } else {
            3
        };
        let d = a - pal[bi];
        aidx[i] = bi as u8;
        aerr += (d * d) as u64;
    }
    (a0, a1, aidx, aerr)
}

fn encode_mode5(blk: &[[u8; 4]; 16], simd: &BlockSimd) -> ([u8; 16], u64) {
    let mut best_err = u64::MAX;
    let mut best_bytes = [0u8; 16];
    let ranges = channel_ranges(blk);
    let mut max_c = 0usize;
    for c in 1..4 {
        if ranges[c] > ranges[max_c] {
            max_c = c;
        }
    }
    let try_alt = max_c < 3 && ranges[max_c] > ranges[3].saturating_add(16);
    let rots = [0u8, (max_c + 1) as u8];
    let nrot = if try_alt { 2 } else { 1 };
    for &rot in &rots[..nrot] {
        let rblk = if rot == 0 {
            *blk
        } else {
            let mut tmp = [[0u8; 4]; 16];
            for i in 0..16 {
                tmp[i] = rotate_pixel(blk[i], rot);
            }
            tmp
        };
        let (mut a0, mut a1, mut aidx, aerr) = fit_mode5_alpha(&rblk);
        if aerr >= best_err {
            continue;
        }
        let rsimd = if rot == 0 { *simd } else { simd.rotate(rot) };
        let (e0f, e1f) = rsimd.pca_full(false);
        let (mut q0, mut q1) = ([0u8; 3], [0u8; 3]);
        let (mut u0, mut u1) = ([0u8; 4], [0u8; 4]);
        for c in 0..3 {
            q0[c] = quant_ep(e0f[c], 7, None);
            q1[c] = quant_ep(e1f[c], 7, None);
            u0[c] = unquant(q0[c], 7);
            u1[c] = unquant(q1[c], 7);
        }
        let (mut cidx, cerr) = rsimd.fit_full(u0, u1, 3, false);
        let err = cerr + aerr;
        if err < best_err {
            best_err = err;
            if cidx[0] >= 2 {
                std::mem::swap(&mut q0, &mut q1);
                for v in &mut cidx {
                    *v = 3 - *v;
                }
            }
            if aidx[0] >= 2 {
                std::mem::swap(&mut a0, &mut a1);
                for v in &mut aidx {
                    *v = 3 - *v;
                }
            }
            let mut bo = BitOut::default();
            bo.write(1 << 5, 6);
            bo.write(rot as u32, 2);
            for c in 0..3 {
                bo.write(q0[c] as u32, 7);
                bo.write(q1[c] as u32, 7);
            }
            bo.write(a0 as u32, 8);
            bo.write(a1 as u32, 8);
            bo.write(cidx[0] as u32, 1);
            for &v in &cidx[1..] {
                bo.write(v as u32, 2);
            }
            bo.write(aidx[0] as u32, 1);
            for &v in &aidx[1..] {
                bo.write(v as u32, 2);
            }
            best_bytes = bo.finish();
            if err <= 64 {
                break;
            }
        }
    }
    (best_bytes, best_err)
}

fn push_top_partitions(mask: u16, out: &mut [(u32, usize); 3]) {
    for (p, &m) in PART2.iter().enumerate() {
        let d = (mask ^ m).count_ones();
        let s = d.min(16 - d);
        if s < out[2].0 && p != out[0].1 && p != out[1].1 && p != out[2].1 {
            out[2] = (s, p);
            if out[2].0 < out[1].0 {
                out.swap(1, 2);
            }
            if out[1].0 < out[0].0 {
                out.swap(0, 1);
            }
        }
    }
}

fn encode_mode1_subset(
    simd: &BlockSimd,
    mask: u16,
    sub: u16,
) -> ([u8; 3], [u8; 3], u8, [u8; 16], u64) {
    let (e0f, e1f) = simd.pca_masked(mask, sub);
    let pb = pick_pair_pbit(e0f, e1f, 6, true);
    let (mut tq0, mut tq1) = ([0u8; 3], [0u8; 3]);
    let (mut tu0, mut tu1) = ([0u8; 4], [0u8; 4]);
    for c in 0..3 {
        tq0[c] = quant_ep(e0f[c], 6, Some(pb));
        tq1[c] = quant_ep(e1f[c], 6, Some(pb));
        tu0[c] = unquant((tq0[c] << 1) | pb, 7);
        tu1[c] = unquant((tq1[c] << 1) | pb, 7);
    }
    let (ti, te) = simd.fit_masked(tu0, tu1, 7, mask, sub);
    (tq0, tq1, pb, ti, te)
}

fn refine_winner_mode1(
    blk: &[[u8; 4]; 16],
    simd: &BlockSimd,
    pid: usize,
    mut q: [[u8; 3]; 4],
    pbits: [u8; 2],
    mut idxs: [u8; 16],
    mut total_err: u64,
) -> ([[u8; 3]; 4], [u8; 16], u64) {
    let mask = PART2[pid];
    let a2 = ANCHOR2[pid] as usize;
    let mut new_err = 0u64;
    for s in 0..2u16 {
        let Some((r0, r1)) = refine_ls(blk, &idxs, &W3, mask, s, false) else {
            return (q, idxs, total_err);
        };
        let pb = pbits[s as usize];
        let (mut tq0, mut tq1) = ([0u8; 3], [0u8; 3]);
        let (mut tu0, mut tu1) = ([0u8; 4], [0u8; 4]);
        for c in 0..3 {
            tq0[c] = quant_ep(r0[c], 6, Some(pb));
            tq1[c] = quant_ep(r1[c], 6, Some(pb));
            tu0[c] = unquant((tq0[c] << 1) | pb, 7);
            tu1[c] = unquant((tq1[c] << 1) | pb, 7);
        }
        let (mut ti, te) = simd.fit_masked(tu0, tu1, 7, mask, s);
        let anchor = if s == 0 { 0 } else { a2 };
        if ti[anchor] >= 4 {
            std::mem::swap(&mut tq0, &mut tq1);
            for (i, v) in ti.iter_mut().enumerate() {
                if ((mask >> i) & 1) == s {
                    *v = 7 - *v;
                }
            }
        }
        q[s as usize * 2] = tq0;
        q[s as usize * 2 + 1] = tq1;
        for i in 0..16 {
            if ((mask >> i) & 1) == s {
                idxs[i] = ti[i];
            }
        }
        new_err += te;
    }
    if new_err < total_err {
        total_err = new_err;
    }
    (q, idxs, total_err)
}

fn encode_mode1(blk: &[[u8; 4]; 16], simd: &BlockSimd, mode6_err: u64) -> ([u8; 16], u64) {
    // Rank all 64 partitions by XOR+popcnt against luminance and max-range channel splits.
    let ranges = channel_ranges(blk);
    let max_c = if ranges[1] >= ranges[0] && ranges[1] >= ranges[2] {
        1
    } else if ranges[2] >= ranges[0] {
        2
    } else {
        0
    };
    let (mut lsum, mut csum) = (0u32, 0u32);
    for p in blk {
        lsum += p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32;
        csum += p[max_c] as u32;
    }
    let (lavg, cavg) = (lsum >> 4, csum >> 4);
    let (mut lmask, mut cmask) = (0u16, 0u16);
    for (i, p) in blk.iter().enumerate() {
        if p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32 >= lavg {
            lmask |= 1u16 << i;
        }
        if p[max_c] as u32 >= cavg {
            cmask |= 1u16 << i;
        }
    }
    let mut top = [(u32::MAX, usize::MAX); 3];
    push_top_partitions(lmask, &mut top);
    if cmask != lmask {
        push_top_partitions(cmask, &mut top);
    }

    let mut best_err = u64::MAX;
    let mut best_pid = if top[0].1 == usize::MAX { 0 } else { top[0].1 };
    let mut best_q = [[0u8; 3]; 4];
    let mut best_pb = [0u8; 2];
    let mut best_idxs = [0u8; 16];
    for &(score, pid) in &top[..2] {
        if score == u32::MAX {
            continue;
        }
        let mask = PART2[pid];
        let a2 = ANCHOR2[pid] as usize;
        let mut q = [[0u8; 3]; 4];
        let mut pbits = [0u8; 2];
        let mut idxs = [0u8; 16];
        let mut err = 0u64;
        for s in 0..2u16 {
            let (mut sq0, mut sq1, sp, mut sidx, serr) = encode_mode1_subset(simd, mask, s);
            let anchor = if s == 0 { 0 } else { a2 };
            if sidx[anchor] >= 4 {
                std::mem::swap(&mut sq0, &mut sq1);
                for (i, v) in sidx.iter_mut().enumerate() {
                    if ((mask >> i) & 1) == s {
                        *v = 7 - *v;
                    }
                }
            }
            q[s as usize * 2] = sq0;
            q[s as usize * 2 + 1] = sq1;
            pbits[s as usize] = sp;
            for i in 0..16 {
                if ((mask >> i) & 1) == s {
                    idxs[i] = sidx[i];
                }
            }
            err += serr;
        }
        if err < best_err {
            best_err = err;
            best_pid = pid;
            best_q = q;
            best_pb = pbits;
            best_idxs = idxs;
        }
    }
    if best_err > 128 && best_err <= mode6_err.saturating_add(mode6_err >> 1) {
        let (rq, ri, re) = refine_winner_mode1(blk, simd, best_pid, best_q, best_pb, best_idxs, best_err);
        if re < best_err {
            best_q = rq;
            best_idxs = ri;
            best_err = re;
        }
    }
    let a2 = ANCHOR2[best_pid] as usize;
    let mut bo = BitOut::default();
    bo.write(1 << 1, 2);
    bo.write(best_pid as u32, 6);
    for c in 0..3 {
        for ep in 0..4 {
            bo.write(best_q[ep][c] as u32, 6);
        }
    }
    bo.write(best_pb[0] as u32, 1);
    bo.write(best_pb[1] as u32, 1);
    for i in 0..16 {
        let bits = if i == 0 || i == a2 { 2 } else { 3 };
        bo.write(best_idxs[i] as u32, bits);
    }
    (bo.finish(), best_err)
}
