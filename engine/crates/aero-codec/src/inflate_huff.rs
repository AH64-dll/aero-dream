//! Fast RFC 1951 DEFLATE decoder using a 64-bit bit buffer and two-level Huffman tables.
use crate::error::{CodecError, Result};

pub(crate) const PRIMARY_BITS: u32 = 10;
pub(crate) const PRIMARY_SIZE: usize = 1 << PRIMARY_BITS;
pub(crate) const PRIMARY_MASK: u64 = (PRIMARY_SIZE - 1) as u64;
pub(crate) const SUB_FLAG: u32 = 1 << 20;

pub(crate) const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
pub(crate) const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
pub(crate) const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
pub(crate) const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
pub(crate) const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

#[derive(Clone)]
pub(crate) struct HuffTable {
    pub(crate) primary: [u32; PRIMARY_SIZE],
    sub: Vec<u32>,
}

impl HuffTable {
    pub(crate) fn build(lengths: &[u8], allow_single: bool) -> Result<Self> {
        let mut counts = [0u32; 16];
        let mut max_len = 0usize;
        for &len in lengths {
            if len > 15 {
                return Err(CodecError::invalid("huffman code length > 15"));
            }
            if len > 0 {
                counts[len as usize] += 1;
                if len as usize > max_len {
                    max_len = len as usize;
                }
            }
        }
        let mut table = Self { primary: [0; PRIMARY_SIZE], sub: Vec::new() };
        if max_len == 0 {
            if allow_single {
                return Ok(table);
            }
            return Err(CodecError::invalid("empty huffman tree"));
        }
        // Check for oversubscribed/incomplete code sets.
        let mut left = 1i64;
        for bits in 1..=max_len {
            left <<= 1;
            left -= counts[bits] as i64;
            if left < 0 {
                return Err(CodecError::invalid("oversubscribed huffman tree"));
            }
        }
        if left > 0 && !(allow_single && max_len == 1 && counts[1] == 1) {
            // Allow single-symbol lit/dist trees as seen in real encoders.
            let total: u32 = counts[1..=max_len].iter().sum();
            if !(allow_single && total == 1) {
                return Err(CodecError::invalid("incomplete huffman tree"));
            }
        }
        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..=15 {
            code = (code + counts[bits - 1]) << 1;
            next_code[bits] = code;
        }
        // Track subtables per primary prefix.
        let mut sub_bits_for = [0u8; PRIMARY_SIZE];
        let mut codes = vec![0u32; lengths.len()];
        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let c = next_code[len as usize];
            next_code[len as usize] += 1;
            let rev = reverse_bits(c, len as u32);
            codes[sym] = rev;
            if len as u32 > PRIMARY_BITS {
                let p = (rev as usize) & (PRIMARY_SIZE - 1);
                let extra = len - PRIMARY_BITS as u8;
                if extra > sub_bits_for[p] {
                    sub_bits_for[p] = extra;
                }
            }
        }
        for p in 0..PRIMARY_SIZE {
            let sb = sub_bits_for[p];
            if sb > 0 {
                let base = table.sub.len() as u32;
                table.sub.resize(table.sub.len() + (1usize << sb), 0);
                table.primary[p] = SUB_FLAG | (base & 0xFFFF) | ((sb as u32) << 16);
            }
        }
        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let rev = codes[sym] as usize;
            let entry = (sym as u32) | ((len as u32) << 16);
            if len as u32 <= PRIMARY_BITS {
                let step = 1usize << len;
                let mut idx = rev;
                while idx < PRIMARY_SIZE {
                    table.primary[idx] = entry;
                    idx += step;
                }
            } else {
                let p = rev & (PRIMARY_SIZE - 1);
                let pentry = table.primary[p];
                let base = (pentry & 0xFFFF) as usize;
                let sb = ((pentry >> 16) & 0xF) as usize;
                let sub_len = len as usize - PRIMARY_BITS as usize;
                let sub_size = 1usize << sb;
                let step = 1usize << sub_len;
                let mut idx = rev >> PRIMARY_BITS;
                while idx < sub_size {
                    table.sub[base + idx] = entry;
                    idx += step;
                }
            }
        }
        Ok(table)
    }

    #[inline]
    pub(crate) fn decode(&self, br: &mut BitReader<'_>) -> Result<u32> {
        br.refill();
        let entry = self.primary[(br.bits & PRIMARY_MASK) as usize];
        if entry == 0 {
            return Err(CodecError::invalid("invalid huffman code").at(br.pos));
        }
        if (entry & SUB_FLAG) == 0 {
            let len = (entry >> 16) & 0xF;
            if br.nbits < len {
                return Err(CodecError::eof("truncated huffman code").at(br.pos));
            }
            br.consume(len);
            Ok(entry & 0xFFFF)
        } else {
            let base = (entry & 0xFFFF) as usize;
            let sb = (entry >> 16) & 0xF;
            let sub_idx = ((br.bits >> PRIMARY_BITS) & ((1u64 << sb) - 1)) as usize;
            let se = *self.sub.get(base + sub_idx).unwrap_or(&0);
            if se == 0 {
                return Err(CodecError::invalid("invalid subtable huffman code").at(br.pos));
            }
            let len = (se >> 16) & 0xF;
            if br.nbits < len {
                return Err(CodecError::eof("truncated huffman code").at(br.pos));
            }
            br.consume(len);
            Ok(se & 0xFFFF)
        }
    }
}

#[inline]
fn reverse_bits(mut v: u32, len: u32) -> u32 {
    let mut r = 0u32;
    for _ in 0..len {
        r = (r << 1) | (v & 1);
        v >>= 1;
    }
    r
}

pub(crate) struct BitReader<'a> {
    pub(crate) src: &'a [u8],
    pub(crate) pos: usize,
    pub(crate) bits: u64,
    pub(crate) nbits: u32,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(src: &'a [u8]) -> Self {
        Self { src, pos: 0, bits: 0, nbits: 0 }
    }

    #[inline]
    pub(crate) fn refill(&mut self) {
        if self.pos + 8 <= self.src.len() && self.nbits <= 56 {
            let p = self.pos;
            let word = u64::from_le_bytes([
                self.src[p], self.src[p + 1], self.src[p + 2], self.src[p + 3],
                self.src[p + 4], self.src[p + 5], self.src[p + 6], self.src[p + 7],
            ]);
            self.bits |= word << self.nbits;
            let adv = ((63 - self.nbits) >> 3) as usize;
            self.pos += adv;
            self.nbits += (adv as u32) * 8;
            self.bits &= (1u64 << self.nbits) - 1;
        } else {
            while self.nbits <= 56 && self.pos < self.src.len() {
                self.bits |= (self.src[self.pos] as u64) << self.nbits;
                self.pos += 1;
                self.nbits += 8;
            }
        }
    }

    #[inline]
    pub(crate) fn consume(&mut self, n: u32) {
        self.bits >>= n;
        self.nbits -= n;
    }

    #[inline]
    pub(crate) fn read_bits(&mut self, n: u32) -> Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        if self.nbits < n {
            self.refill();
            if self.nbits < n {
                return Err(CodecError::eof("unexpected end of deflate bitstream").at(self.pos));
            }
        }
        let val = (self.bits & ((1u64 << n) - 1)) as u32;
        self.consume(n);
        Ok(val)
    }

    pub(crate) fn align_byte(&mut self) {
        let drop = self.nbits & 7;
        if drop > 0 {
            self.consume(drop);
        }
    }

    pub(crate) fn read_byte_aligned(&mut self) -> Result<u8> {
        if self.nbits >= 8 {
            let b = (self.bits & 0xFF) as u8;
            self.consume(8);
            Ok(b)
        } else if self.pos < self.src.len() {
            let b = self.src[self.pos];
            self.pos += 1;
            Ok(b)
        } else {
            Err(CodecError::eof("unexpected EOF in stored block").at(self.pos))
        }
    }

    pub(crate) fn bytes_consumed(&self) -> usize {
        self.pos - ((self.nbits / 8) as usize)
    }
}

