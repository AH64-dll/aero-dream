//! Fast byte-oriented LZ format (`ALZ1`) for cooked assets and saves.
//!
//! Layout: 24-byte header (`b"ALZ1"`, flags u32, raw_len u64, payload hash64 u64)
//! followed by raw bytes (when `flags & 1 != 0`) or LZ token sequences.
use crate::error::{CodecError, Result};
use crate::hash::hash64;

const MAGIC: &[u8; 4] = b"ALZ1";
const HEADER_LEN: usize = 24;
const FLAG_RAW: u32 = 1;
const MIN_MATCH: usize = 4;
const HASH_BITS: usize = 14;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MAX_OFFSET: usize = 65_535;
const LAST_LITERALS: usize = 5;

#[inline]
fn read_u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn read_u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off], b[off + 1], b[off + 2], b[off + 3], b[off + 4], b[off + 5], b[off + 6], b[off + 7],
    ])
}

#[inline]
fn hash4(v: u32) -> usize {
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// Compresses `input` into the `ALZ1` container format.
pub fn lz_compress(input: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(input.len() / 2 + 16);
    if input.len() >= 16 && compress_block(input, &mut payload) && payload.len() < input.len() {
        write_container(0, input.len() as u64, &payload)
    } else {
        write_container(FLAG_RAW, input.len() as u64, input)
    }
}

fn write_container(flags: u32, raw_len: u64, payload: &[u8]) -> Vec<u8> {
    let h = hash64(payload);
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&raw_len.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(payload);
    out
}

fn write_len(out: &mut Vec<u8>, mut n: usize) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

fn compress_block(src: &[u8], dst: &mut Vec<u8>) -> bool {
    let len = src.len();
    let mut table = [u32::MAX; HASH_SIZE];
    let mut anchor = 0usize;
    let mut pos = 0usize;
    let match_limit = len.saturating_sub(LAST_LITERALS + MIN_MATCH);
    while pos < match_limit {
        let cur = read_u32_le(src, pos);
        let h = hash4(cur);
        let prev = table[h];
        table[h] = pos as u32;
        if prev != u32::MAX {
            let mpos = prev as usize;
            let dist = pos - mpos;
            if dist > 0 && dist <= MAX_OFFSET && read_u32_le(src, mpos) == cur {
                let mut mlen = MIN_MATCH;
                let max_mlen = len - LAST_LITERALS - pos;
                while mlen + 8 <= max_mlen
                    && read_u64_le(src, mpos + mlen) == read_u64_le(src, pos + mlen)
                {
                    mlen += 8;
                }
                while mlen < max_mlen && src[mpos + mlen] == src[pos + mlen] {
                    mlen += 1;
                }
                let lit_len = pos - anchor;
                let lit_tok = if lit_len >= 15 { 15u8 } else { lit_len as u8 };
                let ml = mlen - MIN_MATCH;
                let mat_tok = if ml >= 15 { 15u8 } else { ml as u8 };
                dst.push((lit_tok << 4) | mat_tok);
                if lit_len >= 15 {
                    write_len(dst, lit_len - 15);
                }
                dst.extend_from_slice(&src[anchor..pos]);
                dst.extend_from_slice(&(dist as u16).to_le_bytes());
                if ml >= 15 {
                    write_len(dst, ml - 15);
                }
                pos += mlen;
                anchor = pos;
                if dst.len() >= len {
                    return false;
                }
                if pos >= 2 && pos < match_limit {
                    let h1 = hash4(read_u32_le(src, pos - 2));
                    table[h1] = (pos - 2) as u32;
                }
                continue;
            }
        }
        let step = 1 + ((pos - anchor) >> 6);
        pos += step;
    }
    let lit_len = len - anchor;
    let lit_tok = if lit_len >= 15 { 15u8 } else { lit_len as u8 };
    dst.push(lit_tok << 4);
    if lit_len >= 15 {
        write_len(dst, lit_len - 15);
    }
    dst.extend_from_slice(&src[anchor..len]);
    true
}

/// Decompresses an `ALZ1` container, verifying its hash and enforcing `max_output`.
pub fn lz_decompress(input: &[u8], max_output: usize) -> Result<Vec<u8>> {
    if input.len() < HEADER_LEN {
        return Err(CodecError::eof("ALZ1 header truncated"));
    }
    if &input[0..4] != MAGIC {
        return Err(CodecError::invalid("bad ALZ1 magic"));
    }
    let flags = read_u32_le(input, 4);
    if flags & !FLAG_RAW != 0 {
        return Err(CodecError::unsupported("unknown ALZ1 flags"));
    }
    let raw_len_u64 = read_u64_le(input, 8);
    if raw_len_u64 > max_output as u64 {
        return Err(CodecError::limit("ALZ1 output exceeds limit"));
    }
    let raw_len = raw_len_u64 as usize;
    let expected_hash = read_u64_le(input, 16);
    let payload = &input[HEADER_LEN..];
    if hash64(payload) != expected_hash {
        return Err(CodecError::checksum("ALZ1 payload hash mismatch"));
    }
    if flags & FLAG_RAW != 0 {
        if payload.len() != raw_len {
            return Err(CodecError::invalid("ALZ1 raw payload length mismatch"));
        }
        return Ok(payload.to_vec());
    }
    let mut out = vec![0u8; raw_len];
    let written = decompress_block(payload, &mut out)?;
    if written != raw_len {
        return Err(CodecError::invalid("ALZ1 decoded length mismatch"));
    }
    Ok(out)
}

/// Decompresses an `ALZ1` container without checking the payload hash (for trusted hot paths).
pub fn lz_decompress_unchecked(input: &[u8], max_output: usize) -> Result<Vec<u8>> {
    if input.len() < HEADER_LEN || &input[0..4] != MAGIC {
        return Err(CodecError::invalid("bad ALZ1 header"));
    }
    let flags = read_u32_le(input, 4);
    if flags & !FLAG_RAW != 0 {
        return Err(CodecError::unsupported("unknown ALZ1 flags"));
    }
    let raw_len_u64 = read_u64_le(input, 8);
    if raw_len_u64 > max_output as u64 {
        return Err(CodecError::limit("ALZ1 output exceeds limit"));
    }
    let raw_len = raw_len_u64 as usize;
    let payload = &input[HEADER_LEN..];
    if flags & FLAG_RAW != 0 {
        if payload.len() != raw_len {
            return Err(CodecError::invalid("ALZ1 raw length mismatch"));
        }
        return Ok(payload.to_vec());
    }
    let mut out = vec![0u8; raw_len];
    let written = decompress_block(payload, &mut out)?;
    if written != raw_len {
        return Err(CodecError::invalid("ALZ1 decoded length mismatch"));
    }
    Ok(out)
}

#[inline]
fn read_ext_len(src: &[u8], si: &mut usize, base: usize, limit: usize) -> Result<usize> {
    let mut total = base;
    loop {
        if *si >= src.len() {
            return Err(CodecError::eof("ALZ1 length truncated").at(*si));
        }
        let b = src[*si] as usize;
        *si += 1;
        total = total.checked_add(b).ok_or_else(|| CodecError::limit("ALZ1 length overflow"))?;
        if total > limit {
            return Err(CodecError::limit("ALZ1 run exceeds output"));
        }
        if b != 255 {
            return Ok(total);
        }
    }
}

fn decompress_block(src: &[u8], dst: &mut [u8]) -> Result<usize> {
    let slen = src.len();
    let dlen = dst.len();
    let mut si = 0usize;
    let mut di = 0usize;

    // Fast path: safe room for 16-byte literal/match copies without per-byte checks.
    while si + 18 <= slen && di + 32 <= dlen {
        let tok = src[si];
        si += 1;
        let mut lit_len = (tok >> 4) as usize;
        if lit_len == 15 {
            lit_len = read_ext_len(src, &mut si, 15, dlen - di)?;
        }
        if lit_len <= 16 && si + 16 <= slen && di + 16 <= dlen {
            dst[di..di + 16].copy_from_slice(&src[si..si + 16]);
            si += lit_len;
            di += lit_len;
        } else {
            let s_end = si.checked_add(lit_len).ok_or_else(|| CodecError::eof("ALZ1 lit overflow"))?;
            let d_end = di.checked_add(lit_len).ok_or_else(|| CodecError::limit("ALZ1 lit overflow"))?;
            if s_end > slen {
                return Err(CodecError::eof("ALZ1 literal truncated").at(si));
            }
            if d_end > dlen {
                return Err(CodecError::limit("ALZ1 literal past end").at(di));
            }
            dst[di..d_end].copy_from_slice(&src[si..s_end]);
            si = s_end;
            di = d_end;
        }
        if si == slen {
            return Ok(di);
        }
        if si + 2 > slen {
            return Err(CodecError::eof("ALZ1 match offset truncated").at(si));
        }
        let dist = u16::from_le_bytes([src[si], src[si + 1]]) as usize;
        si += 2;
        if dist == 0 || dist > di {
            return Err(CodecError::invalid("ALZ1 invalid match offset").at(si));
        }
        let mut mlen = (tok & 0x0F) as usize + MIN_MATCH;
        if (tok & 0x0F) == 15 {
            mlen = read_ext_len(src, &mut si, mlen, dlen - di)?;
        }
        let m_end = di.checked_add(mlen).ok_or_else(|| CodecError::limit("ALZ1 match overflow"))?;
        if m_end > dlen {
            return Err(CodecError::limit("ALZ1 match past end").at(di));
        }
        let mstart = di - dist;
        if dist >= 8 && m_end + 8 <= dlen {
            let mut k = 0usize;
            while k < mlen {
                dst.copy_within(mstart + k..mstart + k + 8, di + k);
                k += 8;
            }
            di = m_end;
        } else {
            copy_match(dst, mstart, di, mlen);
            di = m_end;
        }
    }

    // Safe tail loop.
    while si < slen {
        let tok = src[si];
        si += 1;
        let mut lit_len = (tok >> 4) as usize;
        if lit_len == 15 {
            lit_len = read_ext_len(src, &mut si, 15, dlen - di)?;
        }
        let s_end = si.checked_add(lit_len).ok_or_else(|| CodecError::eof("ALZ1 lit overflow"))?;
        let d_end = di.checked_add(lit_len).ok_or_else(|| CodecError::limit("ALZ1 lit overflow"))?;
        if s_end > slen {
            return Err(CodecError::eof("ALZ1 literal truncated").at(si));
        }
        if d_end > dlen {
            return Err(CodecError::limit("ALZ1 literal past end").at(di));
        }
        dst[di..d_end].copy_from_slice(&src[si..s_end]);
        si = s_end;
        di = d_end;
        if si == slen {
            return Ok(di);
        }
        if si + 2 > slen {
            return Err(CodecError::eof("ALZ1 match offset truncated").at(si));
        }
        let dist = u16::from_le_bytes([src[si], src[si + 1]]) as usize;
        si += 2;
        if dist == 0 || dist > di {
            return Err(CodecError::invalid("ALZ1 invalid match offset").at(si));
        }
        let mut mlen = (tok & 0x0F) as usize + MIN_MATCH;
        if (tok & 0x0F) == 15 {
            mlen = read_ext_len(src, &mut si, mlen, dlen - di)?;
        }
        let m_end = di.checked_add(mlen).ok_or_else(|| CodecError::limit("ALZ1 match overflow"))?;
        if m_end > dlen {
            return Err(CodecError::limit("ALZ1 match past end").at(di));
        }
        copy_match(dst, di - dist, di, mlen);
        di = m_end;
    }
    Ok(di)
}

#[inline]
fn copy_match(dst: &mut [u8], mstart: usize, mut di: usize, mut mlen: usize) {
    let dist = di - mstart;
    if dist >= mlen {
        dst.copy_within(mstart..mstart + mlen, di);
    } else if dist == 1 {
        let b = dst[mstart];
        dst[di..di + mlen].fill(b);
    } else {
        while mlen > 0 {
            let step = dist.min(mlen);
            let cur_src = di - dist;
            dst.copy_within(cur_src..cur_src + step, di);
            di += step;
            mlen -= step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_hostile() {
        let mut data = Vec::new();
        for i in 0..10_000 {
            data.extend_from_slice(format!("hello world item {} ", i % 17).as_bytes());
        }
        let c = lz_compress(&data);
        assert!(c.len() < data.len() / 4);
        assert_eq!(lz_decompress(&c, data.len()).unwrap(), data);
        assert_eq!(lz_decompress(&lz_compress(b""), 16).unwrap(), b"");
        assert_eq!(lz_decompress(&lz_compress(b"a"), 16).unwrap(), b"a");
        assert!(lz_decompress(&c, data.len() - 1).is_err());
        let mut bad = c.clone();
        bad[HEADER_LEN + 2] ^= 0xFF;
        assert!(lz_decompress(&bad, data.len()).is_err());
        assert!(lz_decompress(b"ALZ1", 100).is_err());
        // Hostile random payload with patched hash.
        let mut seed = 0x1234_5678u64;
        for _ in 0..200 {
            let mut raw = vec![0u8; 40];
            for b in &mut raw {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                *b = (seed >> 32) as u8;
            }
            let frame = write_container(0, 128, &raw);
            let _ = lz_decompress(&frame, 128);
        }
    }
}
