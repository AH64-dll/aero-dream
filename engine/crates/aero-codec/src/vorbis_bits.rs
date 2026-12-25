//! Vorbis I LSB-first bit reader, Huffman codebook decoding, and fast IMDCT.
use crate::error::{CodecError, Result};
use aero_math::{cos, exp, exp2, sin, PI};

/// LSB-first packet bit reader for Vorbis I streams.
pub(crate) struct VorbisBits<'a> {
    src: &'a [u8],
    byte: usize,
    bit: u32,
}

impl<'a> VorbisBits<'a> {
    pub fn new(src: &'a [u8]) -> Self {
        Self { src, byte: 0, bit: 0 }
    }
    pub fn eof(&self) -> bool {
        self.byte >= self.src.len()
    }
    pub fn read_bit(&mut self) -> Result<u32> {
        if self.byte >= self.src.len() {
            return Err(CodecError::eof("unexpected end of Vorbis packet"));
        }
        let v = ((self.src[self.byte] >> self.bit) & 1) as u32;
        self.bit += 1;
        if self.bit == 8 {
            self.bit = 0;
            self.byte += 1;
        }
        Ok(v)
    }
    pub fn read_bits(&mut self, mut n: u32) -> Result<u32> {
        if n > 32 {
            return Err(CodecError::invalid("Vorbis read > 32 bits"));
        }
        let mut out = 0u32;
        let mut shift = 0u32;
        while n > 0 {
            if self.byte >= self.src.len() {
                return Err(CodecError::eof("unexpected end of Vorbis packet"));
            }
            let avail = 8 - self.bit;
            let take = n.min(avail);
            let mask = (1u32 << take) - 1;
            let chunk = ((self.src[self.byte] >> self.bit) as u32) & mask;
            out |= chunk << shift;
            self.bit += take;
            if self.bit == 8 {
                self.bit = 0;
                self.byte += 1;
            }
            shift += take;
            n -= take;
        }
        Ok(out)
    }
}

pub(crate) fn ilog(mut x: i32) -> u32 {
    let mut r = 0u32;
    while x > 0 {
        r += 1;
        x >>= 1;
    }
    r
}

pub(crate) fn float32_unpack(val: u32) -> f32 {
    let mant = (val & 0x1F_FFFF) as f64;
    let sign = (val & 0x8000_0000) != 0;
    let exp_v = ((val & 0x7FE0_0000) >> 21) as i32 - 788;
    let m = if sign { -mant } else { mant };
    (m * exp2(exp_v as f32) as f64) as f32
}

/// Binary Huffman decoding node: negative left/right stores `!(symbol)` leaf; `i32::MIN` = empty.
#[derive(Clone, Debug)]
pub(crate) struct HuffNode {
    pub left: i32,
    pub right: i32,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub(crate) struct Codebook {
    pub dims: usize,
    pub entries: usize,
    pub nodes: Vec<HuffNode>,
    pub single_sym: Option<u32>,
    pub multiplicands: Vec<f32>,
    pub lookup_type: u8,
    pub sequence_p: bool,
    pub min_val: f32,
    pub delta_val: f32,
    pub lookup_values: usize,
    pub val_table: Vec<f32>,
}

impl Codebook {
    pub fn decode_scalar(&self, br: &mut VorbisBits<'_>) -> Result<u32> {
        if let Some(sym) = self.single_sym {
            return Ok(sym);
        }
        let mut cur = 0usize;
        loop {
            let b = br.read_bit()?;
            let node = self.nodes.get(cur).ok_or_else(|| CodecError::invalid("bad Vorbis huff node"))?;
            let next = if b == 0 { node.left } else { node.right };
            if next == i32::MIN {
                return Err(CodecError::invalid("invalid Vorbis Huffman codeword"));
            }
            if next < 0 {
                return Ok((!next) as u32);
            }
            cur = next as usize;
        }
    }

    /// Reads one scalar codeword, returning `None` if EOF occurs mid-read.
    pub fn decode_scalar_opt(&self, br: &mut VorbisBits<'_>) -> Option<u32> {
        if let Some(sym) = self.single_sym {
            return Some(sym);
        }
        if br.eof() {
            return None;
        }
        let mut cur = 0usize;
        loop {
            let b = br.read_bit().ok()?;
            let node = self.nodes.get(cur)?;
            let next = if b == 0 { node.left } else { node.right };
            if next == i32::MIN {
                return None;
            }
            if next < 0 {
                return Some((!next) as u32);
            }
            cur = next as usize;
        }
    }

    pub fn entry_vec(&self, entry: usize, out: &mut [f32]) {
        let base = entry * self.dims;
        out[..self.dims].copy_from_slice(&self.val_table[base..base + self.dims]);
    }
}

pub(crate) fn build_huff_tree(lengths: &[u8]) -> Result<(Vec<HuffNode>, Option<u32>)> {
    let mut active_count = 0usize;
    let mut last_sym = 0u32;
    for (sym, &l) in lengths.iter().enumerate() {
        if l > 0 {
            active_count += 1;
            last_sym = sym as u32;
        }
    }
    if active_count == 0 {
        return Ok((Vec::new(), Some(0)));
    }
    if active_count == 1 {
        return Ok((Vec::new(), Some(last_sym)));
    }
    build_tree_exact(lengths)
}

fn build_tree_exact(lengths: &[u8]) -> Result<(Vec<HuffNode>, Option<u32>)> {
    let mut nodes = vec![HuffNode { left: i32::MIN, right: i32::MIN }];
    for (sym, &len) in lengths.iter().enumerate() {
        if len == 0 {
            continue;
        }
        if len > 32 {
            return Err(CodecError::invalid("Vorbis codeword length > 32"));
        }
        if !insert_leaf(&mut nodes, 0, len, !(sym as i32)) {
            return Err(CodecError::invalid("oversubscribed Vorbis Huffman tree"));
        }
    }
    Ok((nodes, None))
}

fn insert_leaf(nodes: &mut Vec<HuffNode>, idx: usize, depth: u8, leaf: i32) -> bool {
    if depth == 1 {
        if nodes[idx].left == i32::MIN {
            nodes[idx].left = leaf;
            return true;
        }
        if nodes[idx].right == i32::MIN {
            nodes[idx].right = leaf;
            return true;
        }
        return false;
    }
    // Try left branch first.
    if nodes[idx].left == i32::MIN {
        let child = nodes.len();
        nodes.push(HuffNode { left: i32::MIN, right: i32::MIN });
        nodes[idx].left = child as i32;
        return insert_leaf(nodes, child, depth - 1, leaf);
    }
    if nodes[idx].left >= 0 {
        let child = nodes[idx].left as usize;
        if insert_leaf(nodes, child, depth - 1, leaf) {
            return true;
        }
    }
    // Then right branch.
    if nodes[idx].right == i32::MIN {
        let child = nodes.len();
        nodes.push(HuffNode { left: i32::MIN, right: i32::MIN });
        nodes[idx].right = child as i32;
        return insert_leaf(nodes, child, depth - 1, leaf);
    }
    if nodes[idx].right >= 0 {
        let child = nodes[idx].right as usize;
        return insert_leaf(nodes, child, depth - 1, leaf);
    }
    false
}

/// Vorbis I inverse dB lookup table (256 entries matching spec Section 9.2.6).
pub(crate) fn floor1_db(idx: usize) -> f32 {
    // Spec formula: exp((idx - 255) * 0.11512925) * 1.0 = 10^((idx - 255) * 0.05) -> 0 dB at 255.
    // Exact Vorbis I uses 0.11512925f32 * (idx - 255) with 140 dB dynamic range.
    const K: f32 = 0.115_129_25;
    // Wait: spec table has index 255 = 1.0, index 0 = 1.0649863e-7 (step ~0.55 dB).
    let step = -139.5f32 / 255.0;
    let db = (255 - idx.min(255)) as f32 * step;
    exp(db * K)
}

/// Precomputed twiddle tables for fast power-of-2 Vorbis IMDCT (`O(N log N)`).
#[derive(Clone)]
pub(crate) struct Imdct {
    pub n: usize,
    pub window: Vec<f32>,
    trig_a: Vec<f32>,
    trig_b: Vec<f32>,
    bit_rev: Vec<usize>,
    fft_cos: Vec<f32>,
    fft_sin: Vec<f32>,
}

impl Imdct {
    pub fn new(n: usize) -> Self {
        let half = n / 2;
        let q = n / 4;
        let mut window = Vec::with_capacity(half);
        for i in 0..half {
            let x = (i as f32 + 0.5) / half as f32 * (PI * 0.5);
            let s = sin(x);
            window.push(sin(PI * 0.5 * s * s));
        }
        // Precompute exact Type-IV DCT via N/4-point complex FFT.
        let mut trig_a = Vec::with_capacity(half);
        let mut trig_b = Vec::with_capacity(half);
        for k in 0..q {
            let ang = 2.0 * PI * (k as f32 + 0.125) / n as f32;
            trig_a.push(cos(ang));
            trig_b.push(sin(ang));
        }
        let mut bits = 0u32;
        let mut tmp = q;
        while tmp > 1 {
            bits += 1;
            tmp >>= 1;
        }
        let mut bit_rev = vec![0usize; q];
        for (i, slot) in bit_rev.iter_mut().enumerate() {
            let mut v = i;
            let mut r = 0usize;
            for _ in 0..bits {
                r = (r << 1) | (v & 1);
                v >>= 1;
            }
            *slot = r;
        }
        let mut fft_cos = Vec::with_capacity(q / 2);
        let mut fft_sin = Vec::with_capacity(q / 2);
        for k in 0..q / 2 {
            let ang = -2.0 * PI * k as f32 / q as f32;
            fft_cos.push(cos(ang));
            fft_sin.push(sin(ang));
        }
        Self { n, window, trig_a, trig_b, bit_rev, fft_cos, fft_sin }
    }

    /// Computes exact Vorbis IMDCT of `half = n/2` spectral values into `n` time samples.
    pub fn transform(&self, spec: &[f32], out: &mut [f32]) {
        let n = self.n;
        let half = n / 2;
        let q = n / 4;
        // Pack into N/4 complex buffer with pre-twiddle exp(-i * 2*pi*(k + 1/8) / N).
        let mut re = vec![0.0f32; q];
        let mut im = vec![0.0f32; q];
        for k in 0..q {
            let yr = spec[2 * k];
            let yi = spec[half - 1 - 2 * k];
            let a = self.trig_a[k];
            let b = -self.trig_b[k];
            let tr = yr * a - yi * b;
            let ti = yi * a + yr * b;
            let j = self.bit_rev[k];
            re[j] = tr;
            im[j] = ti;
        }
        // Radix-2 iterative forward FFT (DIT).
        let mut len = 2usize;
        while len <= q {
            let step = q / len;
            let half_l = len / 2;
            let mut base = 0usize;
            while base < q {
                for k in 0..half_l {
                    let wr = self.fft_cos[k * step];
                    let wi = self.fft_sin[k * step];
                    let i0 = base + k;
                    let i1 = i0 + half_l;
                    let xr = re[i1] * wr - im[i1] * wi;
                    let xi = re[i1] * wi + im[i1] * wr;
                    re[i1] = re[i0] - xr;
                    im[i1] = im[i0] - xi;
                    re[i0] += xr;
                    im[i0] += xi;
                }
                base += len;
            }
            len <<= 1;
        }
        // Post-twiddle by exp(-i * 2*pi*(k + 1/8) / N) -> DCT-IV of length N/2.
        let mut d = vec![0.0f32; half];
        for k in 0..q {
            let a = self.trig_a[k];
            let b = -self.trig_b[k];
            let zr = re[k] * a - im[k] * b;
            let zi = im[k] * a + re[k] * b;
            d[2 * k] = zr;
            d[half - 1 - 2 * k] = -zi;
        }
        // Unfold DCT-IV into full N-sample Vorbis IMDCT output.
        for t in 0..q {
            out[3 * q + t] = -d[t];
            out[3 * q - 1 - t] = -d[t];
        }
        for t in q..half {
            out[t - q] = d[t];
            out[3 * q - 1 - t] = -d[t];
        }
    }
}

/// Slow reference IMDCT for unit tests (`O(N^2)`).
#[cfg(test)]
pub(crate) fn imdct_ref(spec: &[f32], out: &mut [f32]) {
    let n = out.len();
    let half = n / 2;
    let factor = PI / (2.0 * n as f32);
    for (m, dst) in out.iter_mut().enumerate() {
        let mut sum = 0.0f32;
        let mf = (2 * m + 1 + half) as f32;
        for (k, &xk) in spec.iter().enumerate() {
            sum += xk * cos(factor * mf * (2 * k + 1) as f32);
        }
        *dst = sum;
    }
}
