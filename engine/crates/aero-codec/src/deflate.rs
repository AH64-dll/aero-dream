//! RFC 1951 DEFLATE compressor with hash chains, lazy matching, and dynamic Huffman blocks.
use crate::deflate_huff::{dist_code, flush_block, len_code};

const WIN_SIZE: usize = 32_768;
const WIN_MASK: usize = WIN_SIZE - 1;
const HASH_BITS: usize = 15;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const BLOCK_TOKENS: usize = 32_768;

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

/// Token: `0..=255` literal; bit 31 set = match `(len - 3) << 16 | (dist - 1)`.
#[derive(Clone, Copy)]
pub(crate) struct Token(pub(crate) u32);

impl Token {
    fn lit(b: u8) -> Self {
        Self(b as u32)
    }
    fn mat(len: u16, dist: u16) -> Self {
        Self(0x8000_0000 | (((len - 3) as u32) << 16) | ((dist - 1) as u32))
    }
}

pub(crate) struct BitWriter {
    pub(crate) out: Vec<u8>,
    bits: u64,
    nbits: u32,
}

impl BitWriter {
    fn new(cap: usize) -> Self {
        Self { out: Vec::with_capacity(cap), bits: 0, nbits: 0 }
    }
    #[inline]
    pub(crate) fn write_bits(&mut self, val: u32, count: u32) {
        self.bits |= (val as u64) << self.nbits;
        self.nbits += count;
        while self.nbits >= 8 {
            self.out.push(self.bits as u8);
            self.bits >>= 8;
            self.nbits -= 8;
        }
    }
    pub(crate) fn align_byte(&mut self) {
        if self.nbits > 0 {
            self.out.push(self.bits as u8);
            self.bits = 0;
            self.nbits = 0;
        }
    }
    fn finish(mut self) -> Vec<u8> {
        self.align_byte();
        self.out
    }
}

/// Compresses `input` into a raw RFC 1951 DEFLATE stream (`level` clamped to `0..=9`).
pub fn deflate_compress(input: &[u8], level: u32) -> Vec<u8> {
    let level = level.min(9);
    let mut bw = BitWriter::new(input.len() / 2 + 16);
    if level == 0 || input.is_empty() {
        write_stored_stream(&mut bw, input);
        return bw.finish();
    }
    let (max_chain, lazy) = match level {
        1 => (2, false),
        2 => (4, false),
        3 => (8, false),
        4 => (16, true),
        5 => (32, true),
        6 => (64, true),
        7 => (128, true),
        8 => (256, true),
        _ => (512, true),
    };
    let mut head = vec![u32::MAX; HASH_SIZE];
    let mut prev = vec![u32::MAX; WIN_SIZE];
    let mut tokens: Vec<Token> = Vec::with_capacity(BLOCK_TOKENS);
    let mut lit_freqs = [0u32; 286];
    let mut dist_freqs = [0u32; 30];
    let mut block_start = 0usize;
    let mut i = 0usize;
    let len = input.len();

    while i < len {
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        if i + MIN_MATCH <= len {
            let (ml, md) = find_match(input, i, &mut head, &mut prev, max_chain);
            best_len = ml;
            best_dist = md;
            if lazy && best_len >= MIN_MATCH && best_len < 64 && i + 1 + MIN_MATCH <= len {
                let (nl, nd) = find_match(input, i + 1, &mut head, &mut prev, max_chain / 2 + 1);
                if nl > best_len + 1 {
                    let b = input[i];
                    tokens.push(Token::lit(b));
                    lit_freqs[b as usize] += 1;
                    i += 1;
                    best_len = nl;
                    best_dist = nd;
                }
            }
        }
        if best_len >= MIN_MATCH {
            let lc = len_code(best_len);
            let dc = dist_code(best_dist);
            tokens.push(Token::mat(best_len as u16, best_dist as u16));
            lit_freqs[257 + lc] += 1;
            dist_freqs[dc] += 1;
            // Insert intermediate positions into hash chain for better future matches.
            let insert_end = (i + best_len).min(len.saturating_sub(MIN_MATCH - 1));
            let skip = if level >= 6 { best_len } else { best_len.min(8) };
            let mut k = if lazy && i > 0 { i + 2 } else { i + 1 };
            let lim = (i + skip).min(insert_end);
            while k < lim {
                insert_hash(input, k, &mut head, &mut prev);
                k += 1;
            }
            i += best_len;
        } else {
            let b = input[i];
            tokens.push(Token::lit(b));
            lit_freqs[b as usize] += 1;
            i += 1;
        }
        if tokens.len() >= BLOCK_TOKENS - 2 || i == len {
            let bfinal = i == len;
            flush_block(
                &mut bw,
                &input[block_start..i],
                &tokens,
                &lit_freqs,
                &dist_freqs,
                bfinal,
            );
            tokens.clear();
            lit_freqs.fill(0);
            dist_freqs.fill(0);
            block_start = i;
        }
    }
    bw.finish()
}

fn write_stored_stream(bw: &mut BitWriter, input: &[u8]) {
    if input.is_empty() {
        bw.write_bits(1, 1); // bfinal
        bw.write_bits(0, 2); // stored
        bw.align_byte();
        bw.out.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
        return;
    }
    let mut off = 0usize;
    while off < input.len() {
        let end = input.len().min(off + 65_535);
        let chunk = &input[off..end];
        let bfinal = end == input.len();
        bw.write_bits(if bfinal { 1 } else { 0 }, 1);
        bw.write_bits(0, 2);
        bw.align_byte();
        let n = chunk.len() as u16;
        bw.out.extend_from_slice(&n.to_le_bytes());
        bw.out.extend_from_slice(&(!n).to_le_bytes());
        bw.out.extend_from_slice(chunk);
        off = end;
    }
}

#[inline]
fn hash3(src: &[u8], pos: usize) -> usize {
    let v = (src[pos] as u32) | ((src[pos + 1] as u32) << 8) | ((src[pos + 2] as u32) << 16);
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

#[inline]
fn insert_hash(src: &[u8], pos: usize, head: &mut [u32], prev: &mut [u32]) {
    if pos + MIN_MATCH <= src.len() {
        let h = hash3(src, pos);
        prev[pos & WIN_MASK] = head[h];
        head[h] = pos as u32;
    }
}

fn find_match(
    src: &[u8],
    pos: usize,
    head: &mut [u32],
    prev: &mut [u32],
    max_chain: usize,
) -> (usize, usize) {
    let h = hash3(src, pos);
    let mut cur = head[h];
    prev[pos & WIN_MASK] = cur;
    head[h] = pos as u32;

    let max_len = MAX_MATCH.min(src.len() - pos);
    let mut best_len = MIN_MATCH - 1;
    let mut best_dist = 0usize;
    let mut steps = 0usize;
    let b0 = src[pos];
    let b1 = src[pos + 1];
    let b2 = src[pos + 2];

    while cur != u32::MAX && steps < max_chain {
        let mpos = cur as usize;
        if pos <= mpos {
            break;
        }
        let dist = pos - mpos;
        if dist > WIN_SIZE {
            break;
        }
        if src[mpos + best_len] == src[pos + best_len]
            && src[mpos] == b0
            && src[mpos + 1] == b1
            && src[mpos + 2] == b2
        {
            let mut mlen = 3usize;
            while mlen < max_len && src[mpos + mlen] == src[pos + mlen] {
                mlen += 1;
            }
            if mlen > best_len {
                best_len = mlen;
                best_dist = dist;
                if mlen == max_len {
                    break;
                }
            }
        }
        let next = prev[mpos & WIN_MASK];
        if next >= cur {
            break;
        }
        cur = next;
        steps += 1;
    }
    if best_len >= MIN_MATCH { (best_len, best_dist) } else { (0, 0) }
}

