//! Shared BC7 bitstream helpers, quantization, PCA axis fitting, and projection index search.

pub(crate) const W2: [u16; 4] = [0, 21, 43, 64];
pub(crate) const W3: [u16; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
pub(crate) const W4: [u16; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

#[derive(Default)]
pub(crate) struct BitOut {
    bits: u128,
    pos: u32,
}

impl BitOut {
    #[inline]
    pub(crate) fn write(&mut self, val: u32, count: u32) {
        self.bits |= (val as u128) << self.pos;
        self.pos += count;
    }

    pub(crate) fn finish(self) -> [u8; 16] {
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

#[inline]
pub(crate) fn rotate_pixel(mut p: [u8; 4], rot: u8) -> [u8; 4] {
    match rot {
        1 => p.swap(0, 3),
        2 => p.swap(1, 3),
        3 => p.swap(2, 3),
        _ => {}
    }
    p
}

#[inline]
pub(crate) fn quant_ep(v: f32, bits: u32, pbit: Option<u8>) -> u8 {
    let c = v.clamp(0.0, 255.0);
    let max_q = (1u32 << bits) - 1;
    if let Some(p) = pbit {
        let q = (((c * ((1u32 << (bits + 1)) - 1) as f32) / 255.0) - p as f32) * 0.5;
        q.round().clamp(0.0, max_q as f32) as u8
    } else {
        (c * max_q as f32 / 255.0).round().clamp(0.0, max_q as f32) as u8
    }
}

pub(crate) fn channel_ranges(blk: &[[u8; 4]; 16]) -> [u8; 4] {
    let mut mn = [255u8; 4];
    let mut mx = [0u8; 4];
    for p in blk {
        for c in 0..4 {
            mn[c] = mn[c].min(p[c]);
            mx[c] = mx[c].max(p[c]);
        }
    }
    [mx[0] - mn[0], mx[1] - mn[1], mx[2] - mn[2], mx[3] - mn[3]]
}

pub(crate) fn pca_subset(
    blk: &[[u8; 4]; 16],
    mask: u16,
    sub: u16,
    use_alpha: bool,
) -> ([f32; 4], [f32; 4]) {
    let dims = if use_alpha { 4 } else { 3 };
    let mut mean = [0.0f32; 4];
    let mut cnt = 0.0f32;
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        for c in 0..dims {
            mean[c] += p[c] as f32;
        }
        cnt += 1.0;
    }
    if cnt == 0.0 {
        return ([0.0; 4], [0.0; 4]);
    }
    let inv = 1.0 / cnt;
    for c in 0..dims {
        mean[c] *= inv;
    }
    let mut cov = [[0.0f32; 4]; 4];
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        let d = [
            p[0] as f32 - mean[0],
            p[1] as f32 - mean[1],
            p[2] as f32 - mean[2],
            if use_alpha { p[3] as f32 - mean[3] } else { 0.0 },
        ];
        for r in 0..dims {
            for c in r..dims {
                cov[r][c] += d[r] * d[c];
            }
        }
    }
    for r in 0..dims {
        for c in 0..r {
            cov[r][c] = cov[c][r];
        }
    }
    let mut dir = [1.0f32, 0.7, 0.4, if use_alpha { 0.5 } else { 0.0 }];
    for _ in 0..4 {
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
        let inv_m = 1.0 / mx;
        for r in 0..dims {
            dir[r] = next[r] * inv_m;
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

/// Refines endpoints once via ordinary least squares against fixed interpolation weights.
pub(crate) fn refine_ls(
    blk: &[[u8; 4]; 16],
    idxs: &[u8; 16],
    weights: &[u16],
    mask: u16,
    sub: u16,
    use_alpha: bool,
) -> Option<([f32; 4], [f32; 4])> {
    let dims = if use_alpha { 4 } else { 3 };
    let (mut aa, mut ab, mut bb) = (0.0f32, 0.0f32, 0.0f32);
    let (mut ax, mut bx) = ([0.0f32; 4], [0.0f32; 4]);
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        let b = weights[idxs[i] as usize] as f32 * (1.0 / 64.0);
        let a = 1.0 - b;
        aa += a * a;
        ab += a * b;
        bb += b * b;
        for c in 0..dims {
            let v = p[c] as f32;
            ax[c] += a * v;
            bx[c] += b * v;
        }
    }
    let det = aa * bb - ab * ab;
    if det.abs() < 1e-4 {
        return None;
    }
    let inv = 1.0 / det;
    let (mut e0, mut e1) = ([0.0f32; 4], [0.0f32; 4]);
    for c in 0..dims {
        e0[c] = (bb * ax[c] - ab * bx[c]) * inv;
        e1[c] = (aa * bx[c] - ab * ax[c]) * inv;
    }
    Some((e0, e1))
}

/// Projects each pixel onto `[e0, e1]` and tests `{idx-1, idx, idx+1}` instead of all weights.
#[inline]
pub(crate) fn fit_indices_proj(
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
    let max_idx = (weights.len() - 1) as i32;
    let d0 = e1[0] as f32 - e0[0] as f32;
    let d1 = e1[1] as f32 - e0[1] as f32;
    let d2 = e1[2] as f32 - e0[2] as f32;
    let d3 = if use_alpha { e1[3] as f32 - e0[3] as f32 } else { 0.0 };
    let len_sq = d0 * d0 + d1 * d1 + d2 * d2 + d3 * d3;
    let inv_len = if len_sq > 1e-4 { max_idx as f32 / len_sq } else { 0.0 };
    let mut pal = [[0i32; 4]; 16];
    for (j, &w) in weights.iter().enumerate() {
        pal[j][0] = interp(e0[0], e1[0], w) as i32;
        pal[j][1] = interp(e0[1], e1[1], w) as i32;
        pal[j][2] = interp(e0[2], e1[2], w) as i32;
        pal[j][3] = if use_alpha { interp(e0[3], e1[3], w) as i32 } else { 255 };
    }
    for (i, p) in blk.iter().enumerate() {
        if ((mask >> i) & 1) != sub {
            continue;
        }
        let est = if len_sq > 1e-4 {
            let mut dot = (p[0] as f32 - e0[0] as f32) * d0
                + (p[1] as f32 - e0[1] as f32) * d1
                + (p[2] as f32 - e0[2] as f32) * d2;
            if use_alpha {
                dot += (p[3] as f32 - e0[3] as f32) * d3;
            }
            (dot * inv_len).round().clamp(0.0, max_idx as f32) as i32
        } else {
            0
        };
        let lo = (est - 1).max(0) as usize;
        let hi = (est + 1).min(max_idx) as usize;
        let mut bi = lo as u8;
        let mut bd = u32::MAX;
        let (pr, pg, pb, pa) = (p[0] as i32, p[1] as i32, p[2] as i32, p[3] as i32);
        for j in lo..=hi {
            let dr = pr - pal[j][0];
            let dg = pg - pal[j][1];
            let db = pb - pal[j][2];
            let mut d = (dr * dr + dg * dg + db * db) as u32;
            if use_alpha {
                let da = pa - pal[j][3];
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
