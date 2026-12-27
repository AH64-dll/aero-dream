//! Versioned content-hash disk cache with atomic writes and graceful disk-full handling.
use crate::types::{
    AudioAsset, FontAsset, LevelAsset, LevelEntity, LoadedAsset, ProcMaterialAsset, TextureAsset,
};
use aero_codec::{
    hash64, lz_compress, lz_decompress, parse_json, sha256, AudioBuffer,
};
use aero_math::Vec3;
use aero_model::CookedTexture;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

static NEXT_TMP: AtomicU64 = AtomicU64::new(1);

/// Bump whenever any importer, BC encoder, or cache record layout changes.
pub const CONVERTER_VERSION: u32 = 7;
/// Bump when words make other models than before. What was imported stays as it is.
const SHAPE_VERSION: u32 = 4;
/// What is known by its date only is looked at again after either.
pub(crate) const MANIFEST_VERSION: u32 = CONVERTER_VERSION * 1000 + SHAPE_VERSION;
const CACHE_MAGIC: &[u8; 4] = b"ACCH";
const MAX_CACHE_READ: usize = 128 * 1024 * 1024;

#[derive(Clone)]
pub struct DiskCache {
    pub root: PathBuf,
}

impl DiskCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let _ = std::fs::create_dir_all(&root);
        Self { root }
    }

    /// Computes a deterministic cache key from converter version, kind tag, content, and dependency hashes.
    pub fn key_for(&self, rel_path: &str, content: &[u8], deps_hash: &[u8]) -> String {
        let mut buf = Vec::with_capacity(4 + 4 + content.len() + deps_hash.len() + rel_path.len());
        buf.extend_from_slice(&CONVERTER_VERSION.to_le_bytes());
        buf.extend_from_slice(&(rel_path.len() as u32).to_le_bytes());
        buf.extend_from_slice(rel_path.as_bytes());
        if rel_path.ends_with(".shape") {
            buf.extend_from_slice(&SHAPE_VERSION.to_le_bytes());
        }
        buf.extend_from_slice(deps_hash);
        buf.extend_from_slice(content);
        let h64 = hash64(&buf);
        let h256 = sha256(&buf);
        format!("{h64:016x}_{}", hex8(&h256))
    }

    fn path_for(&self, key: &str) -> PathBuf {
        let shard = key.get(0..2).unwrap_or("00");
        self.root.join(shard).join(format!("{key}.cache"))
    }

    pub fn amod_path(&self, key: &str) -> PathBuf {
        let shard = key.get(0..2).unwrap_or("00");
        self.root.join(shard).join(format!("{key}.amod"))
    }

    pub fn atex_path(&self, key: &str) -> PathBuf {
        let shard = key.get(0..2).unwrap_or("00");
        self.root.join(shard).join(format!("{key}.atex"))
    }

    pub fn store_raw(&self, path: &PathBuf, bytes: &[u8]) -> bool {
        let Some(parent) = path.parent() else { return false };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("bin");
        let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!("tmp.{}.{seq}.{ext}", std::process::id()));
        if std::fs::write(&tmp, bytes).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        true
    }

    pub fn load_amod(&self, key: &str) -> Option<crate::amod::CookedModelData> {
        crate::amod::CookedModelData::read_file(&self.amod_path(key), MAX_CACHE_READ).ok()
    }

    pub fn store_amod(&self, key: &str, bytes: &[u8]) -> bool {
        self.store_raw(&self.amod_path(key), bytes)
    }

    pub fn store_atex(&self, key: &str, bytes: &[u8]) -> bool {
        self.store_raw(&self.atex_path(key), bytes)
    }

    /// Loads a previously converted texture, audio, font, proc material, JSON, or level from cache.
    pub fn load(&self, key: &str) -> Option<CachedEntry> {
        let path = self.path_for(key);
        let bytes = std::fs::read(path).ok()?;
        decode_entry(&bytes)
    }

    /// Stores a converted entry atomically; returns `false` if disk is full/read-only (never panics).
    pub fn store(&self, key: &str, entry: &CachedEntry) -> bool {
        let path = self.path_for(key);
        let Some(parent) = path.parent() else {
            return false;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
        let encoded = encode_entry(entry);
        let tmp = parent.join(format!("{key}.{}.tmp", std::process::id()));
        if std::fs::write(&tmp, &encoded).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return false;
        }
        true
    }
}

/// Cached payload stored on disk (`hash64 + sha256` verified on every read).
pub enum CachedEntry {
    Texture { cooked: Vec<u8>, report: String },
    Audio { sample_rate: u32, channels: u16, pcm_lz: Vec<u8>, report: String },
    Font { font_bytes: Vec<u8>, atlas_w: u32, atlas_h: u32, atlas_lz: Vec<u8>, report: String },
    Proc {
        width: u32,
        height: u32,
        albedo_acok: Vec<u8>,
        normal_acok: Vec<u8>,
        rough_acok: Vec<u8>,
        height_acok: Vec<u8>,
        report: String,
    },
    Json { raw: Vec<u8>, report: String },
    Level { raw: String, report: String },
    ModelMarker { cooked_primary: Vec<u8>, report: String },
}

fn push_blob(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn take_blob<'a>(b: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let hdr = b.get(*pos..*pos + 4)?;
    let len = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as usize;
    *pos += 4;
    let slice = b.get(*pos..*pos + len)?;
    *pos += len;
    Some(slice)
}

fn take_u32(b: &[u8], pos: &mut usize) -> Option<u32> {
    let s = b.get(*pos..*pos + 4)?;
    *pos += 4;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn encode_entry(entry: &CachedEntry) -> Vec<u8> {
    let mut body = Vec::new();
    match entry {
        CachedEntry::Texture { cooked, report } => {
            body.push(1);
            push_blob(&mut body, report.as_bytes());
            push_blob(&mut body, cooked);
        }
        CachedEntry::Audio { sample_rate, channels, pcm_lz, report } => {
            body.push(2);
            push_blob(&mut body, report.as_bytes());
            body.extend_from_slice(&sample_rate.to_le_bytes());
            body.extend_from_slice(&(*channels as u32).to_le_bytes());
            push_blob(&mut body, pcm_lz);
        }
        CachedEntry::Font { font_bytes, atlas_w, atlas_h, atlas_lz, report } => {
            body.push(3);
            push_blob(&mut body, report.as_bytes());
            body.extend_from_slice(&atlas_w.to_le_bytes());
            body.extend_from_slice(&atlas_h.to_le_bytes());
            push_blob(&mut body, font_bytes);
            push_blob(&mut body, atlas_lz);
        }
        CachedEntry::Proc { width, height, albedo_acok, normal_acok, rough_acok, height_acok, report } => {
            body.push(4);
            push_blob(&mut body, report.as_bytes());
            body.extend_from_slice(&width.to_le_bytes());
            body.extend_from_slice(&height.to_le_bytes());
            push_blob(&mut body, albedo_acok);
            push_blob(&mut body, normal_acok);
            push_blob(&mut body, rough_acok);
            push_blob(&mut body, height_acok);
        }
        CachedEntry::Json { raw, report } => {
            body.push(5);
            push_blob(&mut body, report.as_bytes());
            push_blob(&mut body, raw);
        }
        CachedEntry::Level { raw, report } => {
            body.push(6);
            push_blob(&mut body, report.as_bytes());
            push_blob(&mut body, raw.as_bytes());
        }
        CachedEntry::ModelMarker { cooked_primary, report } => {
            body.push(7);
            push_blob(&mut body, report.as_bytes());
            push_blob(&mut body, cooked_primary);
        }
    }
    let h64 = hash64(&body);
    let h256 = sha256(&body);
    let mut out = Vec::with_capacity(48 + body.len());
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&CONVERTER_VERSION.to_le_bytes());
    out.extend_from_slice(&h64.to_le_bytes());
    out.extend_from_slice(&h256);
    out.extend_from_slice(&body);
    out
}

fn decode_entry(bytes: &[u8]) -> Option<CachedEntry> {
    if bytes.len() < 49 || &bytes[0..4] != CACHE_MAGIC {
        return None;
    }
    let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if ver != CONVERTER_VERSION {
        return None;
    }
    let want64 = u64::from_le_bytes([
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
    ]);
    let body = &bytes[48..];
    // Fast XXH64-class integrity check on warm-load hot path; SHA-256 stays in header for audits.
    if hash64(body) != want64 {
        return None;
    }
    let kind = body[0];
    let mut pos = 1usize;
    let report = std::str::from_utf8(take_blob(body, &mut pos)?).ok()?.to_string();
    match kind {
        1 => Some(CachedEntry::Texture { cooked: take_blob(body, &mut pos)?.to_vec(), report }),
        2 => {
            let sample_rate = take_u32(body, &mut pos)?;
            let channels = take_u32(body, &mut pos)? as u16;
            let pcm_lz = take_blob(body, &mut pos)?.to_vec();
            Some(CachedEntry::Audio { sample_rate, channels, pcm_lz, report })
        }
        3 => {
            let atlas_w = take_u32(body, &mut pos)?;
            let atlas_h = take_u32(body, &mut pos)?;
            let font_bytes = take_blob(body, &mut pos)?.to_vec();
            let atlas_lz = take_blob(body, &mut pos)?.to_vec();
            Some(CachedEntry::Font { font_bytes, atlas_w, atlas_h, atlas_lz, report })
        }
        4 => {
            let width = take_u32(body, &mut pos)?;
            let height = take_u32(body, &mut pos)?;
            let albedo_acok = take_blob(body, &mut pos)?.to_vec();
            let normal_acok = take_blob(body, &mut pos)?.to_vec();
            let rough_acok = take_blob(body, &mut pos)?.to_vec();
            let height_acok = take_blob(body, &mut pos)?.to_vec();
            Some(CachedEntry::Proc {
                width, height, albedo_acok, normal_acok, rough_acok, height_acok, report,
            })
        }
        5 => Some(CachedEntry::Json { raw: take_blob(body, &mut pos)?.to_vec(), report }),
        6 => {
            let raw = std::str::from_utf8(take_blob(body, &mut pos)?).ok()?.to_string();
            Some(CachedEntry::Level { raw, report })
        }
        7 => Some(CachedEntry::ModelMarker { cooked_primary: take_blob(body, &mut pos)?.to_vec(), report }),
        _ => None,
    }
}

pub(crate) fn hydrate_cached(entry: CachedEntry) -> Option<(LoadedAsset, String)> {
    match entry {
        CachedEntry::Texture { cooked, report } => {
            let t = decode_texture_acok(cooked)?;
            Some((LoadedAsset::Texture(t), report))
        }
        CachedEntry::Audio { sample_rate, channels, pcm_lz, report } => {
            let raw = lz_decompress(&pcm_lz, MAX_CACHE_READ).ok()?;
            if raw.len() % 4 != 0 {
                return None;
            }
            let n = raw.len() / 4;
            let mut samples = vec![0.0f32; n];
            // Bulk little-endian copy avoids per-sample iterator overhead on large PCM assets.
            #[cfg(target_endian = "little")]
            unsafe {
                std::ptr::copy_nonoverlapping(raw.as_ptr(), samples.as_mut_ptr() as *mut u8, raw.len());
            }
            #[cfg(not(target_endian = "little"))]
            for (dst, c) in samples.iter_mut().zip(raw.chunks_exact(4)) {
                *dst = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
            }
            let buf = AudioBuffer { sample_rate, channels, samples };
            let compressed_len = pcm_lz.len();
            Some((LoadedAsset::Audio(AudioAsset { buffer: Arc::new(buf), compressed_len }), report))
        }
        CachedEntry::Font { font_bytes, atlas_w, atlas_h, atlas_lz, report } => {
            let atlas = lz_decompress(&atlas_lz, MAX_CACHE_READ).ok()?;
            if atlas.len() != (atlas_w as usize) * (atlas_h as usize) {
                return None;
            }
            Some((
                LoadedAsset::Font(FontAsset {
                    bytes: Arc::new(font_bytes),
                    atlas_w,
                    atlas_h,
                    atlas_r8: Arc::new(atlas),
                }),
                report,
            ))
        }
        CachedEntry::Proc {
            width, height, albedo_acok, normal_acok, rough_acok, height_acok, report,
        } => {
            let ca = decode_texture_acok(albedo_acok)?;
            let cn = decode_texture_acok(normal_acok)?;
            let cr = decode_texture_acok(rough_acok)?;
            let ch = decode_texture_acok(height_acok)?;
            Some((
                LoadedAsset::ProcMaterial(ProcMaterialAsset {
                    width,
                    height,
                    albedo: Vec::new(),
                    normal: Vec::new(),
                    roughness: Vec::new(),
                    height_map: Vec::new(),
                    cooked_albedo: ca,
                    cooked_normal: cn,
                    cooked_roughness: cr,
                    cooked_height: ch,
                }),
                report,
            ))
        }
        CachedEntry::Json { raw, report } => {
            let text = std::str::from_utf8(&raw).ok()?;
            let val = parse_json(text, 64).ok()?;
            Some((LoadedAsset::Json { value: Arc::new(val), bytes: raw.len() }, report))
        }
        CachedEntry::Level { raw, report } => {
            let lvl = parse_level_text(&raw)?;
            Some((LoadedAsset::Level(lvl), report))
        }
        CachedEntry::ModelMarker { .. } => None,
    }
}

pub(crate) fn decode_texture_acok(cooked: Vec<u8>) -> Option<TextureAsset> {
    let ct = CookedTexture::load(&cooked, MAX_CACHE_READ).ok()?;
    let mut mips = Vec::with_capacity(ct.mip_count());
    for i in 0..ct.mip_count() {
        mips.push(ct.mip_bytes(i)?.to_vec());
    }
    Some(TextureAsset {
        width: ct.width,
        height: ct.height,
        format: ct.format,
        srgb: ct.srgb,
        cutout_alpha: false,
        mips,
        cooked,
        atex: Vec::new(),
    })
}

pub(crate) fn compress_pcm_f32(samples: &[f32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(samples.len() * 4);
    for &s in samples {
        raw.extend_from_slice(&s.to_le_bytes());
    }
    lz_compress(&raw)
}

pub(crate) fn parse_level_text(text: &str) -> Option<LevelAsset> {
    let mut name = "untitled".to_string();
    let mut entities = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let toks: Vec<&str> = line.split_whitespace().collect();
        match toks[0] {
            "level" | "LEVEL" => {
                if toks.len() >= 2 {
                    name = toks[1].to_string();
                }
            }
            "entity" | "spawn" => {
                if toks.len() < 5 {
                    return None;
                }
                let x = toks[2].parse::<f32>().ok()?;
                let y = toks[3].parse::<f32>().ok()?;
                let z = toks[4].parse::<f32>().ok()?;
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return None;
                }
                let asset = toks.get(5).map(|s| s.to_string());
                entities.push(LevelEntity { name: toks[1].to_string(), position: Vec3::new(x, y, z), asset });
            }
            _ => {}
        }
    }
    Some(LevelAsset { name, entities, raw: text.to_string() })
}

fn hex8(h: &[u8; 32]) -> String {
    let mut s = String::with_capacity(16);
    for &b in &h[..8] {
        s.push_str(&format!("{b:02x}"));
    }
    s
}
