//! JPEG bit reader, canonical Huffman tables, and integer 8x8 IDCT.
use crate::error::{CodecError, Result};

/// Standard JPEG zig-zag scan order mapping scan index -> 8x8 natural index.
pub(crate) const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Fast 8-bit primary lookup + fallback canonical Huffman table (max 16-bit codes).
#[derive(Clone)]
pub(crate) struct JpegHuff {
    fast: [u16; 256],
    codes: [u32; 17],
    max_code: [i32; 17],
    val_offset: [i32; 17],
    vals: Vec<u8>,
}

impl JpegHuff {
    pub fn build(counts: &[u8; 16], vals: &[u8]) -> Result<Self> {
        let total: usize = counts.iter().map(|&c| c as usize).sum();
        if total != vals.len() || total > 256 {
            return Err(CodecError::invalid("invalid JPEG Huffman table size"));
        }
        let mut h = Self {
            fast: [0xFFFF; 256],
            codes: [0; 17],
            max_code: [-1; 17],
            val_offset: [0; 17],
            vals: vals.to_vec(),
        };
        let mut code = 0u32;
        let mut k = 0usize;
        for bits in 1..=16 {
            h.codes[bits] = code;
            h.val_offset[bits] = k as i32 - code as i32;
            let cnt = counts[bits - 1] as usize;
            if cnt > 0 {
                if code + cnt as u32 > (1u32 << bits) {
                    return Err(CodecError::invalid("oversubscribed JPEG Huffman table"));
                }
                for j in 0..cnt {
                    let c = code + j as u32;
                    let sym = vals[k + j];
                    if bits <= 8 {
                        let shift = 8 - bits;
                        let start = (c << shift) as usize;
                        let end = start + (1usize << shift);
                        let entry = ((bits as u16) << 8) | sym as u16;
                        h.fast[start..end].fill(entry);
                    }
                }
                h.max_code[bits] = (code + cnt as u32 - 1) as i32;
                code += cnt as u32;
                k += cnt;
            }
            code <<= 1;
        }
        Ok(h)
    }
}

/// MSB-first JPEG entropy bit reader handling `0xFF 0x00` byte stuffing and restart markers.
pub(crate) struct JpegBits<'a> {
    pub src: &'a [u8],
    pub pos: usize,
    pub bits: u64,
    pub nbits: u32,
    hit_marker: bool,
}

impl<'a> JpegBits<'a> {
    pub fn new(src: &'a [u8], pos: usize) -> Self {
        Self { src, pos, bits: 0, nbits: 0, hit_marker: false }
    }

    pub fn fill(&mut self) {
        while self.nbits <= 56 {
            if self.hit_marker || self.pos >= self.src.len() {
                break;
            }
            let b = self.src[self.pos];
            if b == 0xFF {
                if self.pos + 1 >= self.src.len() {
                    self.hit_marker = true;
                    break;
                }
                let next = self.src[self.pos + 1];
                if next == 0x00 {
                    self.pos += 2;
                    self.bits = (self.bits << 8) | 0xFF;
                    self.nbits += 8;
                } else if next == 0xFF {
                    self.pos += 1;
                } else {
                    self.hit_marker = true;
                    break;
                }
            } else {
                self.pos += 1;
                self.bits = (self.bits << 8) | b as u64;
                self.nbits += 8;
            }
        }
    }

    pub fn decode(&mut self, h: &JpegHuff) -> Result<u8> {
        if self.nbits < 16 {
            self.fill();
        }
        if self.nbits >= 8 {
            let idx = ((self.bits >> (self.nbits - 8)) & 0xFF) as usize;
            let entry = h.fast[idx];
            if entry != 0xFFFF {
                let len = (entry >> 8) as u32;
                self.nbits -= len;
                return Ok((entry & 0xFF) as u8);
            }
        }
        let mut code = 0i32;
        for bits in 1..=16 {
            if self.nbits == 0 {
                self.fill();
                if self.nbits == 0 {
                    return Err(CodecError::eof("truncated JPEG Huffman code").at(self.pos));
                }
            }
            self.nbits -= 1;
            code = (code << 1) | (((self.bits >> self.nbits) & 1) as i32);
            if code <= h.max_code[bits] {
                let idx = (code + h.val_offset[bits]) as usize;
                return h.vals.get(idx).copied().ok_or_else(|| CodecError::invalid("JPEG huff idx"));
            }
        }
        Err(CodecError::invalid("invalid JPEG Huffman code").at(self.pos))
    }

    pub fn read_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        if self.nbits < n {
            self.fill();
            if self.nbits < n {
                return Err(CodecError::eof("truncated JPEG bitstream").at(self.pos));
            }
        }
        self.nbits -= n;
        Ok(((self.bits >> self.nbits) & ((1u64 << n) - 1)) as u32)
    }

    pub fn receive_extend(&mut self, s: u32) -> Result<i32> {
        if s == 0 {
            return Ok(0);
        }
        let v = self.read_bits(s)? as i32;
        if v < (1 << (s - 1)) { Ok(v - ((1 << s) - 1)) } else { Ok(v) }
    }

    /// Consumes byte padding and advances past an expected RSTm marker.
    pub fn consume_restart(&mut self) -> Result<()> {
        self.bits = 0;
        self.nbits = 0;
        self.hit_marker = false;
        while self.pos < self.src.len() && self.src[self.pos] != 0xFF {
            self.pos += 1;
        }
        while self.pos < self.src.len() && self.src[self.pos] == 0xFF {
            self.pos += 1;
        }
        if self.pos >= self.src.len() {
            return Ok(());
        }
        let m = self.src[self.pos];
        if (0xD0..=0xD7).contains(&m) {
            self.pos += 1;
            Ok(())
        } else {
            // Rewind so the marker loop handles EOI or next marker cleanly.
            self.pos = self.pos.saturating_sub(1);
            Ok(())
        }
    }

    /// Rewinds `pos` to the exact byte before the marker that ended the scan.
    pub fn finish_scan(&mut self) -> usize {
        let buffered_bytes = (self.nbits / 8) as usize;
        if self.hit_marker {
            self.pos
        } else {
            self.pos.saturating_sub(buffered_bytes)
        }
    }
}

/// Computes an accurate float->u8 8x8 inverse DCT for dequantized coefficients `coef`.
pub(crate) fn idct_8x8(coef: &[i16; 64], quant: &[u16; 64], out: &mut [u8; 64]) {
    let mut tmp = [0.0f32; 64];
    for i in 0..64 {
        tmp[i] = coef[i] as f32 * quant[i] as f32;
    }
    // Separable 1D IDCT using precomputed cosine constants (zero trig calls at runtime).
    const C: [[f32; 8]; 8] = [
        [0.35355338, 0.35355338, 0.35355338, 0.35355338, 0.35355338, 0.35355338, 0.35355338, 0.35355338],
        [0.49039263, 0.4157348, 0.27778512, 0.09754516, -0.09754516, -0.27778512, -0.4157348, -0.49039263],
        [0.46193975, 0.19134171, -0.19134171, -0.46193975, -0.46193975, -0.19134171, 0.19134171, 0.46193975],
        [0.4157348, -0.09754516, -0.49039263, -0.27778512, 0.27778512, 0.49039263, 0.09754516, -0.4157348],
        [0.35355338, -0.35355338, -0.35355338, 0.35355338, 0.35355338, -0.35355338, -0.35355338, 0.35355338],
        [0.27778512, -0.49039263, 0.09754516, 0.4157348, -0.4157348, -0.09754516, 0.49039263, -0.27778512],
        [0.19134171, -0.46193975, 0.46193975, -0.19134171, -0.19134171, 0.46193975, -0.46193975, 0.19134171],
        [0.09754516, -0.27778512, 0.4157348, -0.49039263, 0.49039263, -0.4157348, 0.27778512, -0.09754516],
    ];
    let mut mid = [0.0f32; 64];
    for r in 0..8 {
        let row = &tmp[r * 8..r * 8 + 8];
        if row[1] == 0.0 && row[2] == 0.0 && row[3] == 0.0 && row[4] == 0.0
            && row[5] == 0.0 && row[6] == 0.0 && row[7] == 0.0
        {
            let dc = row[0] * 0.35355338;
            mid[r * 8..r * 8 + 8].fill(dc);
            continue;
        }
        for x in 0..8 {
            mid[r * 8 + x] = row[0] * C[0][x]
                + row[1] * C[1][x]
                + row[2] * C[2][x]
                + row[3] * C[3][x]
                + row[4] * C[4][x]
                + row[5] * C[5][x]
                + row[6] * C[6][x]
                + row[7] * C[7][x];
        }
    }
    for x in 0..8 {
        let c0 = mid[x];
        let c1 = mid[8 + x];
        let c2 = mid[16 + x];
        let c3 = mid[24 + x];
        let c4 = mid[32 + x];
        let c5 = mid[40 + x];
        let c6 = mid[48 + x];
        let c7 = mid[56 + x];
        for y in 0..8 {
            let v = c0 * C[0][y]
                + c1 * C[1][y]
                + c2 * C[2][y]
                + c3 * C[3][y]
                + c4 * C[4][y]
                + c5 * C[5][y]
                + c6 * C[6][y]
                + c7 * C[7][y];
            let s = (v + 128.5).floor();
            out[y * 8 + x] = s.clamp(0.0, 255.0) as u8;
        }
    }
}
