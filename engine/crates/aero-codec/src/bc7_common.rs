//! Shared BC7 bitstream helpers, quantization, PCA axis fitting, and SIMD projection search.
use aero_math::F32x8;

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
        let scale = ((1u32 << (bits + 1)) - 1) as f32 / (255.0 * 2.0);
        (c * scale - p as f32 * 0.5 + 0.5).clamp(0.0, max_q as f32) as u8
    } else {
        (c * (max_q as f32 / 255.0) + 0.5).clamp(0.0, max_q as f32) as u8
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
    let mut m = if sub == 1 { mask } else { !mask };
    while m != 0 {
        let i = m.trailing_zeros() as usize;
        m &= m - 1;
        let p = blk[i];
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

/// SoA representation of a 4x4 RGBA block as pairs of `F32x8` lanes (`0..8`, `8..16`).
#[derive(Clone, Copy)]
pub(crate) struct BlockSimd {
    pub r: [F32x8; 2],
    pub g: [F32x8; 2],
    pub b: [F32x8; 2],
    pub a: [F32x8; 2],
}

impl BlockSimd {
    #[inline]
    pub(crate) fn from_blk(blk: &[[u8; 4]; 16]) -> Self {
        let mut r = [[0.0f32; 8]; 2];
        let mut g = [[0.0f32; 8]; 2];
        let mut b = [[0.0f32; 8]; 2];
        let mut a = [[0.0f32; 8]; 2];
        for i in 0..8 {
            r[0][i] = blk[i][0] as f32;
            g[0][i] = blk[i][1] as f32;
            b[0][i] = blk[i][2] as f32;
            a[0][i] = blk[i][3] as f32;
            r[1][i] = blk[i + 8][0] as f32;
            g[1][i] = blk[i + 8][1] as f32;
            b[1][i] = blk[i + 8][2] as f32;
            a[1][i] = blk[i + 8][3] as f32;
        }
        Self {
            r: [F32x8::new(r[0]), F32x8::new(r[1])],
            g: [F32x8::new(g[0]), F32x8::new(g[1])],
            b: [F32x8::new(b[0]), F32x8::new(b[1])],
            a: [F32x8::new(a[0]), F32x8::new(a[1])],
        }
    }

    #[inline]
    pub(crate) fn rotate(mut self, rot: u8) -> Self {
        match rot {
            1 => std::mem::swap(&mut self.r, &mut self.a),
            2 => std::mem::swap(&mut self.g, &mut self.a),
            3 => std::mem::swap(&mut self.b, &mut self.a),
            _ => {}
        }
        self
    }

    /// Principal endpoints via 3-iteration covariance PCA over the full 4x4 block.
    #[inline]
    pub(crate) fn pca_full(&self, use_alpha: bool) -> ([f32; 4], [f32; 4]) {
        let mr = (self.r[0] + self.r[1]).sum() * (1.0 / 16.0);
        let mg = (self.g[0] + self.g[1]).sum() * (1.0 / 16.0);
        let mb = (self.b[0] + self.b[1]).sum() * (1.0 / 16.0);
        let ma = if use_alpha { (self.a[0] + self.a[1]).sum() * (1.0 / 16.0) } else { 0.0 };
        let (v_mr, v_mg, v_mb, v_ma) = (F32x8::splat(mr), F32x8::splat(mg), F32x8::splat(mb), F32x8::splat(ma));
        let (dr0, dr1) = (self.r[0] - v_mr, self.r[1] - v_mr);
        let (dg0, dg1) = (self.g[0] - v_mg, self.g[1] - v_mg);
        let (db0, db1) = (self.b[0] - v_mb, self.b[1] - v_mb);
        let c00 = (dr0 * dr0 + dr1 * dr1).sum();
        let c01 = (dr0 * dg0 + dr1 * dg1).sum();
        let c02 = (dr0 * db0 + dr1 * db1).sum();
        let c11 = (dg0 * dg0 + dg1 * dg1).sum();
        let c12 = (dg0 * db0 + dg1 * db1).sum();
        let c22 = (db0 * db0 + db1 * db1).sum();
        let (c03, c13, c23, c33) = if use_alpha {
            let (da0, da1) = (self.a[0] - v_ma, self.a[1] - v_ma);
            (
                (dr0 * da0 + dr1 * da1).sum(),
                (dg0 * da0 + dg1 * da1).sum(),
                (db0 * da0 + db1 * da1).sum(),
                (da0 * da0 + da1 * da1).sum(),
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let max_var = c00.max(c11).max(c22).max(c33);
        if max_var <= 0.0 {
            let avg = [mr, mg, mb, ma];
            return (avg, avg);
        }
        let mut dir = if use_alpha && c33 == max_var {
            [c03, c13, c23, c33]
        } else if c11 >= c00 && c11 >= c22 {
            [c01, c11, c12, c13]
        } else if c22 >= c00 {
            [c02, c12, c22, c23]
        } else {
            [c00, c01, c02, c03]
        };
        for _ in 0..3 {
            let n0 = c00 * dir[0] + c01 * dir[1] + c02 * dir[2] + c03 * dir[3];
            let n1 = c01 * dir[0] + c11 * dir[1] + c12 * dir[2] + c13 * dir[3];
            let n2 = c02 * dir[0] + c12 * dir[1] + c22 * dir[2] + c23 * dir[3];
            let n3 = if use_alpha { c03 * dir[0] + c13 * dir[1] + c23 * dir[2] + c33 * dir[3] } else { 0.0 };
            let mx = n0.abs().max(n1.abs()).max(n2.abs()).max(n3.abs());
            if mx < 1e-4 {
                break;
            }
            let inv = 1.0 / mx;
            dir = [n0 * inv, n1 * inv, n2 * inv, n3 * inv];
        }
        let (dx, dy, dz, dw) = (F32x8::splat(dir[0]), F32x8::splat(dir[1]), F32x8::splat(dir[2]), F32x8::splat(dir[3]));
        let mut t0 = dr0 * dx + dg0 * dy + db0 * dz;
        let mut t1 = dr1 * dx + dg1 * dy + db1 * dz;
        if use_alpha {
            t0 += (self.a[0] - v_ma) * dw;
            t1 += (self.a[1] - v_ma) * dw;
        }
        let ta0 = t0.to_array();
        let ta1 = t1.to_array();
        let (mut mn_t, mut mx_t) = (ta0[0], ta0[0]);
        for i in 1..8 {
            mn_t = mn_t.min(ta0[i]);
            mx_t = mx_t.max(ta0[i]);
        }
        for i in 0..8 {
            mn_t = mn_t.min(ta1[i]);
            mx_t = mx_t.max(ta1[i]);
        }
        let norm_sq = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2] + if use_alpha { dir[3] * dir[3] } else { 0.0 };
        if norm_sq <= 1e-8 {
            return ([mr, mg, mb, ma], [mr, mg, mb, ma]);
        }
        let (s0, s1) = (mn_t / norm_sq, mx_t / norm_sq);
        (
            [
                (mr + dir[0] * s0).clamp(0.0, 255.0),
                (mg + dir[1] * s0).clamp(0.0, 255.0),
                (mb + dir[2] * s0).clamp(0.0, 255.0),
                if use_alpha { (ma + dir[3] * s0).clamp(0.0, 255.0) } else { 255.0 },
            ],
            [
                (mr + dir[0] * s1).clamp(0.0, 255.0),
                (mg + dir[1] * s1).clamp(0.0, 255.0),
                (mb + dir[2] * s1).clamp(0.0, 255.0),
                if use_alpha { (ma + dir[3] * s1).clamp(0.0, 255.0) } else { 255.0 },
            ],
        )
    }

    /// Vectorized index projection + squared-error sum over all 16 pixels for modes 5 & 6.
    #[inline]
    pub(crate) fn fit_full(&self, e0: [u8; 4], e1: [u8; 4], max_idx: u8, use_alpha: bool) -> ([u8; 16], u64) {
        let m_max = F32x8::splat(max_idx as f32);
        let (zero, half) = (F32x8::splat(0.0), F32x8::splat(0.5));
        let (e0r, e0g, e0b, e0a) = (e0[0] as f32, e0[1] as f32, e0[2] as f32, e0[3] as f32);
        let (dr, dg, db) = (e1[0] as f32 - e0r, e1[1] as f32 - e0g, e1[2] as f32 - e0b);
        let da = if use_alpha { e1[3] as f32 - e0a } else { 0.0 };
        let len_sq = dr * dr + dg * dg + db * db + da * da;
        let mut idxs = [0u8; 16];
        let (v0r, v0g, v0b, v0a) = (F32x8::splat(e0r), F32x8::splat(e0g), F32x8::splat(e0b), F32x8::splat(e0a));
        if len_sq <= 1e-4 {
            let mut e = zero;
            for h in 0..2 {
                let er = self.r[h] - v0r;
                let eg = self.g[h] - v0g;
                let eb = self.b[h] - v0b;
                let mut sq = er * er + eg * eg + eb * eb;
                if use_alpha {
                    let ea = self.a[h] - v0a;
                    sq += ea * ea;
                }
                e += sq;
            }
            return (idxs, e.sum() as u64);
        }
        let inv_len = F32x8::splat(max_idx as f32 / len_sq);
        let v_inv_max = F32x8::splat(1.0 / max_idx as f32);
        let (vdr, vdg, vdb, vda) = (F32x8::splat(dr), F32x8::splat(dg), F32x8::splat(db), F32x8::splat(da));
        let mut err_vec = zero;
        for h in 0..2 {
            let mut dot = (self.r[h] - v0r) * vdr + (self.g[h] - v0g) * vdg + (self.b[h] - v0b) * vdb;
            if use_alpha {
                dot += (self.a[h] - v0a) * vda;
            }
            let qa = (dot * inv_len + half).max(zero).min(m_max).to_array();
            let mut rf = [0.0f32; 8];
            for k in 0..8 {
                let idx = qa[k] as u8;
                idxs[h * 8 + k] = idx;
                rf[k] = idx as f32;
            }
            let t = F32x8::new(rf) * v_inv_max;
            let er = (v0r + vdr * t) - self.r[h];
            let eg = (v0g + vdg * t) - self.g[h];
            let eb = (v0b + vdb * t) - self.b[h];
            let mut sq = er * er + eg * eg + eb * eb;
            if use_alpha {
                let ea = (v0a + vda * t) - self.a[h];
                sq += ea * ea;
            }
            err_vec += sq;
        }
        (idxs, err_vec.sum() as u64)
    }

    /// Vectorized Mode-1 subset index projection & squared error via `F32x8`.
    #[inline]
    pub(crate) fn fit_masked(
        &self,
        e0: [u8; 4],
        e1: [u8; 4],
        max_idx: u8,
        mask: u16,
        sub: u16,
    ) -> ([u8; 16], u64) {
        let mut idxs = [0u8; 16];
        let (e0r, e0g, e0b) = (e0[0] as f32, e0[1] as f32, e0[2] as f32);
        let (dr, dg, db) = (e1[0] as f32 - e0r, e1[1] as f32 - e0g, e1[2] as f32 - e0b);
        let len_sq = dr * dr + dg * dg + db * db;
        let sel = if sub == 1 { mask } else { !mask };
        let (mut m0, mut m1) = ([0.0f32; 8], [0.0f32; 8]);
        for k in 0..8 {
            m0[k] = if ((sel >> k) & 1) != 0 { 1.0 } else { 0.0 };
            m1[k] = if ((sel >> (k + 8)) & 1) != 0 { 1.0 } else { 0.0 };
        }
        let masks = [F32x8::new(m0), F32x8::new(m1)];
        let (v0r, v0g, v0b) = (F32x8::splat(e0r), F32x8::splat(e0g), F32x8::splat(e0b));
        if len_sq <= 1e-4 {
            let mut e = F32x8::splat(0.0);
            for h in 0..2 {
                let er = self.r[h] - v0r;
                let eg = self.g[h] - v0g;
                let eb = self.b[h] - v0b;
                e += (er * er + eg * eg + eb * eb) * masks[h];
            }
            return (idxs, e.sum() as u64);
        }
        let (vdr, vdg, vdb) = (F32x8::splat(dr), F32x8::splat(dg), F32x8::splat(db));
        let inv_len = F32x8::splat(max_idx as f32 / len_sq);
        let v_inv_max = F32x8::splat(1.0 / max_idx as f32);
        let (zero, half, m_max) = (F32x8::splat(0.0), F32x8::splat(0.5), F32x8::splat(max_idx as f32));
        let mut err_vec = zero;
        for h in 0..2 {
            let dot = (self.r[h] - v0r) * vdr + (self.g[h] - v0g) * vdg + (self.b[h] - v0b) * vdb;
            let qa = (dot * inv_len + half).max(zero).min(m_max).to_array();
            let mut rf = [0.0f32; 8];
            for k in 0..8 {
                let idx = qa[k] as u8;
                idxs[h * 8 + k] = idx;
                rf[k] = idx as f32;
            }
            let t = F32x8::new(rf) * v_inv_max;
            let er = (v0r + vdr * t) - self.r[h];
            let eg = (v0g + vdg * t) - self.g[h];
            let eb = (v0b + vdb * t) - self.b[h];
            err_vec += (er * er + eg * eg + eb * eb) * masks[h];
        }
        (idxs, err_vec.sum() as u64)
    }

    /// Vectorized Mode-1 subset PCA via masked `F32x8` covariance (restores full quality on noise).
    #[inline]
    pub(crate) fn pca_masked(&self, mask: u16, sub: u16) -> ([f32; 4], [f32; 4]) {
        let sel = if sub == 1 { mask } else { !mask };
        let (mut m0, mut m1) = ([0.0f32; 8], [0.0f32; 8]);
        for k in 0..8 {
            m0[k] = if ((sel >> k) & 1) != 0 { 1.0 } else { 0.0 };
            m1[k] = if ((sel >> (k + 8)) & 1) != 0 { 1.0 } else { 0.0 };
        }
        let masks = [F32x8::new(m0), F32x8::new(m1)];
        let cnt = (masks[0] + masks[1]).sum();
        if cnt <= 0.0 {
            return ([0.0; 4], [0.0; 4]);
        }
        let inv = 1.0 / cnt;
        let mr = (self.r[0] * masks[0] + self.r[1] * masks[1]).sum() * inv;
        let mg = (self.g[0] * masks[0] + self.g[1] * masks[1]).sum() * inv;
        let mb = (self.b[0] * masks[0] + self.b[1] * masks[1]).sum() * inv;
        let (v_mr, v_mg, v_mb) = (F32x8::splat(mr), F32x8::splat(mg), F32x8::splat(mb));
        let dr0 = (self.r[0] - v_mr) * masks[0];
        let dr1 = (self.r[1] - v_mr) * masks[1];
        let dg0 = (self.g[0] - v_mg) * masks[0];
        let dg1 = (self.g[1] - v_mg) * masks[1];
        let db0 = (self.b[0] - v_mb) * masks[0];
        let db1 = (self.b[1] - v_mb) * masks[1];
        let c00 = (dr0 * dr0 + dr1 * dr1).sum();
        let c01 = (dr0 * dg0 + dr1 * dg1).sum();
        let c02 = (dr0 * db0 + dr1 * db1).sum();
        let c11 = (dg0 * dg0 + dg1 * dg1).sum();
        let c12 = (dg0 * db0 + dg1 * db1).sum();
        let c22 = (db0 * db0 + db1 * db1).sum();
        let max_var = c00.max(c11).max(c22);
        if max_var <= 0.0 {
            return ([mr, mg, mb, 255.0], [mr, mg, mb, 255.0]);
        }
        let mut dir = if c11 >= c00 && c11 >= c22 {
            [c01, c11, c12]
        } else if c22 >= c00 {
            [c02, c12, c22]
        } else {
            [c00, c01, c02]
        };
        for _ in 0..2 {
            let n0 = c00 * dir[0] + c01 * dir[1] + c02 * dir[2];
            let n1 = c01 * dir[0] + c11 * dir[1] + c12 * dir[2];
            let n2 = c02 * dir[0] + c12 * dir[1] + c22 * dir[2];
            let mx = n0.abs().max(n1.abs()).max(n2.abs());
            if mx < 1e-4 {
                break;
            }
            let k = 1.0 / mx;
            dir = [n0 * k, n1 * k, n2 * k];
        }
        let (dx, dy, dz) = (F32x8::splat(dir[0]), F32x8::splat(dir[1]), F32x8::splat(dir[2]));
        let ta0 = (dr0 * dx + dg0 * dy + db0 * dz).to_array();
        let ta1 = (dr1 * dx + dg1 * dy + db1 * dz).to_array();
        let (mut mn_t, mut mx_t) = (0.0f32, 0.0f32);
        for i in 0..8 {
            if ((sel >> i) & 1) != 0 {
                mn_t = mn_t.min(ta0[i]);
                mx_t = mx_t.max(ta0[i]);
            }
            if ((sel >> (i + 8)) & 1) != 0 {
                mn_t = mn_t.min(ta1[i]);
                mx_t = mx_t.max(ta1[i]);
            }
        }
        let norm_sq = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
        if norm_sq <= 1e-8 {
            return ([mr, mg, mb, 255.0], [mr, mg, mb, 255.0]);
        }
        let (s0, s1) = (mn_t / norm_sq, mx_t / norm_sq);
        (
            [
                (mr + dir[0] * s0).clamp(0.0, 255.0),
                (mg + dir[1] * s0).clamp(0.0, 255.0),
                (mb + dir[2] * s0).clamp(0.0, 255.0),
                255.0,
            ],
            [
                (mr + dir[0] * s1).clamp(0.0, 255.0),
                (mg + dir[1] * s1).clamp(0.0, 255.0),
                (mb + dir[2] * s1).clamp(0.0, 255.0),
                255.0,
            ],
        )
    }
}
