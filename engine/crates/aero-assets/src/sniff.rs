//! Content-based format detection (never trusts file extensions) and actionable errors.
use crate::types::{AssetError, AssetKind, Result};

/// Detects asset type strictly from magic bytes or parsed structure, ignoring filename extension.
pub fn detect_kind(bytes: &[u8]) -> Result<AssetKind> {
    if bytes.is_empty() {
        return Err(AssetError::new(
            "file is empty (0 bytes)",
            "restore or regenerate the asset file before loading",
        ));
    }
    // Binary signatures first.
    if bytes.len() >= 12 && &bytes[0..4] == b"glTF" && u32::from_le_bytes(
        [bytes[4], bytes[5], bytes[6], bytes[7]],
    ) == 2 {
        return Ok(AssetKind::Glb);
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return Ok(AssetKind::Png);
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Ok(AssetKind::Jpg);
    }
    if bytes.starts_with(b"#?RADIANCE") || bytes.starts_with(b"#?RGBE") {
        return Ok(AssetKind::Hdr);
    }
    if bytes.len() >= 128 && &bytes[0..4] == b"DDS " {
        return Ok(AssetKind::Dds);
    }
    if bytes.len() >= 80
        && bytes[0..12] == [0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A]
    {
        return Ok(AssetKind::Ktx2);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Ok(AssetKind::Wav);
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"OggS" {
        return Ok(AssetKind::Ogg);
    }
    if bytes.len() >= 4 {
        let sig = &bytes[0..4];
        if sig == b"\x00\x01\x00\x00" || sig == b"true" || sig == b"ttcf" {
            return Ok(AssetKind::Ttf);
        }
        if sig == b"OTTO" {
            return Ok(AssetKind::Otf);
        }
    }
    // Check TGA header heuristically before text fallback (TGA lacks magic bytes).
    if looks_like_tga(bytes) {
        return Ok(AssetKind::Tga);
    }
    // Text-based formats.
    if let Ok(text) = std::str::from_utf8(bytes) {
        let trimmed = text.trim_start_matches('\u{feff}').trim_start();
        if trimmed.is_empty() {
            return Err(AssetError::new(
                "text file contains only whitespace",
                "add valid JSON, OBJ, level, or procedural material content",
            ));
        }
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            if let Ok(val) = aero_codec::parse_json(trimmed, 64) {
                if val.get("asset").and_then(|a| a.get("version")).is_some()
                    && (val.get("meshes").is_some()
                        || val.get("nodes").is_some()
                        || val.get("scenes").is_some()
                        || val.get("buffers").is_some())
                {
                    return Ok(AssetKind::Gltf);
                }
                return Ok(AssetKind::Json);
            }
            return Err(AssetError::new(
                "file starts like JSON/glTF but failed to parse",
                "fix JSON syntax (quotes, commas, brackets) and retry",
            ));
        }
        if aero_shape::is_shape(trimmed) {
            return Ok(AssetKind::Shape);
        }
        if looks_like_proc_material(trimmed) {
            return Ok(AssetKind::ProcMaterial);
        }
        if looks_like_level(trimmed) {
            return Ok(AssetKind::Level);
        }
        if looks_like_obj(trimmed) {
            return Ok(AssetKind::Obj);
        }
    }
    Err(AssetError::new(
        format!("unrecognized file format ({} bytes)", bytes.len()),
        "use a supported format (glb/gltf/obj/shape, png/jpg/hdr/tga, wav/ogg, ttf/otf, proc, json, level)",
    ))
}

fn looks_like_tga(b: &[u8]) -> bool {
    if b.len() < 18 {
        return false;
    }
    let cmap = b[1];
    let img_type = b[2];
    let w = u16::from_le_bytes([b[12], b[13]]);
    let h = u16::from_le_bytes([b[14], b[15]]);
    let bpp = b[16];
    let desc = b[17];
    let valid_type = matches!(img_type, 1 | 2 | 3 | 9 | 10 | 11);
    let valid_bpp = matches!(bpp, 8 | 15 | 16 | 24 | 32);
    let valid_cmap = cmap <= 1;
    let valid_desc = (desc & 0xC0) == 0;
    if !valid_type || !valid_bpp || !valid_cmap || !valid_desc || w == 0 || h == 0 {
        return false;
    }
    if w > 16384 || h > 16384 {
        return false;
    }
    // Avoid mistaking plain ASCII text for TGA (ASCII rarely matches binary TGA headers).
    let text_like = b
        .iter()
        .take(64)
        .all(|&x| x == b'\n' || x == b'\r' || x == b'\t' || (32..=126).contains(&x));
    if text_like {
        return false;
    }
    true
}

fn looks_like_proc_material(s: &str) -> bool {
    let mut lines = s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let Some(first) = lines.next() else {
        return false;
    };
    let head = first.to_ascii_lowercase();
    if head.starts_with("proc") || head.starts_with("material") {
        return true;
    }
    for key in ["pattern=", "pattern ", "noise", "bricks", "planks", "stone", "scratches", "moss", "rust"] {
        if head.starts_with(key) {
            return true;
        }
    }
    false
}

fn looks_like_level(s: &str) -> bool {
    let mut seen_header = false;
    let mut seen_entity = false;
    for raw in s.lines().take(32) {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let mut it = l.split_whitespace();
        match it.next() {
            Some("level") | Some("LEVEL") => seen_header = true,
            Some("entity") | Some("spawn") => seen_entity = true,
            _ => {}
        }
    }
    seen_header || seen_entity
}

fn looks_like_obj(s: &str) -> bool {
    let mut verts = 0usize;
    let mut faces = 0usize;
    let mut meta = 0usize;
    for raw in s.lines().take(128) {
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with("v ") {
            verts += 1;
        } else if l.starts_with("f ") {
            faces += 1;
        } else if l.starts_with("mtllib ") || l.starts_with("usemtl ") || l.starts_with("vn ")
            || l.starts_with("vt ") || l.starts_with("o ") || l.starts_with("g ")
        {
            meta += 1;
        }
    }
    (verts >= 1 && (faces >= 1 || meta >= 1)) || (verts >= 3)
}

/// Converts a decoder error string into an actionable `AssetError` with a fix suggestion.
pub fn explain_error(kind: AssetKind, path_label: &str, detail: &str) -> AssetError {
    let hint = match kind {
        AssetKind::Png => "re-export as valid 8/16-bit PNG (non-truncated IDAT and CRC)",
        AssetKind::Jpg => "re-export as baseline or progressive JPEG (no CMYK/corrupt SOS)",
        AssetKind::Hdr => "re-export as Radiance RGBE .hdr starting with #?RADIANCE",
        AssetKind::Dds => "export DDS as DX9 DXT1/DXT5/BC4U/BC5U or DX10 BC1-BC7 2D texture",
        AssetKind::Ktx2 => "export KTX2 2D texture with supercompression 0 and BC1-BC7/RGBA8 format",
        AssetKind::Tga => "re-export as uncompressed or RLE 8/24/32-bit TGA",
        AssetKind::Wav => "re-export as PCM 8/16/24/32-bit or IEEE float WAV",
        AssetKind::Ogg => "re-encode as valid Ogg Vorbis audio stream",
        AssetKind::Glb | AssetKind::Gltf => "re-export glTF 2.0 with valid buffers, accessors, and URIs",
        AssetKind::Shape => "see 'help shape'",
        AssetKind::Obj => "check OBJ vertex/face indices and relative mtllib path",
        AssetKind::Ttf | AssetKind::Otf => "provide a complete SFNT TTF/OTF font with head/hhea/maxp/cmap",
        AssetKind::ProcMaterial => "check pattern name (noise/bricks/planks/stone/scratches/moss/rust)",
        AssetKind::Json => "validate JSON syntax and nesting depth (max 64)",
        AssetKind::Level => "use 'level <name>' and 'entity <name> <x> <y> <z> [asset]' lines",
    };
    AssetError::new(format!("{path_label} ({}): {detail}", kind.as_str()), hint)
}
