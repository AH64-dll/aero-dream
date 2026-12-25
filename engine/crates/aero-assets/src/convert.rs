//! Asset conversion pipeline: content sniff, decode, BC7/BC5/BC4 + mips, clusters, SDF atlas, cache.
use crate::atlas::bake_font_atlas;
use crate::cache::{compress_pcm_f32, hydrate_cached, parse_level_text, CachedEntry, DiskCache};
use crate::proc_tex::{generate_proc_maps, parse_proc_spec};
use crate::report::format_report;
use crate::sniff::{detect_kind, explain_error};
use crate::types::*;
use aero_codec::{
    decode_hdr, decode_jpeg, decode_ogg_vorbis, decode_png, decode_tga, decode_wav, encode_bc4,
    encode_bc5, encode_bc7, generate_mip_chain, lz_compress, parse_json, sha256, BcFormat, MipKind,
    RgbaImage,
};
use aero_jobs::Pool;
use aero_model::{cook_model, cook_texture, load_gltf, load_obj, read_safe_relative, ImageSource};
use std::path::Path;
use std::sync::Arc;

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;

pub(crate) struct ConvertOutcome {
    pub asset: LoadedAsset,
    pub report: String,
    pub cache_hit: bool,
    pub bytes_fingerprint: [u8; 32],
}

/// Reads a file defensively, retrying if size/mtime changes mid-read.
pub(crate) fn read_stable(path: &Path) -> Result<(Vec<u8>, [u8; 32])> {
    for _ in 0..3 {
        let m1 = std::fs::metadata(path).map_err(|e| {
            AssetError::new(format!("cannot stat '{}': {e}", path.display()), "check file exists")
        })?;
        if m1.len() > MAX_FILE_BYTES {
            return Err(AssetError::new(
                format!("'{}' exceeds 64 MiB limit", path.display()),
                "split or compress the asset below 64 MiB",
            ));
        }
        let data = std::fs::read(path).map_err(|e| {
            AssetError::new(format!("cannot read '{}': {e}", path.display()), "check permissions")
        })?;
        let m2 = std::fs::metadata(path).map_err(|e| {
            AssetError::new(format!("cannot re-stat '{}': {e}", path.display()), "retry after write ends")
        })?;
        if m1.len() == m2.len()
            && m1.modified().ok() == m2.modified().ok()
            && data.len() as u64 == m2.len()
        {
            let fp = sha256(&data);
            return Ok((data, fp));
        }
    }
    Err(AssetError::new(
        format!("'{}' kept changing while being read", path.display()),
        "finish writing the file atomically and reload",
    ))
}

/// Converts `path` using content detection, `pool` for parallel BC/mip encoding, and `cache`.
pub(crate) fn load_and_convert(
    abs_path: &Path,
    rel_path: &str,
    cache: &DiskCache,
    pool: &Pool,
) -> Result<ConvertOutcome> {
    let (bytes, fp) = read_stable(abs_path)?;
    let kind = detect_kind(&bytes)?;
    let cache_key = cache.key_for(rel_path, &bytes, &[]);

    // Non-model types can hydrate straight from cache without touching decoders or BC encoders.
    if !kind.is_model() {
        if let Some(entry) = cache.load(&cache_key) {
            if let Some((asset, report)) = hydrate_cached(entry) {
                return Ok(ConvertOutcome { asset, report, cache_hit: true, bytes_fingerprint: fp });
            }
        }
    }

    let (asset, cached_entry) = match kind {
        AssetKind::Png | AssetKind::Jpg | AssetKind::Hdr | AssetKind::Tga => {
            let tex = convert_texture(rel_path, kind, &bytes, pool)?;
            let report = format_report(rel_path, &LoadedAsset::Texture(tex.clone()));
            let entry = CachedEntry::Texture { cooked: tex.cooked.clone(), report };
            (LoadedAsset::Texture(tex), Some(entry))
        }
        AssetKind::Wav | AssetKind::Ogg => {
            let buf = match kind {
                AssetKind::Wav => decode_wav(&bytes, MAX_DECODED_BYTES)
                    .map_err(|e| explain_error(kind, rel_path, &e.message))?,
                AssetKind::Ogg => decode_ogg_vorbis(&bytes, MAX_DECODED_BYTES)
                    .map_err(|e| explain_error(kind, rel_path, &e.message))?,
                _ => unreachable!(),
            };
            let pcm_lz = compress_pcm_f32(&buf.samples);
            let sr = buf.sample_rate;
            let ch = buf.channels;
            let asset = LoadedAsset::Audio(AudioAsset {
                buffer: Arc::new(buf),
                compressed_len: pcm_lz.len(),
            });
            let report = format_report(rel_path, &asset);
            let entry = CachedEntry::Audio { sample_rate: sr, channels: ch, pcm_lz, report };
            (asset, Some(entry))
        }
        AssetKind::Ttf | AssetKind::Otf => {
            let (aw, ah, atlas) = bake_font_atlas(&bytes, 512, 512, 32).ok_or_else(|| {
                explain_error(kind, rel_path, "invalid SFNT font tables")
            })?;
            let atlas_lz = lz_compress(&atlas);
            let asset = LoadedAsset::Font(FontAsset {
                bytes: Arc::new(bytes.clone()),
                atlas_w: aw,
                atlas_h: ah,
                atlas_r8: Arc::new(atlas),
            });
            let report = format_report(rel_path, &asset);
            let entry = CachedEntry::Font {
                font_bytes: bytes,
                atlas_w: aw,
                atlas_h: ah,
                atlas_lz,
                report,
            };
            (asset, Some(entry))
        }
        AssetKind::ProcMaterial => {
            let text = std::str::from_utf8(&bytes).map_err(|_| {
                explain_error(kind, rel_path, "procedural material file is not UTF-8")
            })?;
            let spec = parse_proc_spec(text)?;
            let maps = generate_proc_maps(&spec);
            let ca = cook_rgba_bc7(maps.width, maps.height, &maps.albedo, true, pool)?;
            let cn = cook_normal_bc5(maps.width, maps.height, &maps.normal, pool)?;
            let cr = cook_gray_bc4(maps.width, maps.height, &maps.roughness, pool)?;
            let ch = cook_gray_bc4(maps.width, maps.height, &maps.height_map, pool)?;
            let pm = ProcMaterialAsset {
                width: maps.width,
                height: maps.height,
                albedo: maps.albedo,
                normal: maps.normal,
                roughness: maps.roughness,
                height_map: maps.height_map,
                cooked_albedo: ca.clone(),
                cooked_normal: cn.clone(),
                cooked_roughness: cr.clone(),
                cooked_height: ch.clone(),
            };
            let asset = LoadedAsset::ProcMaterial(pm);
            let report = format_report(rel_path, &asset);
            let entry = CachedEntry::Proc {
                width: maps.width,
                height: maps.height,
                albedo_acok: ca.cooked,
                normal_acok: cn.cooked,
                rough_acok: cr.cooked,
                height_acok: ch.cooked,
                report,
            };
            (asset, Some(entry))
        }
        AssetKind::Glb | AssetKind::Gltf | AssetKind::Obj => {
            let base = abs_path.parent().unwrap_or_else(|| Path::new("."));
            let mut dep_bytes = Vec::new();
            let model = match kind {
                AssetKind::Glb | AssetKind::Gltf => load_gltf(&bytes, &mut |uri| {
                    let d = read_safe_relative(base, uri)?;
                    dep_bytes.extend_from_slice(&sha256(&d));
                    Ok(d)
                })
                .map_err(|e| explain_error(kind, rel_path, &e.message))?,
                AssetKind::Obj => {
                    let text = std::str::from_utf8(&bytes).map_err(|_| {
                        explain_error(kind, rel_path, "OBJ file is not UTF-8")
                    })?;
                    load_obj(text, &mut |uri| {
                        let d = read_safe_relative(base, uri)?;
                        dep_bytes.extend_from_slice(&sha256(&d));
                        String::from_utf8(d)
                            .map_err(|_| aero_model::ModelError::new("MTL is not UTF-8"))
                    })
                    .map_err(|e| explain_error(kind, rel_path, &e.message))?
                }
                _ => unreachable!(),
            };
            let model_key = cache.key_for(rel_path, &bytes, &dep_bytes);
            let parts = model
                .extract_parts()
                .map_err(|e| explain_error(kind, rel_path, &e.message))?;
            let triangles: usize = parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
            let bone_count = model.all_bone_names().len();
            let mut missing_textures = Vec::new();
            for img in &model.images {
                if let ImageSource::External(uri) = &img.source {
                    if read_safe_relative(base, uri).is_err() {
                        missing_textures.push(uri.clone());
                    }
                }
            }
            let (cooked_primary, cache_hit) = if let Some(CachedEntry::ModelMarker { cooked_primary, .. }) =
                cache.load(&model_key)
            {
                (cooked_primary, true)
            } else {
                let hier = primary_hierarchy(&parts);
                let cooked = cook_model(&hier, true);
                (cooked, false)
            };
            let asset = LoadedAsset::Model(ModelAsset {
                model: Arc::new(model),
                parts: Arc::new(parts),
                cooked_primary: cooked_primary.clone(),
                missing_textures,
                triangles,
                bone_count,
            });
            let report = format_report(rel_path, &asset);
            if !cache_hit {
                let _ = cache.store(&model_key, &CachedEntry::ModelMarker {
                    cooked_primary,
                    report: report.clone(),
                });
            }
            return Ok(ConvertOutcome { asset, report, cache_hit, bytes_fingerprint: fp });
        }
        AssetKind::Json => {
            let text = std::str::from_utf8(&bytes).map_err(|_| {
                explain_error(kind, rel_path, "JSON file is not UTF-8")
            })?;
            let val = parse_json(text, 64).map_err(|e| explain_error(kind, rel_path, &e.message))?;
            let asset = LoadedAsset::Json { value: Arc::new(val), bytes: bytes.len() };
            let report = format_report(rel_path, &asset);
            let entry = CachedEntry::Json { raw: bytes, report };
            (asset, Some(entry))
        }
        AssetKind::Level => {
            let text = std::str::from_utf8(&bytes).map_err(|_| {
                explain_error(kind, rel_path, "level file is not UTF-8")
            })?;
            let lvl = parse_level_text(text).ok_or_else(|| {
                explain_error(kind, rel_path, "malformed entity line")
            })?;
            let asset = LoadedAsset::Level(lvl);
            let report = format_report(rel_path, &asset);
            let entry = CachedEntry::Level { raw: text.to_string(), report };
            (asset, Some(entry))
        }
    };

    let report = format_report(rel_path, &asset);
    if let Some(entry) = cached_entry {
        let _ = cache.store(&cache_key, &entry);
    }
    Ok(ConvertOutcome { asset, report, cache_hit: false, bytes_fingerprint: fp })
}

fn convert_texture(rel_path: &str, kind: AssetKind, bytes: &[u8], pool: &Pool) -> Result<TextureAsset> {
    let img = match kind {
        AssetKind::Png => decode_png(bytes, MAX_DECODED_BYTES)
            .map_err(|e| explain_error(kind, rel_path, &e.message))?,
        AssetKind::Jpg => decode_jpeg(bytes, MAX_DECODED_BYTES)
            .map_err(|e| explain_error(kind, rel_path, &e.message))?,
        AssetKind::Tga => decode_tga(bytes, MAX_DECODED_BYTES)
            .map_err(|e| explain_error(kind, rel_path, &e.message))?,
        AssetKind::Hdr => {
            let hdr = decode_hdr(bytes, MAX_DECODED_BYTES)
                .map_err(|e| explain_error(kind, rel_path, &e.message))?;
            tonemap_hdr_to_rgba8(&hdr)
        }
        _ => unreachable!(),
    };
    let lower = rel_path.to_ascii_lowercase();
    if lower.contains("_n.") || lower.contains("normal") || lower.contains("_norm") {
        cook_normal_bc5(img.width, img.height, &img.pixels, pool)
    } else if lower.contains("_rough") || lower.contains("_metal") || lower.contains("_ao")
        || lower.contains("_height") || lower.contains("_mask")
    {
        let gray: Vec<u8> = img.pixels.chunks_exact(4).map(|p| p[0]).collect();
        cook_gray_bc4(img.width, img.height, &gray, pool)
    } else {
        cook_rgba_bc7(img.width, img.height, &img.pixels, true, pool)
    }
}

fn tonemap_hdr_to_rgba8(hdr: &aero_codec::HdrImage) -> RgbaImage {
    let mut pixels = Vec::with_capacity((hdr.width as usize) * (hdr.height as usize) * 4);
    for p in hdr.pixels.chunks_exact(3) {
        for &c in p {
            let m = (c.max(0.0) / (1.0 + c.max(0.0))).powf(1.0 / 2.2);
            pixels.push((m.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
        pixels.push(255);
    }
    RgbaImage { width: hdr.width, height: hdr.height, pixels }
}

pub(crate) fn cook_rgba_bc7(w: u32, h: u32, rgba: &[u8], srgb: bool, pool: &Pool) -> Result<TextureAsset> {
    let base = RgbaImage { width: w, height: h, pixels: rgba.to_vec() };
    let chain = generate_mip_chain(&base, if srgb { MipKind::ColorSrgb } else { MipKind::Linear });
    let mut mips = Vec::with_capacity(chain.len());
    for mip in &chain {
        let blocks = encode_bc7(mip, pool).map_err(|e| AssetError::new(e.message, "resize image"))?;
        mips.push(blocks);
    }
    let cooked = cook_texture(w, h, Some(BcFormat::Bc7), srgb, &mips, true);
    Ok(TextureAsset { width: w, height: h, format: Some(BcFormat::Bc7), srgb, mips, cooked })
}

pub(crate) fn cook_normal_bc5(w: u32, h: u32, rgba: &[u8], pool: &Pool) -> Result<TextureAsset> {
    let base = RgbaImage { width: w, height: h, pixels: rgba.to_vec() };
    let chain = generate_mip_chain(&base, MipKind::NormalMap);
    let mut mips = Vec::with_capacity(chain.len());
    for mip in &chain {
        let mut rg = Vec::with_capacity((mip.width as usize) * (mip.height as usize) * 2);
        for p in mip.pixels.chunks_exact(4) {
            rg.push(p[0]);
            rg.push(p[1]);
        }
        let blocks = encode_bc5(mip.width, mip.height, &rg, pool)
            .map_err(|e| AssetError::new(e.message, "resize normal map"))?;
        mips.push(blocks);
    }
    let cooked = cook_texture(w, h, Some(BcFormat::Bc5), false, &mips, true);
    Ok(TextureAsset { width: w, height: h, format: Some(BcFormat::Bc5), srgb: false, mips, cooked })
}

pub(crate) fn cook_gray_bc4(w: u32, h: u32, r: &[u8], pool: &Pool) -> Result<TextureAsset> {
    let mut rgba = Vec::with_capacity(r.len() * 4);
    for &v in r {
        rgba.extend_from_slice(&[v, v, v, 255]);
    }
    let base = RgbaImage { width: w, height: h, pixels: rgba };
    let chain = generate_mip_chain(&base, MipKind::Linear);
    let mut mips = Vec::with_capacity(chain.len());
    for mip in &chain {
        let ch: Vec<u8> = mip.pixels.chunks_exact(4).map(|p| p[0]).collect();
        let blocks = encode_bc4(mip.width, mip.height, &ch, pool)
            .map_err(|e| AssetError::new(e.message, "resize mask image"))?;
        mips.push(blocks);
    }
    let cooked = cook_texture(w, h, Some(BcFormat::Bc4), false, &mips, true);
    Ok(TextureAsset { width: w, height: h, format: Some(BcFormat::Bc4), srgb: false, mips, cooked })
}
