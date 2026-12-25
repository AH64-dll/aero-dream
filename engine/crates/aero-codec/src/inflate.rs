//! Fast RFC 1951 DEFLATE stream decoder using two-level Huffman tables.
use crate::error::{CodecError, Result};
use crate::inflate_huff::*;

fn fixed_tables() -> (HuffTable, HuffTable) {
    let mut ll = [0u8; 288];
    for len in &mut ll[0..=143] {
        *len = 8;
    }
    for len in &mut ll[144..=255] {
        *len = 9;
    }
    for len in &mut ll[256..=279] {
        *len = 7;
    }
    for len in &mut ll[280..=287] {
        *len = 8;
    }
    let dl = [5u8; 32];
    (HuffTable::build(&ll, false).unwrap(), HuffTable::build(&dl, false).unwrap())
}

fn read_dynamic_tables(br: &mut BitReader<'_>) -> Result<(HuffTable, HuffTable)> {
    let hlit = br.read_bits(5)? as usize + 257;
    let hdist = br.read_bits(5)? as usize + 1;
    let hclen = br.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(CodecError::invalid("dynamic huffman counts out of range"));
    }
    let mut cl_lens = [0u8; 19];
    for &idx in &CL_ORDER[..hclen] {
        cl_lens[idx] = br.read_bits(3)? as u8;
    }
    let cl_table = HuffTable::build(&cl_lens, true)?;
    let total = hlit + hdist;
    let mut lens = vec![0u8; total];
    let mut i = 0usize;
    while i < total {
        let sym = cl_table.decode(br)? as usize;
        if sym < 16 {
            lens[i] = sym as u8;
            i += 1;
        } else if sym == 16 {
            if i == 0 {
                return Err(CodecError::invalid("repeat code at start of lengths"));
            }
            let rep = br.read_bits(2)? as usize + 3;
            if i + rep > total {
                return Err(CodecError::invalid("repeat code overflows lengths"));
            }
            let val = lens[i - 1];
            lens[i..i + rep].fill(val);
            i += rep;
        } else if sym == 17 {
            let rep = br.read_bits(3)? as usize + 3;
            if i + rep > total {
                return Err(CodecError::invalid("zero repeat overflows lengths"));
            }
            i += rep;
        } else if sym == 18 {
            let rep = br.read_bits(7)? as usize + 11;
            if i + rep > total {
                return Err(CodecError::invalid("long zero repeat overflows lengths"));
            }
            i += rep;
        } else {
            return Err(CodecError::invalid("invalid code length symbol"));
        }
    }
    let lit_table = HuffTable::build(&lens[..hlit], false)?;
    let dist_table = HuffTable::build(&lens[hlit..], true)?;
    Ok((lit_table, dist_table))
}

/// Decompresses a raw RFC 1951 DEFLATE stream, returning `(bytes, bytes_consumed)`.
pub fn deflate_decompress_prefix(input: &[u8], max_output: usize) -> Result<(Vec<u8>, usize)> {
    let mut br = BitReader::new(input);
    let mut out = Vec::with_capacity(input.len().saturating_mul(2).min(max_output));
    let mut fixed_cache: Option<(HuffTable, HuffTable)> = None;

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let l0 = br.read_byte_aligned()? as u16;
                let l1 = br.read_byte_aligned()? as u16;
                let n0 = br.read_byte_aligned()? as u16;
                let n1 = br.read_byte_aligned()? as u16;
                let len = (l0 | (l1 << 8)) as usize;
                let nlen = n0 | (n1 << 8);
                if (len as u16) != !nlen {
                    return Err(CodecError::invalid("stored block length complement mismatch"));
                }
                if out.len().saturating_add(len) > max_output {
                    return Err(CodecError::limit("deflate output exceeds limit"));
                }
                // Drain whole buffered bytes first.
                let mut rem = len;
                while rem > 0 && br.nbits >= 8 {
                    out.push((br.bits & 0xFF) as u8);
                    br.consume(8);
                    rem -= 1;
                }
                if br.pos + rem > input.len() {
                    return Err(CodecError::eof("stored block truncated").at(br.pos));
                }
                out.extend_from_slice(&input[br.pos..br.pos + rem]);
                br.pos += rem;
            }
            1 => {
                if fixed_cache.is_none() {
                    fixed_cache = Some(fixed_tables());
                }
                let (lt, dt) = fixed_cache.as_ref().unwrap();
                decode_huff_block(&mut br, lt, dt, &mut out, max_output)?;
            }
            2 => {
                let (lt, dt) = read_dynamic_tables(&mut br)?;
                decode_huff_block(&mut br, &lt, &dt, &mut out, max_output)?;
            }
            _ => return Err(CodecError::invalid("reserved deflate block type 3").at(br.pos)),
        }
        if bfinal != 0 {
            break;
        }
    }
    Ok((out, br.bytes_consumed()))
}

/// Decompresses a raw RFC 1951 DEFLATE stream, enforcing `max_output`.
pub fn deflate_decompress(input: &[u8], max_output: usize) -> Result<Vec<u8>> {
    let (out, _) = deflate_decompress_prefix(input, max_output)?;
    Ok(out)
}

fn decode_huff_block(
    br: &mut BitReader<'_>,
    lt: &HuffTable,
    dt: &HuffTable,
    out: &mut Vec<u8>,
    max_output: usize,
) -> Result<()> {
    let lprim = &lt.primary;
    let dprim = &dt.primary;
    let src = br.src;
    let slen = src.len();
    loop {
        // Fast path: refill once, decode symbols straight from primary tables while room permits.
        if br.pos + 8 <= slen {
            if br.nbits <= 56 {
                let p = br.pos;
                let word = u64::from_le_bytes([
                    src[p], src[p + 1], src[p + 2], src[p + 3],
                    src[p + 4], src[p + 5], src[p + 6], src[p + 7],
                ]);
                br.bits |= word << br.nbits;
                let adv = ((63 - br.nbits) >> 3) as usize;
                br.pos += adv;
                br.nbits += (adv as u32) * 8;
                br.bits &= (1u64 << br.nbits) - 1;
            }
            let e = lprim[(br.bits & PRIMARY_MASK) as usize];
            if e != 0 && (e & SUB_FLAG) == 0 {
                let sym = e & 0xFFFF;
                let len = (e >> 16) & 0xF;
                if sym < 256 && br.nbits >= len {
                    br.bits >>= len;
                    br.nbits -= len;
                    if out.len() >= max_output {
                        return Err(CodecError::limit("deflate output exceeds limit"));
                    }
                    out.push(sym as u8);
                    // Unroll a second literal if ready.
                    if br.nbits >= 10 {
                        let e2 = lprim[(br.bits & PRIMARY_MASK) as usize];
                        if e2 != 0 && (e2 & SUB_FLAG) == 0 {
                            let s2 = e2 & 0xFFFF;
                            let l2 = (e2 >> 16) & 0xF;
                            if s2 < 256 && br.nbits >= l2 {
                                br.bits >>= l2;
                                br.nbits -= l2;
                                if out.len() >= max_output {
                                    return Err(CodecError::limit("deflate output exceeds limit"));
                                }
                                out.push(s2 as u8);
                            }
                        }
                    }
                    continue;
                }
                if sym == 256 && br.nbits >= len {
                    br.bits >>= len;
                    br.nbits -= len;
                    return Ok(());
                }
                if sym > 256 && sym <= 285 && br.nbits >= len + 5 {
                    let li = (sym - 257) as usize;
                    let lex = LEN_EXTRA[li] as u32;
                    let mlen = LEN_BASE[li] as usize
                        + (((br.bits >> len) & ((1u64 << lex) - 1)) as usize);
                    let used = len + lex;
                    if br.nbits >= used + 10 {
                        let bits_after = br.bits >> used;
                        let de = dprim[(bits_after & PRIMARY_MASK) as usize];
                        if de != 0 && (de & SUB_FLAG) == 0 {
                            let dsym = (de & 0xFFFF) as usize;
                            let dlen = (de >> 16) & 0xF;
                            if dsym < 30 {
                                let dex = DIST_EXTRA[dsym] as u32;
                                if br.nbits >= used + dlen + dex {
                                    let dist = DIST_BASE[dsym] as usize
                                        + (((bits_after >> dlen) & ((1u64 << dex) - 1)) as usize);
                                    br.bits >>= used + dlen + dex;
                                    br.nbits -= used + dlen + dex;
                                    copy_lz(out, dist, mlen, max_output)?;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
        }
        // General path handles subtables, end-of-stream boundaries, and rare codes.
        let sym = lt.decode(br)?;
        if sym < 256 {
            if out.len() >= max_output {
                return Err(CodecError::limit("deflate output exceeds limit"));
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else if sym <= 285 {
            let li = (sym - 257) as usize;
            let mlen = LEN_BASE[li] as usize + br.read_bits(LEN_EXTRA[li] as u32)? as usize;
            let dsym = dt.decode(br)? as usize;
            if dsym >= 30 {
                return Err(CodecError::invalid("invalid distance symbol"));
            }
            let dist = DIST_BASE[dsym] as usize + br.read_bits(DIST_EXTRA[dsym] as u32)? as usize;
            copy_lz(out, dist, mlen, max_output)?;
        } else {
            return Err(CodecError::invalid("invalid litlen symbol"));
        }
    }
}

#[inline]
fn copy_lz(out: &mut Vec<u8>, dist: usize, mlen: usize, max_output: usize) -> Result<()> {
    let cur = out.len();
    if dist == 0 || dist > cur {
        return Err(CodecError::invalid("deflate distance exceeds output window"));
    }
    let end = cur.checked_add(mlen).ok_or_else(|| CodecError::limit("deflate length overflow"))?;
    if end > max_output {
        return Err(CodecError::limit("deflate output exceeds limit"));
    }
    let start = cur - dist;
    if dist >= mlen {
        out.reserve(mlen);
        out.extend_from_within(start..start + mlen);
    } else if dist == 1 {
        let b = out[start];
        out.resize(end, b);
    } else {
        out.resize(end, 0);
        let mut di = cur;
        let mut rem = mlen;
        while rem > 0 {
            let step = dist.min(rem);
            let s = di - dist;
            out.copy_within(s..s + step, di);
            di += step;
            rem -= step;
        }
    }
    Ok(())
}
