//! zlib (RFC 1950) and gzip (RFC 1952) framing around RFC 1951 DEFLATE.
use crate::deflate::deflate_compress;
use crate::error::{CodecError, Result};
use crate::hash::{adler32, crc32};
use crate::inflate::deflate_decompress_prefix;

/// Compresses `input` into a zlib stream (`level` clamped to `0..=9`).
pub fn zlib_compress(input: &[u8], level: u32) -> Vec<u8> {
    let cmf = 0x78u8; // deflate, 32 KiB window
    let flevel = if level == 0 { 0u8 } else if level <= 3 { 1 } else if level <= 6 { 2 } else { 3 };
    let mut flg = flevel << 6;
    let rem = ((cmf as u16) * 256 + flg as u16) % 31;
    if rem != 0 {
        flg += (31 - rem) as u8;
    }
    let body = deflate_compress(input, level);
    let mut out = Vec::with_capacity(2 + body.len() + 4);
    out.push(cmf);
    out.push(flg);
    out.extend_from_slice(&body);
    out.extend_from_slice(&adler32(input).to_be_bytes());
    out
}

/// Decompresses a zlib stream, verifying header flags and Adler-32 trailer.
pub fn zlib_decompress(input: &[u8], max_output: usize) -> Result<Vec<u8>> {
    if input.len() < 6 {
        return Err(CodecError::eof("zlib stream too short"));
    }
    let cmf = input[0];
    let flg = input[1];
    if (cmf & 0x0F) != 8 {
        return Err(CodecError::unsupported("zlib compression method is not DEFLATE"));
    }
    if (cmf >> 4) > 7 {
        return Err(CodecError::invalid("zlib window size > 32 KiB"));
    }
    if ((cmf as u16) * 256 + flg as u16) % 31 != 0 {
        return Err(CodecError::checksum("zlib header check failed"));
    }
    if (flg & 0x20) != 0 {
        return Err(CodecError::unsupported("zlib preset dictionary not supported"));
    }
    let (data, used) = deflate_decompress_prefix(&input[2..], max_output)?;
    let trailer = 2 + used;
    if trailer + 4 > input.len() {
        return Err(CodecError::eof("zlib Adler-32 trailer truncated").at(trailer));
    }
    let expected = u32::from_be_bytes([
        input[trailer], input[trailer + 1], input[trailer + 2], input[trailer + 3],
    ]);
    let actual = adler32(&data);
    if actual != expected {
        return Err(CodecError::checksum("zlib Adler-32 mismatch").at(trailer));
    }
    Ok(data)
}

/// Compresses `input` into a single-member gzip stream (`level` clamped to `0..=9`).
pub fn gzip_compress(input: &[u8], level: u32) -> Vec<u8> {
    let xfl = if level >= 9 { 2u8 } else if level <= 1 { 4 } else { 0 };
    let body = deflate_compress(input, level);
    let mut out = Vec::with_capacity(10 + body.len() + 8);
    out.extend_from_slice(&[0x1F, 0x8B, 8, 0, 0, 0, 0, 0, xfl, 0xFF]);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(input).to_le_bytes());
    out.extend_from_slice(&(input.len() as u32).to_le_bytes());
    out
}

/// Decompresses a gzip stream (including concatenated members), verifying CRC-32 and ISIZE.
pub fn gzip_decompress(input: &[u8], max_output: usize) -> Result<Vec<u8>> {
    if input.is_empty() {
        return Err(CodecError::eof("empty gzip stream"));
    }
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < input.len() {
        if pos + 10 > input.len() {
            return Err(CodecError::eof("gzip header truncated").at(pos));
        }
        if input[pos] != 0x1F || input[pos + 1] != 0x8B || input[pos + 2] != 8 {
            return Err(CodecError::invalid("bad gzip header").at(pos));
        }
        let header_start = pos;
        let flg = input[pos + 3];
        if (flg & 0xE0) != 0 {
            return Err(CodecError::invalid("reserved gzip header flags set").at(pos + 3));
        }
        pos += 10;
        if (flg & 0x04) != 0 {
            if pos + 2 > input.len() {
                return Err(CodecError::eof("gzip FEXTRA length truncated").at(pos));
            }
            let xlen = u16::from_le_bytes([input[pos], input[pos + 1]]) as usize;
            pos += 2;
            if pos + xlen > input.len() {
                return Err(CodecError::eof("gzip FEXTRA truncated").at(pos));
            }
            pos += xlen;
        }
        if (flg & 0x08) != 0 {
            pos = skip_cstr(input, pos, "FNAME")?;
        }
        if (flg & 0x10) != 0 {
            pos = skip_cstr(input, pos, "FCOMMENT")?;
        }
        if (flg & 0x02) != 0 {
            if pos + 2 > input.len() {
                return Err(CodecError::eof("gzip FHCRC truncated").at(pos));
            }
            let want = u16::from_le_bytes([input[pos], input[pos + 1]]);
            let got = (crc32(&input[header_start..pos]) & 0xFFFF) as u16;
            if got != want {
                return Err(CodecError::checksum("gzip FHCRC mismatch").at(pos));
            }
            pos += 2;
        }
        let rem = max_output.saturating_sub(out.len());
        let (member, used) = deflate_decompress_prefix(&input[pos..], rem)?;
        pos += used;
        if pos + 8 > input.len() {
            return Err(CodecError::eof("gzip trailer truncated").at(pos));
        }
        let want_crc = u32::from_le_bytes([input[pos], input[pos + 1], input[pos + 2], input[pos + 3]]);
        let want_len = u32::from_le_bytes([input[pos + 4], input[pos + 5], input[pos + 6], input[pos + 7]]);
        pos += 8;
        if crc32(&member) != want_crc {
            return Err(CodecError::checksum("gzip CRC-32 mismatch").at(pos - 8));
        }
        if (member.len() as u32) != want_len {
            return Err(CodecError::invalid("gzip ISIZE mismatch").at(pos - 4));
        }
        out.extend_from_slice(&member);
    }
    Ok(out)
}

fn skip_cstr(input: &[u8], mut pos: usize, field: &str) -> Result<usize> {
    while pos < input.len() {
        if input[pos] == 0 {
            return Ok(pos + 1);
        }
        pos += 1;
    }
    Err(CodecError::eof(format!("unterminated gzip {field}")).at(pos))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inflate::deflate_decompress;

    #[test]
    fn deflate_zlib_gzip_roundtrip() {
        let mut data = Vec::new();
        for i in 0..4_000 {
            data.extend_from_slice(format!("row {i:04}: alpha beta gamma delta {}\n", i % 13).as_bytes());
        }
        for level in [0, 1, 4, 6, 9] {
            let d = deflate_compress(&data, level);
            assert_eq!(deflate_decompress(&d, data.len()).unwrap(), data);
            let z = zlib_compress(&data, level);
            assert_eq!(zlib_decompress(&z, data.len()).unwrap(), data);
            let g = gzip_compress(&data, level);
            assert_eq!(gzip_decompress(&g, data.len()).unwrap(), data);
        }
        // Empty and single byte
        for sample in [&[][..], &[42][..], &[0; 1024][..]] {
            assert_eq!(zlib_decompress(&zlib_compress(sample, 6), 2048).unwrap(), sample);
            assert_eq!(gzip_decompress(&gzip_compress(sample, 6), 2048).unwrap(), sample);
        }
        // Concatenated gzip members.
        let mut both = gzip_compress(b"hello ", 6);
        both.extend_from_slice(&gzip_compress(b"world!", 6));
        assert_eq!(gzip_decompress(&both, 64).unwrap(), b"hello world!");
        // Size limit and corruption.
        let z = zlib_compress(&data, 6);
        assert!(zlib_decompress(&z, data.len() - 1).is_err());
        let mut bad = z.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(zlib_decompress(&bad, data.len()).is_err());
        // Hostile random streams never panic.
        let mut s = 0xDEAD_BEEFu64;
        for _ in 0..200 {
            let mut buf = vec![0u8; 32];
            for b in &mut buf {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                *b = (s >> 40) as u8;
            }
            let _ = deflate_decompress(&buf, 256);
            let _ = zlib_decompress(&buf, 256);
            let _ = gzip_decompress(&buf, 256);
        }
    }
}
