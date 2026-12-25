//! Streaming texture format (`ATEX`): small mips (`<= 64x64`) first, larger mips seekable on demand.
use crate::types::{AssetError, Result};
use aero_codec::{crc32, BcFormat};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const ATEX_MAGIC: &[u8; 4] = b"ATEX";
pub const ATEX_VERSION: u32 = 1;
pub const ATEX_BASE_MAX_DIM: u32 = 64;
pub const ATEX_FLAG_SRGB: u32 = 1;
pub const ATEX_FLAG_CUTOUT_ALPHA: u32 = 2;
pub const ATEX_FLAG_NORMAL: u32 = 4;
pub const ATEX_FLAG_ORM: u32 = 8;
const HEADER_LEN: usize = 64;
const ENTRY_LEN: usize = 32;

/// Directory entry for one mip level inside an `ATEX` container (0 = finest, `mip_count - 1` = 1x1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtexMipEntry {
    pub offset: u64,
    pub len: u64,
    pub width: u32,
    pub height: u32,
    pub crc32: u32,
}

/// Parsed `ATEX` header and mip directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtexHeader {
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub format: Option<BcFormat>,
    pub flags: u32,
    pub base_mip: u32,
    pub base_offset: u64,
    pub base_bytes: u64,
    pub total_len: u64,
    pub mips: Vec<AtexMipEntry>,
}

impl AtexHeader {
    pub fn srgb(&self) -> bool { (self.flags & ATEX_FLAG_SRGB) != 0 }
    pub fn cutout_alpha(&self) -> bool { (self.flags & ATEX_FLAG_CUTOUT_ALPHA) != 0 }
    pub fn is_normal(&self) -> bool { (self.flags & ATEX_FLAG_NORMAL) != 0 }
    pub fn is_orm(&self) -> bool { (self.flags & ATEX_FLAG_ORM) != 0 }
    pub fn mip_count(&self) -> usize { self.mips.len() }

    /// Reads ONLY the header, directory, and always-ready small base mips (`<= 64x64`).
    pub fn read_base_from_file(path: &Path) -> Result<(Self, Vec<Vec<u8>>)> {
        let mut f = File::open(path).map_err(|e| err(format!("open ATEX '{}': {e}", path.display())))?;
        let mut hdr = [0u8; HEADER_LEN];
        f.read_exact(&mut hdr).map_err(|e| err(format!("read ATEX header: {e}")))?;
        let (mip_count, base_offset, base_bytes) = parse_header_prefix(&hdr)?;
        let dir_bytes_len = mip_count.checked_mul(ENTRY_LEN).ok_or_else(|| err("ATEX dir overflow"))?;
        let mut dir_buf = vec![0u8; dir_bytes_len];
        f.read_exact(&mut dir_buf).map_err(|e| err(format!("read ATEX directory: {e}")))?;
        let header = parse_full_header(&hdr, &dir_buf)?;
        if base_offset != header.base_offset || base_bytes != header.base_bytes {
            return Err(err("ATEX base tail metadata mismatch"));
        }
        let mut base_buf = vec![0u8; header.base_bytes as usize];
        f.read_exact(&mut base_buf).map_err(|e| err(format!("read ATEX base mips: {e}")))?;
        let base_mips = slice_base_mips(&header, &base_buf)?;
        Ok((header, base_mips))
    }

    /// Reads a header and base mips from an in-memory buffer (also used for damage testing).
    pub fn from_bytes_base(bytes: &[u8]) -> Result<(Self, Vec<Vec<u8>>)> {
        let hdr = bytes.get(0..HEADER_LEN).ok_or_else(|| err("ATEX truncated header"))?;
        let (mip_count, _, _) = parse_header_prefix(hdr)?;
        let dir_len = mip_count.checked_mul(ENTRY_LEN).ok_or_else(|| err("ATEX dir overflow"))?;
        let dir = bytes.get(HEADER_LEN..HEADER_LEN + dir_len).ok_or_else(|| err("ATEX truncated dir"))?;
        let header = parse_full_header(hdr, dir)?;
        if bytes.len() as u64 != header.total_len {
            return Err(err("ATEX total length mismatch"));
        }
        let end = (header.base_offset as usize)
            .checked_add(header.base_bytes as usize)
            .ok_or_else(|| err("ATEX base overflow"))?;
        let base_buf = bytes.get(header.base_offset as usize..end).ok_or_else(|| err("ATEX base truncated"))?;
        let base_mips = slice_base_mips(&header, base_buf)?;
        Ok((header, base_mips))
    }

    /// Seeks and reads one specific mip level from an `ATEX` file on disk, verifying CRC32.
    pub fn read_mip_from_file(&self, path: &Path, mip: usize) -> Result<Vec<u8>> {
        let entry = self.mips.get(mip).ok_or_else(|| err("ATEX mip index out of range"))?;
        let mut f = File::open(path).map_err(|e| err(format!("open ATEX '{}': {e}", path.display())))?;
        f.seek(SeekFrom::Start(entry.offset)).map_err(|e| err(format!("seek ATEX mip {mip}: {e}")))?;
        let mut buf = vec![0u8; entry.len as usize];
        f.read_exact(&mut buf).map_err(|e| err(format!("read ATEX mip {mip}: {e}")))?;
        if crc32(&buf) != entry.crc32 {
            return Err(err(format!("ATEX mip {mip} CRC32 mismatch")));
        }
        Ok(buf)
    }

    /// Reads one mip level from an already-loaded full `ATEX` byte slice, verifying CRC32.
    pub fn read_mip_from_bytes<'a>(&self, bytes: &'a [u8], mip: usize) -> Result<&'a [u8]> {
        let entry = self.mips.get(mip).ok_or_else(|| err("ATEX mip index out of range"))?;
        let s = entry.offset as usize;
        let e = s.checked_add(entry.len as usize).ok_or_else(|| err("ATEX mip overflow"))?;
        let slice = bytes.get(s..e).ok_or_else(|| err("ATEX mip truncated"))?;
        if crc32(slice) != entry.crc32 {
            return Err(err("ATEX mip CRC32 mismatch"));
        }
        Ok(slice)
    }
}

/// Encodes mip levels (ordered largest `0` to smallest `N-1`) into streaming `ATEX` bytes.
pub fn encode_atex(
    width: u32,
    height: u32,
    format: Option<BcFormat>,
    flags: u32,
    mips: &[Vec<u8>],
) -> Vec<u8> {
    let mip_count = mips.len();
    let mut dims = Vec::with_capacity(mip_count);
    let (mut cw, mut ch) = (width.max(1), height.max(1));
    let mut base_mip = mip_count.saturating_sub(1);
    let mut found_base = false;
    for i in 0..mip_count {
        if !found_base && cw.max(ch) <= ATEX_BASE_MAX_DIM {
            base_mip = i;
            found_base = true;
        }
        dims.push((cw, ch));
        cw = (cw / 2).max(1);
        ch = (ch / 2).max(1);
    }

    let base_offset = (HEADER_LEN + mip_count * ENTRY_LEN) as u64;
    let mut entries = vec![
        AtexMipEntry { offset: 0, len: 0, width: 0, height: 0, crc32: 0 };
        mip_count
    ];
    let mut payload = Vec::new();
    // Write small base mips first (`mip_count-1` down to `base_mip`) so frame 0 is one sequential read.
    for i in (base_mip..mip_count).rev() {
        let data = &mips[i];
        entries[i] = AtexMipEntry {
            offset: base_offset + payload.len() as u64,
            len: data.len() as u64,
            width: dims[i].0,
            height: dims[i].1,
            crc32: crc32(data),
        };
        payload.extend_from_slice(data);
    }
    let base_bytes = payload.len() as u64;
    // Write larger streamable mips coarsest-to-finest (`base_mip-1` down to `0`).
    for i in (0..base_mip).rev() {
        let data = &mips[i];
        entries[i] = AtexMipEntry {
            offset: base_offset + payload.len() as u64,
            len: data.len() as u64,
            width: dims[i].0,
            height: dims[i].1,
            crc32: crc32(data),
        };
        payload.extend_from_slice(data);
    }

    let fmt_code = match format {
        None => 0u32,
        Some(BcFormat::Bc1) => 1,
        Some(BcFormat::Bc3) => 2,
        Some(BcFormat::Bc4) => 3,
        Some(BcFormat::Bc5) => 4,
        Some(BcFormat::Bc7) => 5,
    };
    let total_len = base_offset + payload.len() as u64;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(ATEX_MAGIC);
    out.extend_from_slice(&ATEX_VERSION.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&fmt_code.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(mip_count as u32).to_le_bytes());
    out.extend_from_slice(&(base_mip as u32).to_le_bytes());
    out.extend_from_slice(&base_offset.to_le_bytes());
    out.extend_from_slice(&base_bytes.to_le_bytes());
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // crc placeholder
    out.extend_from_slice(&0u32.to_le_bytes());
    for e in &entries {
        out.extend_from_slice(&e.offset.to_le_bytes());
        out.extend_from_slice(&e.len.to_le_bytes());
        out.extend_from_slice(&e.width.to_le_bytes());
        out.extend_from_slice(&e.height.to_le_bytes());
        out.extend_from_slice(&e.crc32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    let mut crc_data = Vec::with_capacity(56 + mip_count * ENTRY_LEN);
    crc_data.extend_from_slice(&out[..56]);
    crc_data.extend_from_slice(&out[HEADER_LEN..]);
    let hcrc = crc32(&crc_data);
    out[56..60].copy_from_slice(&hcrc.to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

fn parse_header_prefix(hdr: &[u8]) -> Result<(usize, u64, u64)> {
    if hdr.len() < HEADER_LEN || &hdr[0..4] != ATEX_MAGIC {
        return Err(err("bad ATEX magic"));
    }
    let ver = ru32(hdr, 4)?;
    if ver != ATEX_VERSION {
        return Err(err(format!("unsupported ATEX version {ver}")));
    }
    let mip_count = ru32(hdr, 24)? as usize;
    if mip_count == 0 || mip_count > 32 {
        return Err(err("ATEX mip count out of range"));
    }
    let base_offset = ru64(hdr, 32)?;
    let base_bytes = ru64(hdr, 40)?;
    if base_bytes > 16 * 1024 * 1024 {
        return Err(err("ATEX base tail exceeds 16 MiB limit"));
    }
    Ok((mip_count, base_offset, base_bytes))
}

fn parse_full_header(hdr: &[u8], dir: &[u8]) -> Result<AtexHeader> {
    let (mip_count, base_offset, base_bytes) = parse_header_prefix(hdr)?;
    let mut crc_buf = Vec::with_capacity(56 + dir.len());
    crc_buf.extend_from_slice(&hdr[..56]);
    crc_buf.extend_from_slice(dir);
    if crc32(&crc_buf) != ru32(hdr, 56)? {
        return Err(err("ATEX header/directory CRC32 mismatch"));
    }
    let width = ru32(hdr, 8)?;
    let height = ru32(hdr, 12)?;
    let format = match ru32(hdr, 16)? {
        0 => None,
        1 => Some(BcFormat::Bc1),
        2 => Some(BcFormat::Bc3),
        3 => Some(BcFormat::Bc4),
        4 => Some(BcFormat::Bc5),
        5 => Some(BcFormat::Bc7),
        f => return Err(err(format!("unknown ATEX format {f}"))),
    };
    let flags = ru32(hdr, 20)?;
    let base_mip = ru32(hdr, 28)?;
    let total_len = ru64(hdr, 48)?;
    if base_mip as usize >= mip_count {
        return Err(err("ATEX base_mip out of range"));
    }
    let expect_base_off = (HEADER_LEN + mip_count * ENTRY_LEN) as u64;
    if base_offset != expect_base_off || base_offset.saturating_add(base_bytes) > total_len {
        return Err(err("ATEX base tail bounds invalid"));
    }
    let mut mips = Vec::with_capacity(mip_count);
    for i in 0..mip_count {
        let o = i * ENTRY_LEN;
        let offset = ru64(dir, o)?;
        let len = ru64(dir, o + 8)?;
        let mw = ru32(dir, o + 16)?;
        let mh = ru32(dir, o + 20)?;
        let mcrc = ru32(dir, o + 24)?;
        if offset < base_offset || offset.checked_add(len).is_none_or(|e| e > total_len) {
            return Err(err("ATEX mip span out of bounds"));
        }
        mips.push(AtexMipEntry { offset, len, width: mw, height: mh, crc32: mcrc });
    }
    Ok(AtexHeader { version: ATEX_VERSION, width, height, format, flags, base_mip, base_offset, base_bytes, total_len, mips })
}

fn slice_base_mips(header: &AtexHeader, base_buf: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut out = Vec::with_capacity(header.mip_count() - header.base_mip as usize);
    for i in header.base_mip as usize..header.mip_count() {
        let e = header.mips[i];
        let rel = (e.offset - header.base_offset) as usize;
        let end = rel.checked_add(e.len as usize).ok_or_else(|| err("ATEX base mip overflow"))?;
        let data = base_buf.get(rel..end).ok_or_else(|| err("ATEX base mip truncated"))?;
        if crc32(data) != e.crc32 {
            return Err(err(format!("ATEX base mip {i} CRC32 mismatch")));
        }
        out.push(data.to_vec());
    }
    Ok(out)
}

fn err(msg: impl Into<String>) -> AssetError {
    AssetError::new(msg, "re-cook the texture cache")
}
fn ru32(b: &[u8], o: usize) -> Result<u32> {
    let s = b.get(o..o + 4).ok_or_else(|| err("ATEX truncated u32"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn ru64(b: &[u8], o: usize) -> Result<u64> {
    let s = b.get(o..o + 8).ok_or_else(|| err("ATEX truncated u64"))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}
