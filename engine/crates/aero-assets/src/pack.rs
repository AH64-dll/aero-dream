//! `APCK` single-file shipping archive builder and memory-mapped verified reader.
use crate::types::{AssetError, Result};
use aero_codec::{hash64, sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;

const MAGIC: &[u8; 4] = b"APCK";
const VERSION: u32 = 1;
const HEADER_LEN: usize = 64;

/// Packs `(name, bytes)` pairs deterministically into one `APCK` shipping archive.
pub fn build_pack(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut sorted: Vec<(&str, &[u8])> = entries.to_vec();
    sorted.sort_by(|a, b| a.0.cmp(b.0));

    let mut toc = Vec::new();
    let mut data = Vec::new();
    for (name, bytes) in &sorted {
        align16(&mut data);
        let off = data.len() as u64;
        data.extend_from_slice(bytes);
        let h64 = hash64(bytes);
        let h256 = sha256(bytes);
        let nb = name.as_bytes();
        toc.extend_from_slice(&(nb.len() as u32).to_le_bytes());
        toc.extend_from_slice(&off.to_le_bytes());
        toc.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        toc.extend_from_slice(&h64.to_le_bytes());
        toc.extend_from_slice(&h256);
        toc.extend_from_slice(nb);
    }

    let mut body = Vec::with_capacity(toc.len() + data.len() + 16);
    body.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
    body.extend_from_slice(&(toc.len() as u64).to_le_bytes());
    body.extend_from_slice(&toc);
    let data_base = body.len() as u64;
    let pad = (16 - (data_base as usize & 15)) & 15;
    body.resize(body.len() + pad, 0);
    body.extend_from_slice(&data);

    let full_h64 = hash64(&body);
    let full_h256 = sha256(&body);
    let mut out = Vec::with_capacity(HEADER_LEN + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&(HEADER_LEN + body.len() - data.len()).to_le_bytes().split_at(8).0);
    out.extend_from_slice(&full_h64.to_le_bytes());
    out.extend_from_slice(&full_h256);
    out.extend_from_slice(&body);
    out
}

/// Writes an `APCK` archive atomically to `path`.
pub fn write_pack(path: &Path, entries: &[(&str, &[u8])]) -> Result<()> {
    let bytes = build_pack(entries);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("apck.tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| {
        AssetError::new(format!("cannot write pack '{}': {e}", path.display()), "check free disk space")
    })?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        AssetError::new(format!("cannot finalize pack '{}': {e}", path.display()), "check folder permissions")
    })
}

enum Backing {
    #[cfg(all(unix, not(feature = "rattle")))]
    Mapped { ptr: *mut u8, len: usize },
    Owned(Vec<u8>),
}

impl Backing {
    fn as_slice(&self) -> &[u8] {
        match self {
            #[cfg(all(unix, not(feature = "rattle")))]
            Self::Mapped { ptr, len } => unsafe { std::slice::from_raw_parts(*ptr, *len) },
            Self::Owned(v) => v.as_slice(),
        }
    }
}

impl Drop for Backing {
    fn drop(&mut self) {
        #[cfg(all(unix, not(feature = "rattle")))]
        if let Self::Mapped { ptr, len } = *self {
            unsafe {
                munmap(ptr, len);
            }
        }
    }
}

// Mapped bytes are immutable after creation and never aliased mutably.
unsafe impl Send for Backing {}
unsafe impl Sync for Backing {}

#[cfg(all(unix, not(feature = "rattle")))]
extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
}

#[derive(Clone, Debug)]
struct PackEntry {
    abs_off: usize,
    len: usize,
    hash64: u64,
    sha256: [u8; 32],
}

/// Verified memory-mapped `APCK` archive reader exposing zero-copy entry slices.
pub struct Pack {
    backing: Backing,
    entries: BTreeMap<String, PackEntry>,
    pub is_mapped: bool,
}

impl Pack {
    /// Opens and memory-maps `path` (falling back to heap read outside Unix or in `rattle` mode).
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| {
            AssetError::new(format!("cannot open pack '{}': {e}", path.display()), "verify pack file exists")
        })?;
        let meta = file.metadata().map_err(|e| {
            AssetError::new(format!("cannot stat pack '{}': {e}", path.display()), "check file permissions")
        })?;
        let len = meta.len() as usize;
        if len < HEADER_LEN {
            return Err(AssetError::new("pack file is truncated", "rebuild the shipping pack"));
        }
        #[cfg(all(unix, not(feature = "rattle")))]
        let (backing, is_mapped) = {
            use std::os::unix::io::AsRawFd;
            const PROT_READ: i32 = 1;
            const MAP_PRIVATE: i32 = 2;
            const MAP_FAILED: usize = usize::MAX;
            let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_PRIVATE, file.as_raw_fd(), 0) };
            if ptr as usize != MAP_FAILED && !ptr.is_null() {
                (Backing::Mapped { ptr, len }, true)
            } else {
                drop(file);
                let data = std::fs::read(path).map_err(|e| {
                    AssetError::new(format!("pack read failed: {e}"), "check file readability")
                })?;
                (Backing::Owned(data), false)
            }
        };
        #[cfg(not(all(unix, not(feature = "rattle"))))]
        let (backing, is_mapped) = {
            drop(file);
            let data = std::fs::read(path).map_err(|e| {
                AssetError::new(format!("pack read failed: {e}"), "check file readability")
            })?;
            (Backing::Owned(data), false)
        };
        Self::parse(backing, is_mapped)
    }

    /// Parses and verifies an `APCK` archive already in memory.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Self::parse(Backing::Owned(bytes), false)
    }

    fn parse(backing: Backing, is_mapped: bool) -> Result<Self> {
        let b = backing.as_slice();
        if b.len() < HEADER_LEN || &b[0..4] != MAGIC {
            return Err(AssetError::new("bad APCK magic or truncated header", "rebuild shipping pack"));
        }
        let ver = read_u32(b, 4)?;
        if ver != VERSION {
            return Err(AssetError::new(
                format!("unsupported APCK version {ver}"),
                "rebuild pack with this engine version",
            ));
        }
        let body_len = read_u64(b, 8)? as usize;
        let data_abs = read_u64(b, 16)? as usize;
        let want64 = read_u64(b, 24)?;
        let body = b.get(HEADER_LEN..HEADER_LEN + body_len).ok_or_else(|| {
            AssetError::new("APCK body truncated", "re-copy or rebuild the pack file")
        })?;
        if hash64(body) != want64 || sha256(body) != b[32..64] {
            return Err(AssetError::new(
                "APCK integrity check failed (hash mismatch)",
                "file is corrupted or tampered; rebuild the pack",
            ));
        }
        let count = read_u32(body, 0)? as usize;
        let toc_len = read_u64(body, 4)? as usize;
        let toc = body.get(12..12 + toc_len).ok_or_else(|| {
            AssetError::new("APCK directory truncated", "rebuild the shipping pack")
        })?;
        let mut pos = 0usize;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let nlen = read_u32(toc, pos)? as usize;
            let rel_off = read_u64(toc, pos + 4)? as usize;
            let len = read_u64(toc, pos + 12)? as usize;
            let h64 = read_u64(toc, pos + 20)?;
            let hslice = toc.get(pos + 28..pos + 60).ok_or_else(|| {
                AssetError::new("APCK entry truncated", "rebuild the shipping pack")
            })?;
            let mut h256 = [0u8; 32];
            h256.copy_from_slice(hslice);
            let name_bytes = toc.get(pos + 60..pos + 60 + nlen).ok_or_else(|| {
                AssetError::new("APCK entry name truncated", "rebuild the shipping pack")
            })?;
            let name = std::str::from_utf8(name_bytes).map_err(|_| {
                AssetError::new("APCK entry name is not UTF-8", "rebuild pack with UTF-8 paths")
            })?;
            let abs_off = data_abs.checked_add(rel_off).ok_or_else(|| {
                AssetError::new("APCK entry offset overflow", "rebuild the shipping pack")
            })?;
            let end = abs_off.checked_add(len).ok_or_else(|| {
                AssetError::new("APCK entry length overflow", "rebuild the shipping pack")
            })?;
            if end > b.len() {
                return Err(AssetError::new("APCK entry exceeds archive", "rebuild the shipping pack"));
            }
            entries.insert(name.to_string(), PackEntry { abs_off, len, hash64: h64, sha256: h256 });
            pos += 60 + nlen;
        }
        Ok(Self { backing, entries, is_mapped })
    }

    pub fn names(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns a zero-copy slice for `name` (already covered by archive hash check).
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        let e = self.entries.get(name)?;
        Some(&self.backing.as_slice()[e.abs_off..e.abs_off + e.len])
    }

    /// Re-verifies an individual entry's hash64 and sha256 before returning its slice.
    pub fn get_verified(&self, name: &str) -> Result<&[u8]> {
        let e = self.entries.get(name).ok_or_else(|| {
            AssetError::new(format!("entry '{name}' missing from pack"), "check pack contents")
        })?;
        let slice = &self.backing.as_slice()[e.abs_off..e.abs_off + e.len];
        if hash64(slice) != e.hash64 || sha256(slice) != e.sha256 {
            return Err(AssetError::new(
                format!("pack entry '{name}' failed hash check"),
                "rebuild the shipping pack",
            ));
        }
        Ok(slice)
    }
}

fn align16(buf: &mut Vec<u8>) {
    let pad = (16 - (buf.len() & 15)) & 15;
    buf.resize(buf.len() + pad, 0);
}

fn read_u32(b: &[u8], off: usize) -> Result<u32> {
    let s = b.get(off..off + 4).ok_or_else(|| {
        AssetError::new("APCK read truncated", "rebuild the shipping pack")
    })?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(b: &[u8], off: usize) -> Result<u64> {
    let s = b.get(off..off + 8).ok_or_else(|| {
        AssetError::new("APCK read truncated", "rebuild the shipping pack")
    })?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}
