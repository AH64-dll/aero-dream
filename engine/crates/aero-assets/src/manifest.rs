//! Warm-start stat manifest: checks source & dependency metadata without reading or parsing sources.
use crate::cache::CONVERTER_VERSION;
use aero_codec::hash64;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MANIFEST_MAGIC: &[u8; 4] = b"ACMF";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskStamp {
    pub len: u64,
    pub mtime_secs: i64,
    pub mtime_nsec: u32,
    pub ino: u64,
    pub ctime_nsec: i64,
}

impl DiskStamp {
    pub fn of(path: &Path) -> Option<Self> {
        let m = std::fs::metadata(path).ok()?;
        if !m.is_file() {
            return None;
        }
        let (mtime_secs, mtime_nsec) = match m.modified().ok() {
            Some(t) => match t.duration_since(UNIX_EPOCH) {
                Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
                Err(e) => (-(e.duration().as_secs() as i64), e.duration().subsec_nanos()),
            },
            None => (0, 0),
        };
        #[cfg(unix)]
        let (ino, ctime_nsec) = {
            use std::os::unix::fs::MetadataExt;
            (m.ino(), m.ctime_nsec())
        };
        #[cfg(not(unix))]
        let (ino, ctime_nsec) = (0, 0);
        Some(Self { len: m.len(), mtime_secs, mtime_nsec, ino, ctime_nsec })
    }
}

#[derive(Clone, Debug)]
pub struct ManifestEntry {
    pub stamp: DiskStamp,
    pub deps: Vec<(String, DiskStamp)>,
    pub cache_key: String,
    pub is_model: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StatManifest {
    pub entries: BTreeMap<String, ManifestEntry>,
    dirty: bool,
}

impl StatManifest {
    pub fn load(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        decode_manifest(&bytes).unwrap_or_default()
    }

    pub fn save(&mut self, path: &Path) -> bool {
        if !self.dirty {
            return true;
        }
        let Some(parent) = path.parent() else { return false };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        let encoded = encode_manifest(self);
        let tmp = parent.join(format!("manifest.{}.tmp", std::process::id()));
        if std::fs::write(&tmp, &encoded).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        self.dirty = false;
        true
    }

    /// Returns cached key iff source file and every recorded dependency match `stat()` metadata.
    pub fn check_fresh(&self, rel_path: &str, abs_path: &Path) -> Option<(&str, bool)> {
        let e = self.entries.get(rel_path)?;
        if DiskStamp::of(abs_path)? != e.stamp {
            return None;
        }
        let base = abs_path.parent().unwrap_or_else(|| Path::new("."));
        for (dep_rel, dep_stamp) in &e.deps {
            let dep_path = PathBuf::from(base).join(dep_rel);
            if DiskStamp::of(&dep_path)? != *dep_stamp {
                return None;
            }
        }
        Some((e.cache_key.as_str(), e.is_model))
    }

    pub fn insert(&mut self, rel_path: String, entry: ManifestEntry) {
        self.entries.insert(rel_path, entry);
        self.dirty = true;
    }
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}
fn push_stamp(out: &mut Vec<u8>, s: DiskStamp) {
    out.extend_from_slice(&s.len.to_le_bytes());
    out.extend_from_slice(&s.mtime_secs.to_le_bytes());
    out.extend_from_slice(&s.mtime_nsec.to_le_bytes());
    out.extend_from_slice(&s.ino.to_le_bytes());
    out.extend_from_slice(&s.ctime_nsec.to_le_bytes());
}
fn take_u32(b: &[u8], pos: &mut usize) -> Option<u32> {
    let s = b.get(*pos..*pos + 4)?;
    *pos += 4;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn take_u64(b: &[u8], pos: &mut usize) -> Option<u64> {
    let s = b.get(*pos..*pos + 8)?;
    *pos += 8;
    Some(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}
fn take_i64(b: &[u8], pos: &mut usize) -> Option<i64> {
    Some(take_u64(b, pos)? as i64)
}
fn take_str(b: &[u8], pos: &mut usize) -> Option<String> {
    let len = take_u32(b, pos)? as usize;
    let s = b.get(*pos..*pos + len)?;
    *pos += len;
    std::str::from_utf8(s).ok().map(|x| x.to_string())
}
fn take_stamp(b: &[u8], pos: &mut usize) -> Option<DiskStamp> {
    Some(DiskStamp {
        len: take_u64(b, pos)?,
        mtime_secs: take_i64(b, pos)?,
        mtime_nsec: take_u32(b, pos)?,
        ino: take_u64(b, pos)?,
        ctime_nsec: take_i64(b, pos)?,
    })
}

fn encode_manifest(m: &StatManifest) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&(m.entries.len() as u32).to_le_bytes());
    for (rel, e) in &m.entries {
        push_str(&mut body, rel);
        push_stamp(&mut body, e.stamp);
        push_str(&mut body, &e.cache_key);
        body.push(e.is_model as u8);
        body.extend_from_slice(&(e.deps.len() as u32).to_le_bytes());
        for (drel, ds) in &e.deps {
            push_str(&mut body, drel);
            push_stamp(&mut body, *ds);
        }
    }
    let h = hash64(&body);
    let mut out = Vec::with_capacity(16 + body.len());
    out.extend_from_slice(MANIFEST_MAGIC);
    out.extend_from_slice(&CONVERTER_VERSION.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&body);
    out
}

fn decode_manifest(bytes: &[u8]) -> Option<StatManifest> {
    if bytes.len() < 20 || &bytes[0..4] != MANIFEST_MAGIC {
        return None;
    }
    let mut pos = 4usize;
    if take_u32(bytes, &mut pos)? != CONVERTER_VERSION {
        return None;
    }
    let want = take_u64(bytes, &mut pos)?;
    if hash64(&bytes[16..]) != want {
        return None;
    }
    let count = take_u32(bytes, &mut pos)? as usize;
    if count > 1_000_000 {
        return None;
    }
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        let rel = take_str(bytes, &mut pos)?;
        let stamp = take_stamp(bytes, &mut pos)?;
        let cache_key = take_str(bytes, &mut pos)?;
        let is_model = *bytes.get(pos)? != 0;
        pos += 1;
        let dc = take_u32(bytes, &mut pos)? as usize;
        if dc > 10_000 {
            return None;
        }
        let mut deps = Vec::with_capacity(dc);
        for _ in 0..dc {
            deps.push((take_str(bytes, &mut pos)?, take_stamp(bytes, &mut pos)?));
        }
        entries.insert(rel, ManifestEntry { stamp, deps, cache_key, is_model });
    }
    Some(StatManifest { entries, dirty: false })
}
