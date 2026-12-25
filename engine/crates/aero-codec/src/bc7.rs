//! BC7 block encoder (modes 1, 5, and 6 with PCA + refinement) and full mode 0..=7 decoder.
use crate::bc::{block_dims, extract_rgba_block};
use crate::error::Result;
use crate::image::RgbaImage;
use aero_jobs::Pool;

pub(crate) const W2: [u16; 4] = [0, 21, 43, 64];
pub(crate) const W3: [u16; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
pub(crate) const W4: [u16; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

pub(crate) use crate::bc7_tables::{ANCHOR2, ANCHOR3_2, ANCHOR3_3, PART2, PART3};

#[derive(Default)]
struct BitOut {
    bits: u128,
    pos: u32,
}

impl BitOut {
    #[inline]
    fn write(&mut self, val: u32, count: u32) {
        self.bits |= (val as u128) << self.pos;
        self.pos += count;
    }
    fn finish(self) -> [u8; 16] {
        self.bits.to_le_bytes()
    }
}

pub(crate) struct BitIn {
    bits: u128,
    pos: u32,
}

impl BitIn {
    pub(crate) fn new(b: &[u8]) -> Self {
        let mut arr = [0u8; 16];
        arr.copy_from_slice(&b[..16]);
        Self { bits: u128::from_le_bytes(arr), pos: 0 }
    }
    #[inline]
    pub(crate) fn read(&mut self, count: u32) -> u8 {
        if count == 0 {
            return 0;
        }
        let v = ((self.bits >> self.pos) & ((1u128 << count) - 1)) as u8;
        self.pos += count;
        v
    }
}

#[inline]
pub(crate) fn unquant(val: u8, bits: u32) -> u8 {
    if bits >= 8 {
        val
    } else if bits == 0 {
        0
    } else {
        let v = (val as u32) << (8 - bits);
        (v | (v >> bits)) as u8
    }
}

#[inline]
pub(crate) fn interp(e0: u8, e1: u8, w: u16) -> u8 {
    (((64 - w) * e0 as u16 + w * e1 as u16 + 32) >> 6) as u8
}

/// Encodes an RGBA8 image into BC7 blocks using modes 1, 5, and 6 via `aero_jobs::Pool`.
pub fn encode_bc7(img: &RgbaImage, pool: &Pool) -> Result<Vec<u8>> {
    let (bx, by) = block_dims(img.width, img.height)?;
    let mut out = vec![0u8; bx * by * 16];
    pool.slices(&mut out, 16 * 16, |byte_off, piece| {
        let mut bi = byte_off / 16;
        for slot in piece.chunks_exact_mut(16) {
            let blk = extract_rgba_block(img, bi % bx, bi / bx);
            slot.copy_from_slice(&encode_bc7_block(&blk));
            bi += 1;
        }
    });
    Ok(out)
}

fn encode_bc7_block(blk: &[[u8; 4]; 16]) -> [u8; 16] {
    let opaque = blk.iter().all(|p| p[3] == 255);
    let (mut best, mut best_err) = encode_mode6(blk);
    if best_err == 0 {
        return best;
    }
    let (m5, e5) = encode_mode5(blk, opaque);
    if e5 < best_err {
        best = m5;
        best_err = e5;
    }
    if opaque && best_err > 16 {
        let (m1, e1) = encode_mode1(blk);
        if e1 < best_err {
            best = m1;
        }
    }
    best
}

fn pca_subset_4d(blk: &[[u8; 4]; 16], mask: u16, sub: u16, use_alpha: bool) -> ([f32; 4], [f32; 4]) {
    let mut mean = [0.0f32; 4];
    let mut cnt = 0.0f32;
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        mean[0] += p[0] as f32;
        mean[1] += p[1] as f32;
        mean[2] += p[2] as f32;
        if use_alpha {
            mean[3] += p[3] as f32;
        }
        cnt += 1.0;
    }
    if cnt == 0.0 {
        return ([0.0; 4], [0.0; 4]);
    }
    let dims = if use_alpha { 4 } else { 3 };
    for c in 0..dims {
        mean[c] /= cnt;
    }
    let mut cov = [[0.0f32; 4]; 4];
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        for r in 0..dims {
            let dr = p[r] as f32 - mean[r];
            for c in 0..dims {
                cov[r][c] += dr * (p[c] as f32 - mean[c]);
            }
        }
    }
    let mut dir = [1.0f32, 1.0, 1.0, if use_alpha { 1.0 } else { 0.0 }];
    for _ in 0..8 {
        let mut next = [0.0f32; 4];
        let mut mx = 0.0f32;
        for r in 0..dims {
            let mut s = 0.0f32;
            for c in 0..dims {
                s += cov[r][c] * dir[c];
            }
            next[r] = s;
            mx = mx.max(s.abs());
        }
        if mx < 1e-6 {
            break;
        }
        for r in 0..dims {
            dir[r] = next[r] / mx;
        }
    }
    let (mut mn_t, mut mx_t) = (f32::MAX, f32::MIN);
    let (mut mn_v, mut mx_v) = (mean, mean);
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        let mut t = 0.0f32;
        for c in 0..dims {
            t += (p[c] as f32 - mean[c]) * dir[c];
        }
        if t < mn_t {
            mn_t = t;
            mn_v = [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32];
        }
        if t > mx_t {
            mx_t = t;
            mx_v = [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32];
        }
    }
    (mn_v, mx_v)
}

#[inline]
fn quant_ep(v: f32, bits: u32, pbit: Option<u8>) -> u8 {
    let c = v.clamp(0.0, 255.0);
    if let Some(p) = pbit {
        let max_q = (1u32 << bits) - 1;
        let q = (((c * ((1u32 << (bits + 1)) - 1) as f32) / 255.0) - p as f32) * 0.5;
        q.round().clamp(0.0, max_q as f32) as u8
    } else {
        let max_q = (1u32 << bits) - 1;
        (c * max_q as f32 / 255.0).round().clamp(0.0, max_q as f32) as u8
    }
}

fn fit_indices_4d(
    blk: &[[u8; 4]; 16],
    e0: [u8; 4],
    e1: [u8; 4],
    weights: &[u16],
    mask: u16,
    sub: u16,
    use_alpha: bool,
) -> ([u8; 16], u64) {
    let mut idxs = [0u8; 16];
    let mut err = 0u64;
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        let mut bi = 0u8;
        let mut bd = u32::MAX;
        for (j, &w) in weights.iter().enumerate() {
            let dr = p[0] as i32 - interp(e0[0], e1[0], w) as i32;
            let dg = p[1] as i32 - interp(e0[1], e1[1], w) as i32;
            let db = p[2] as i32 - interp(e0[2], e1[2], w) as i32;
            let mut d = (dr * dr + dg * dg + db * db) as u32;
            if use_alpha {
                let da = p[3] as i32 - interp(e0[3], e1[3], w) as i32;
                d += (da * da) as u32;
            }
            if d < bd {
                bd = d;
                bi = j as u8;
            }
        }
        idxs[i] = bi;
        err += bd as u64;
    }
    (idxs, err)
}

fn encode_mode6(blk: &[[u8; 4]; 16]) -> ([u8; 16], u64) {
    let (e0f, e1f) = pca_subset_4d(blk, 0xFFFF, 1, true);
    let mut best_err = u64::MAX;
    let mut best_cfg = ([0u8; 4], [0u8; 4], 0u8, 0u8, [0u8; 16]);
    for p0 in 0..=1u8 {
        for p1 in 0..=1u8 {
            let mut q0 = [0u8; 4];
            let mut q1 = [0u8; 4];
            let mut u0 = [0u8; 4];
            let mut u1 = [0u8; 4];
            for c in 0..4 {
                q0[c] = quant_ep(e0f[c], 7, Some(p0));
                q1[c] = quant_ep(e1f[c], 7, Some(p1));
                u0[c] = (q0[c] << 1) | p0;
                u1[c] = (q1[c] << 1) | p1;
            }
            let (idxs, err) = fit_indices_4d(blk, u0, u1, &W4, 0xFFFF, 1, true);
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
    bo.write(1 << 6, 7); // mode 6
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

pub(crate) fn rotate_pixel(mut p: [u8; 4], rot: u8) -> [u8; 4] {
    match rot {
        1 => p.swap(0, 3),
        2 => p.swap(1, 3),
        3 => p.swap(2, 3),
        _ => {}
    }
    p
}

fn encode_mode5(blk: &[[u8; 4]; 16], opaque: bool) -> ([u8; 16], u64) {
    let rots: &[u8] = if opaque { &[0] } else { &[0, 1, 2, 3] };
    let mut best_err = u64::MAX;
    let mut best_bytes = [0u8; 16];
    for &rot in rots {
        let mut rblk = [[0u8; 4]; 16];
        for i in 0..16 {
            rblk[i] = rotate_pixel(blk[i], rot);
        }
        let (e0f, e1f) = pca_subset_4d(&rblk, 0xFFFF, 1, false);
        let mut q0 = [0u8; 3];
        let mut q1 = [0u8; 3];
        let mut u0 = [0u8; 4];
        let mut u1 = [0u8; 4];
        for c in 0..3 {
            q0[c] = quant_ep(e0f[c], 7, None);
            q1[c] = quant_ep(e1f[c], 7, None);
            u0[c] = unquant(q0[c], 7);
            u1[c] = unquant(q1[c], 7);
        }
        let (mut cidx, cerr) = fit_indices_4d(&rblk, u0, u1, &W2, 0xFFFF, 1, false);
        let (mut a0, mut a1) = (255u8, 0u8);
        for p in &rblk {
            a0 = a0.min(p[3]);
            a1 = a1.max(p[3]);
        }
        let mut aidx = [0u8; 16];
        let mut aerr = 0u64;
        for (i, p) in rblk.iter().enumerate() {
            let mut bi = 0u8;
            let mut bd = u32::MAX;
            for (j, &w) in W2.iter().enumerate() {
                let d = p[3] as i32 - interp(a0, a1, w) as i32;
                let sq = (d * d) as u32;
                if sq < bd {
                    bd = sq;
                    bi = j as u8;
                }
            }
            aidx[i] = bi;
            aerr += bd as u64;
        }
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
            bo.write(1 << 5, 6); // mode 5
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
        }
    }
    (best_bytes, best_err)
}

fn subset_bbox_err(blk: &[[u8; 4]; 16], mask: u16, sub: u16) -> u64 {
    let mut mn = [255u8; 3];
    let mut mx = [0u8; 3];
    let mut cnt = 0u64;
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) == sub {
            cnt += 1;
            for c in 0..3 {
                mn[c] = mn[c].min(p[c]);
                mx[c] = mx[c].max(p[c]);
            }
        }
    }
    let mut diag = 0u64;
    for c in 0..3 {
        let d = (mx[c] - mn[c]) as u64;
        diag += d * d;
    }
    diag * cnt
}

fn encode_mode1(blk: &[[u8; 4]; 16]) -> ([u8; 16], u64) {
    // Score all 64 partitions by bounding-box spread and refine the top 8.
    let mut scores: [(u64, usize); 64] = [(0, 0); 64];
    for p in 0..64 {
        let m = PART2[p];
        scores[p] = (subset_bbox_err(blk, m, 0) + subset_bbox_err(blk, m, 1), p);
    }
    scores.sort_by_key(|&(s, p)| (s, p));
    let mut best_err = u64::MAX;
    let mut best_bytes = [0u8; 16];
    for &(_, pid) in &scores[..8] {
        let mask = PART2[pid];
        let a2 = ANCHOR2[pid] as usize;
        let mut q = [[0u8; 3]; 4];
        let mut pbits = [0u8; 2];
        let mut idxs = [0u8; 16];
        let mut err = 0u64;
        for s in 0..2u16 {
            let (e0f, e1f) = pca_subset_4d(blk, mask, s, false);
            let mut sub_err = u64::MAX;
            let mut sub_q0 = [0u8; 3];
            let mut sub_q1 = [0u8; 3];
            let mut sub_p = 0u8;
            let mut sub_idx = [0u8; 16];
            for pb in 0..=1u8 {
                let mut tq0 = [0u8; 3];
                let mut tq1 = [0u8; 3];
                let mut tu0 = [0u8; 4];
                let mut tu1 = [0u8; 4];
                for c in 0..3 {
                    tq0[c] = quant_ep(e0f[c], 6, Some(pb));
                    tq1[c] = quant_ep(e1f[c], 6, Some(pb));
                    tu0[c] = unquant((tq0[c] << 1) | pb, 7);
                    tu1[c] = unquant((tq1[c] << 1) | pb, 7);
                }
                let (ti, te) = fit_indices_4d(blk, tu0, tu1, &W3, mask, s, false);
                if te < sub_err {
                    sub_err = te;
                    sub_q0 = tq0;
                    sub_q1 = tq1;
                    sub_p = pb;
                    sub_idx = ti;
                }
            }
            let anchor = if s == 0 { 0 } else { a2 };
            if sub_idx[anchor] >= 4 {
                std::mem::swap(&mut sub_q0, &mut sub_q1);
                for (i, v) in sub_idx.iter_mut().enumerate() {
                    if ((mask >> i) & 1) == s {
                        *v = 7 - *v;
                    }
                }
            }
            q[s as usize * 2] = sub_q0;
            q[s as usize * 2 + 1] = sub_q1;
            pbits[s as usize] = sub_p;
            for i in 0..16 {
                if ((mask >> i) & 1) == s {
                    idxs[i] = sub_idx[i];
                }
            }
            err += sub_err;
        }
        if err < best_err {
            best_err = err;
            let mut bo = BitOut::default();
            bo.write(1 << 1, 2); // mode 1
            bo.write(pid as u32, 6);
            for c in 0..3 {
                for ep in 0..4 {
                    bo.write(q[ep][c] as u32, 6);
                }
            }
            bo.write(pbits[0] as u32, 1);
            bo.write(pbits[1] as u32, 1);
            for i in 0..16 {
                let bits = if i == 0 || i == a2 { 2 } else { 3 };
                bo.write(idxs[i] as u32, bits);
            }
            best_bytes = bo.finish();
        }
    }
    (best_bytes, best_err)
}

