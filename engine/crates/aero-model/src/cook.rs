//! Deterministic versioned binary format (`ACOK`) for cooked textures.
//!
//! Layout: 64-byte header (magic, version, kind, flags, payload_len, hash64, sha256)
//! followed by 16-byte aligned little-endian sections accessible without per-element parsing.
use crate::types::{ModelError, Result};
use aero_codec::{hash64, lz_compress, lz_decompress, sha256, BcFormat};

const MAGIC: &[u8; 4] = b"ACOK";
const VERSION: u32 = 1;
const KIND_TEXTURE: u32 = 2;
const FLAG_ALZ1: u32 = 1;
const HEADER_LEN: usize = 64;

fn align16(buf: &mut Vec<u8>) {
    let pad = (16 - (buf.len() & 15)) & 15;
    buf.resize(buf.len() + pad, 0);
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn wrap_acok(kind: u32, payload: &[u8], compress: bool) -> Vec<u8> {
    let (flags, body) = if compress {
        let c = lz_compress(payload);
        if c.len() < payload.len() { (FLAG_ALZ1, c) } else { (0, payload.to_vec()) }
    } else {
        (0, payload.to_vec())
    };
    let h64 = hash64(&body);
    let h256 = sha256(&body);
    let mut out = Vec::with_capacity(HEADER_LEN + body.len());
    out.extend_from_slice(MAGIC);
    push_u32(&mut out, VERSION);
    push_u32(&mut out, kind);
    push_u32(&mut out, flags);
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&h64.to_le_bytes());
    out.extend_from_slice(&h256);
    out.extend_from_slice(&body);
    out
}

fn unwrap_acok(bytes: &[u8], expect_kind: u32, max_bytes: usize) -> Result<Vec<u8>> {
    if bytes.len() < HEADER_LEN || &bytes[0..4] != MAGIC {
        return Err(ModelError::new("bad ACOK magic or truncated header"));
    }
    let ver = read_u32(bytes, 4)?;
    let kind = read_u32(bytes, 8)?;
    let flags = read_u32(bytes, 12)?;
    if ver != VERSION {
        return Err(ModelError::new(format!("unsupported ACOK version {ver}")));
    }
    if kind != expect_kind {
        return Err(ModelError::new("ACOK asset kind mismatch"));
    }
    if flags & !FLAG_ALZ1 != 0 {
        return Err(ModelError::new("unknown ACOK flags"));
    }
    let plen = read_u64(bytes, 16)? as usize;
    let body = bytes.get(HEADER_LEN..HEADER_LEN + plen)
        .ok_or_else(|| ModelError::new("ACOK payload truncated"))?;
    let want64 = read_u64(bytes, 24)?;
    if hash64(body) != want64 {
        return Err(ModelError::new("ACOK hash64 mismatch"));
    }
    if sha256(body) != bytes[32..64] {
        return Err(ModelError::new("ACOK SHA-256 mismatch"));
    }
    if flags & FLAG_ALZ1 != 0 {
        lz_decompress(body, max_bytes).map_err(|e| ModelError::new(format!("ACOK LZ: {e}")))
    } else if body.len() > max_bytes {
        Err(ModelError::new("ACOK payload exceeds size limit"))
    } else {
        Ok(body.to_vec())
    }
}

/// Serializes mip-chained compressed or RGBA8 texture bytes deterministically into `ACOK`.
pub fn cook_texture(
    width: u32,
    height: u32,
    format: Option<BcFormat>,
    srgb: bool,
    mips: &[Vec<u8>],
    compress: bool,
) -> Vec<u8> {
    let fmt_code = match format {
        None => 0u32,
        Some(BcFormat::Bc1) => 1,
        Some(BcFormat::Bc3) => 2,
        Some(BcFormat::Bc4) => 3,
        Some(BcFormat::Bc5) => 4,
        Some(BcFormat::Bc7) => 5,
    };
    let mut payload = Vec::new();
    push_u32(&mut payload, width);
    push_u32(&mut payload, height);
    push_u32(&mut payload, fmt_code);
    push_u32(&mut payload, if srgb { 1 } else { 0 });
    push_u32(&mut payload, mips.len() as u32);
    let table_pos = payload.len();
    payload.resize(table_pos + mips.len() * 8, 0);
    for (i, mip) in mips.iter().enumerate() {
        align16(&mut payload);
        let off = payload.len() as u32;
        payload.extend_from_slice(mip);
        let len = mip.len() as u32;
        payload[table_pos + i * 8..table_pos + i * 8 + 4].copy_from_slice(&off.to_le_bytes());
        payload[table_pos + i * 8 + 4..table_pos + i * 8 + 8].copy_from_slice(&len.to_le_bytes());
    }
    wrap_acok(KIND_TEXTURE, &payload, compress)
}

/// Validated zero-copy cooked texture buffer.
pub struct CookedTexture {
    bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub format: Option<BcFormat>,
    pub srgb: bool,
    mips: Vec<(usize, usize)>,
}

impl CookedTexture {
    pub fn load(bytes: &[u8], max_bytes: usize) -> Result<Self> {
        let data = unwrap_acok(bytes, KIND_TEXTURE, max_bytes)?;
        if data.len() < 20 {
            return Err(ModelError::new("ACOK texture header truncated"));
        }
        let width = read_u32(&data, 0)?;
        let height = read_u32(&data, 4)?;
        let format = match read_u32(&data, 8)? {
            0 => None,
            1 => Some(BcFormat::Bc1),
            2 => Some(BcFormat::Bc3),
            3 => Some(BcFormat::Bc4),
            4 => Some(BcFormat::Bc5),
            5 => Some(BcFormat::Bc7),
            f => return Err(ModelError::new(format!("unknown ACOK texture format {f}"))),
        };
        let srgb = read_u32(&data, 12)? != 0;
        let mip_count = read_u32(&data, 16)? as usize;
        check_span(&data, 20, mip_count, 8)?;
        let mut mips = Vec::with_capacity(mip_count);
        for i in 0..mip_count {
            let off = read_u32(&data, 20 + i * 8)? as usize;
            let len = read_u32(&data, 24 + i * 8)? as usize;
            check_span(&data, off, len, 1)?;
            mips.push((off, len));
        }
        Ok(Self { bytes: data, width, height, format, srgb, mips })
    }

    pub fn mip_count(&self) -> usize {
        self.mips.len()
    }

    pub fn mip_bytes(&self, level: usize) -> Option<&[u8]> {
        let &(off, len) = self.mips.get(level)?;
        Some(&self.bytes[off..off + len])
    }
}

fn check_span(buf: &[u8], off: usize, count: usize, elem: usize) -> Result<()> {
    let bytes = count.checked_mul(elem).ok_or_else(|| ModelError::new("ACOK span overflow"))?;
    let end = off.checked_add(bytes).ok_or_else(|| ModelError::new("ACOK offset overflow"))?;
    if end > buf.len() {
        return Err(ModelError::new("ACOK section exceeds payload"));
    }
    Ok(())
}

fn read_u32(b: &[u8], off: usize) -> Result<u32> {
    let s = b.get(off..off + 4).ok_or_else(|| ModelError::new("ACOK read truncated"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(b: &[u8], off: usize) -> Result<u64> {
    let s = b.get(off..off + 8).ok_or_else(|| ModelError::new("ACOK read truncated"))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}
