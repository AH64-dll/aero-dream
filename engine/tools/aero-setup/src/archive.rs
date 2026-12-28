//! Reads a zip archive, as far as `scripts/package.py` writes them: no encryption, less than 4 GB.
use aero_codec::{crc32, deflate_decompress};

/// Nothing in the engine comes near it, so a larger one is a broken archive.
const MOST: usize = 1 << 30;

pub struct Archive<'a> {
    bytes: &'a [u8],
    pub files: Vec<File>,
}

pub struct File {
    /// With slashes, and never out of the folder that it is unpacked into.
    pub path: String,
    pub size: usize,
    packed: usize,
    sum: u32,
    is_packed: bool,
    header: usize,
}

fn two(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
}

fn four(bytes: &[u8], at: usize) -> Option<usize> {
    bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

fn is_inside(path: &str) -> bool {
    !path.is_empty() && !path.contains(['\\', ':']) && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

impl<'a> Archive<'a> {
    pub fn read(bytes: &'a [u8]) -> Result<Archive<'a>, String> {
        Self::list(bytes).ok_or_else(|| "the archive in this program is damaged. Get it again".into())
    }

    fn list(bytes: &'a [u8]) -> Option<Archive<'a>> {
        const END: usize = 22;
        const FILE: usize = 46;
        // The list of files is at the end, and what says where it begins is behind it.
        let end = (0..=bytes.len().checked_sub(END)?).rev().take(1 << 16).find(|at| bytes[*at..].starts_with(b"PK\x05\x06"))?;
        let (count, mut at) = (two(bytes, end + 10)?, four(bytes, end + 16)?);
        let mut files = Vec::new();
        for _ in 0..count {
            if !bytes.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let name = two(bytes, at + 28)?;
            let path = std::str::from_utf8(bytes.get(at + FILE..at + FILE + name)?).ok()?.to_string();
            let file = File {
                size: four(bytes, at + 24)?,
                packed: four(bytes, at + 20)?,
                sum: four(bytes, at + 16)? as u32,
                is_packed: match two(bytes, at + 10)? { 0 => false, 8 => true, _ => return None },
                header: four(bytes, at + 42)?,
                path,
            };
            at += FILE + name + two(bytes, at + 30)? + two(bytes, at + 32)?;
            // Folders come by themselves with what is in them.
            if file.path.ends_with('/') {
                continue;
            }
            if !is_inside(&file.path) || file.size > MOST {
                return None;
            }
            files.push(file);
        }
        Some(Archive { bytes, files })
    }

    pub fn unpack(&self, file: &File) -> Result<Vec<u8>, String> {
        let damaged = || format!("{} is damaged in this program. Get it again", file.path);
        const HEADER: usize = 30;
        let name = two(self.bytes, file.header + 26).ok_or_else(damaged)?;
        let more = two(self.bytes, file.header + 28).ok_or_else(damaged)?;
        let start = file.header + HEADER + name + more;
        let packed = self.bytes.get(start..start + file.packed).ok_or_else(damaged)?;
        let whole = if file.is_packed { deflate_decompress(packed, file.size).map_err(|_| damaged())? } else { packed.to_vec() };
        if whole.len() != file.size || crc32(&whole) != file.sum { Err(damaged()) } else { Ok(whole) }
    }
}
