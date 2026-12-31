//! Asset conversion pipeline: zero-parse warm manifest, `AMOD` models, `ATEX` textures, BC7/5/4.
use crate::amod::CookedModelData;
use crate::amod_build::cook_full_model;
use crate::atlas::bake_font_atlas;
use crate::cache::{compress_pcm_f32, hydrate_cached, parse_level_text, CachedEntry, DiskCache};
use crate::manifest::{DiskStamp, ManifestEntry, StatManifest};
use crate::proc_tex::{generate_proc_maps, parse_proc_spec};
use crate::report::format_report;
use crate::sniff::{detect_kind, explain_error};
use crate::stream_tex::{encode_atex, ATEX_FLAG_CUTOUT_ALPHA, ATEX_FLAG_NORMAL, ATEX_FLAG_ORM, ATEX_FLAG_SRGB};
use crate::types::*;
use aero_codec::{
    decode_dds, decode_hdr, decode_jpeg, decode_ktx2, decode_ogg_vorbis, decode_png, decode_tga,
    decode_wav, encode_bc4, encode_bc5, encode_bc7, generate_cutout_mip_chain, generate_mip_chain,
    generate_normal_and_orm_mips, lz_compress, parse_json, sha256, BcFormat, MipKind, RgbaImage,
};
use aero_jobs::Pool;
use aero_model::{cook_texture, load_gltf, load_obj, read_safe_relative, ImageSource};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;

pub(crate) struct ConvertOutcome {
    pub asset: LoadedAsset,
    pub report: String,
    pub cache_hit: bool,
    pub bytes_fingerprint: [u8; 32],
    /// Pictures: their `ATEX` file.
    pub file: Option<PathBuf>,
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

/// Converts `path` using warm stat-manifest fast path (zero source reads/parses on warm start).
pub(crate) fn load_and_convert(
    abs_path: &Path,
    rel_path: &str,
    cache: &DiskCache,
    manifest: &Mutex<StatManifest>,
    pool: &Pool,
) -> Result<ConvertOutcome> {
    // Warm-start fast path: check stat metadata only; never read or parse unchanged sources.
    let fresh = {
        let guard = manifest.lock().unwrap();
        guard.check_fresh(rel_path, abs_path).map(|(k, m)| (k.to_string(), m))
    };
    if let Some((key, is_model)) = fresh {
        if is_model {
            if let Some(cooked) = cache.load_amod(&key) {
                let missing_textures: Vec<String> =
                    cooked.missing_textures().into_iter().map(|s| s.to_string()).collect();
                let triangles = cooked.triangle_count as usize;
                let bone_count = cooked.skin_joints().len();
                let asset = LoadedAsset::Model(ModelAsset {
                    key: key.clone(),
                    cooked: Arc::new(cooked),
                    model: None,
                    parts: None,
                    missing_textures,
                    left_out: Vec::new(),
                    triangles,
                    bone_count,
                });
                let report = format_report(rel_path, &asset);
                return Ok(ConvertOutcome {
                    asset,
                    report,
                    cache_hit: true,
                    bytes_fingerprint: [0u8; 32],
                    file: None,
                });
            }
        } else if let Some(entry) = cache.load(&key) {
            if let Some((asset, report)) = hydrate_cached(entry) {
                return Ok(ConvertOutcome {
                    asset,
                    report,
                    cache_hit: true,
                    bytes_fingerprint: [0u8; 32],
                    file: atex_file(cache, &key),
                });
            }
        }
    }

    let src_stamp = DiskStamp::of(abs_path);
    let (bytes, fp) = read_stable(abs_path)?;
    let kind = detect_kind(&bytes)?;
    let cache_key = cache.key_for(rel_path, &bytes, &[]);

    if !kind.is_model() {
        if let Some(entry) = cache.load(&cache_key) {
            if let Some((asset, report)) = hydrate_cached(entry) {
                if let Some(stamp) = src_stamp {
                    manifest.lock().unwrap().insert(
                        rel_path.to_string(),
                        ManifestEntry { stamp, deps: Vec::new(), cache_key: cache_key.clone(), is_model: false },
                    );
                }
                let file = atex_file(cache, &cache_key);
                return Ok(ConvertOutcome { asset, report, cache_hit: true, bytes_fingerprint: fp, file });
            }
        }
    }

    let (asset, cached_entry) = match kind {
        AssetKind::Png | AssetKind::Jpg | AssetKind::Hdr | AssetKind::Tga
        | AssetKind::Dds | AssetKind::Ktx2 => {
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
        AssetKind::Glb | AssetKind::Gltf | AssetKind::Obj | AssetKind::Shape => {
            let base = abs_path.parent().unwrap_or_else(|| Path::new("."));
            let mut dep_bytes = Vec::new();
            let mut dep_stamps = Vec::new();
            let model = match kind {
                AssetKind::Glb | AssetKind::Gltf => load_gltf(&bytes, &mut |uri| {
                    let d = read_safe_relative(base, uri)?;
                    dep_bytes.extend_from_slice(&sha256(&d));
                    if let Some(ds) = DiskStamp::of(&base.join(uri)) {
                        dep_stamps.push((uri.to_string(), ds));
                    }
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
                        if let Some(ds) = DiskStamp::of(&base.join(uri)) {
                            dep_stamps.push((uri.to_string(), ds));
                        }
                        String::from_utf8(d)
                            .map_err(|_| aero_model::ModelError::new("MTL is not UTF-8"))
                    })
                    .map_err(|e| explain_error(kind, rel_path, &e.message))?
                }
                AssetKind::Shape => {
                    let text = std::str::from_utf8(&bytes).map_err(|_| explain_error(kind, rel_path, "not UTF-8"))?;
                    let made = aero_shape::eval_named(text).map_err(|e| explain_error(kind, rel_path, &e.to_string()))?;
                    crate::shape::model(&made).map_err(|e| explain_error(kind, rel_path, &e))?
                }
                _ => unreachable!(),
            };
            // Pictures next to it count too: when one is saved again, the model's materials change.
            for image in &model.images {
                let ImageSource::External(uri) = &image.source else { continue };
                if let Ok(d) = read_safe_relative(base, uri) {
                    dep_bytes.extend_from_slice(&sha256(&d));
                }
                if let Some(ds) = DiskStamp::of(&base.join(uri)) {
                    dep_stamps.push((uri.clone(), ds));
                }
            }
            let model_key = cache.key_for(rel_path, &bytes, &dep_bytes);
            if let Some(cooked) = cache.load_amod(&model_key) {
                let missing_textures: Vec<String> =
                    cooked.missing_textures().into_iter().map(|s| s.to_string()).collect();
                let triangles = cooked.triangle_count as usize;
                let bone_count = cooked.skin_joints().len();
                let asset = LoadedAsset::Model(ModelAsset {
                    key: model_key.clone(),
                    cooked: Arc::new(cooked),
                    model: None,
                    parts: None,
                    missing_textures,
                    left_out: Vec::new(),
                    triangles,
                    bone_count,
                });
                let report = format_report(rel_path, &asset);
                if let Some(stamp) = src_stamp {
                    manifest.lock().unwrap().insert(
                        rel_path.to_string(),
                        ManifestEntry { stamp, deps: dep_stamps, cache_key: model_key.clone(), is_model: true },
                    );
                }
                return Ok(ConvertOutcome { asset, report, cache_hit: true, bytes_fingerprint: fp, file: None });
            }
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
            let cooked: CookedModelData = cook_full_model(&model, &parts, &missing_textures, pool)?;
            let _ = cache.store_amod(&model_key, cooked.raw_bytes());
            if let Some(stamp) = src_stamp {
                manifest.lock().unwrap().insert(
                    rel_path.to_string(),
                    ManifestEntry { stamp, deps: dep_stamps, cache_key: model_key.clone(), is_model: true },
                );
            }
            let asset = LoadedAsset::Model(ModelAsset {
                key: model_key.clone(),
                cooked: Arc::new(cooked),
                model: Some(Arc::new(model)),
                parts: Some(Arc::new(parts)),
                missing_textures,
                left_out: if matches!(kind, AssetKind::Glb | AssetKind::Gltf) { aero_model::left_out(&bytes) } else { Vec::new() },
                triangles,
                bone_count,
            });
            let report = format_report(rel_path, &asset);
            return Ok(ConvertOutcome { asset, report, cache_hit: false, bytes_fingerprint: fp, file: None });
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
    if let LoadedAsset::Texture(ref t) = asset {
        if !t.atex.is_empty() {
            let _ = cache.store_atex(&cache_key, &t.atex);
        }
    }
    if let Some(entry) = cached_entry {
        let _ = cache.store(&cache_key, &entry);
    }
    let file = atex_file(cache, &cache_key);
    if let Some(stamp) = src_stamp {
        manifest.lock().unwrap().insert(
            rel_path.to_string(),
            ManifestEntry { stamp, deps: Vec::new(), cache_key, is_model: false },
        );
    }
    Ok(ConvertOutcome { asset, report, cache_hit: false, bytes_fingerprint: fp, file })
}

fn atex_file(cache: &DiskCache, key: &str) -> Option<PathBuf> {
    Some(cache.atex_path(key)).filter(|p| p.is_file())
}

fn has_cutout_alpha(img: &RgbaImage) -> bool {
    let n = (img.width as usize) * (img.height as usize);
    if n == 0 {
        return false;
    }
    let (mut zero, mut full, mut mid) = (0usize, 0usize, 0usize);
    for p in img.pixels.chunks_exact(4) {
        let a = p[3];
        if a < 16 { zero += 1; } else if a > 240 { full += 1; } else { mid += 1; }
    }
    zero * 20 >= n && full * 20 >= n && mid * 6 < n
}

fn convert_texture(rel_path: &str, kind: AssetKind, bytes: &[u8], pool: &Pool) -> Result<TextureAsset> {
    if matches!(kind, AssetKind::Dds | AssetKind::Ktx2) {
        let ct = match kind {
            AssetKind::Dds => decode_dds(bytes, MAX_DECODED_BYTES),
            _ => decode_ktx2(bytes, MAX_DECODED_BYTES),
        }
        .map_err(|e| explain_error(kind, rel_path, &e.to_string()))?;
        let flags = if ct.srgb { ATEX_FLAG_SRGB } else { 0 };
        let cooked = cook_texture(ct.width, ct.height, ct.format, ct.srgb, &ct.mips, true);
        let atex = encode_atex(ct.width, ct.height, ct.format, flags, &ct.mips);
        return Ok(TextureAsset {
            width: ct.width,
            height: ct.height,
            format: ct.format,
            srgb: ct.srgb,
            cutout_alpha: false,
            mips: ct.mips,
            cooked,
            atex,
        });
    }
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
    if lower.contains("_orm") || lower.contains("_arm") || lower.contains("metallicroughness")
        || lower.contains("occlusionroughness")
    {
        cook_orm_bc7(img.width, img.height, &img.pixels, pool)
    } else if lower.contains("_n.") || lower.contains("normal") || lower.contains("_norm") {
        cook_normal_bc5(img.width, img.height, &img.pixels, pool)
    } else if lower.contains("_rough") || lower.contains("_metal") || lower.contains("_ao")
        || lower.contains("_height") || lower.contains("_mask")
    {
        let gray: Vec<u8> = img.pixels.chunks_exact(4).map(|p| p[0]).collect();
        cook_gray_bc4(img.width, img.height, &gray, pool)
    } else if has_cutout_alpha(&img) {
        cook_cutout_bc7(img.width, img.height, &img.pixels, 0.5, pool)
    } else {
        cook_rgba_bc7(img.width, img.height, &img.pixels, true, pool)
    }
}

/// Cooks matched normal (BC5) and ORM (BC7) maps together with Toksvig roughness mip growth.
pub fn cook_normal_and_orm(
    w: u32,
    h: u32,
    normal_rgba: &[u8],
    orm_rgba: &[u8],
    pool: &Pool,
) -> Result<(TextureAsset, TextureAsset)> {
    let n_base = RgbaImage { width: w, height: h, pixels: normal_rgba.to_vec() };
    let o_base = RgbaImage { width: w, height: h, pixels: orm_rgba.to_vec() };
    let (n_chain, o_chain) = generate_normal_and_orm_mips(&n_base, &o_base);
    let mut n_mips = Vec::with_capacity(n_chain.len());
    for mip in &n_chain {
        let mut rg = Vec::with_capacity((mip.width as usize) * (mip.height as usize) * 2);
        for p in mip.pixels.chunks_exact(4) {
            rg.push(p[0]);
            rg.push(p[1]);
        }
        n_mips.push(encode_bc5(mip.width, mip.height, &rg, pool).map_err(|e| AssetError::new(e.message, "resize"))?);
    }
    let mut o_mips = Vec::with_capacity(o_chain.len());
    for mip in &o_chain {
        o_mips.push(encode_bc7(mip, pool).map_err(|e| AssetError::new(e.message, "resize"))?);
    }
    let n_cooked = cook_texture(w, h, Some(BcFormat::Bc5), false, &n_mips, true);
    let n_atex = encode_atex(w, h, Some(BcFormat::Bc5), ATEX_FLAG_NORMAL, &n_mips);
    let o_cooked = cook_texture(w, h, Some(BcFormat::Bc7), false, &o_mips, true);
    let o_atex = encode_atex(w, h, Some(BcFormat::Bc7), ATEX_FLAG_ORM, &o_mips);
    Ok((
        TextureAsset { width: w, height: h, format: Some(BcFormat::Bc5), srgb: false, cutout_alpha: false, mips: n_mips, cooked: n_cooked, atex: n_atex },
        TextureAsset { width: w, height: h, format: Some(BcFormat::Bc7), srgb: false, cutout_alpha: false, mips: o_mips, cooked: o_cooked, atex: o_atex },
    ))
}

/// The `ATEX` files of a colour, a normal and a surface picture of one size, in blocks that the GPU reads. Where alpha
/// has to stay above `cutoff`, holes stay as large as they are when the picture gets smaller.
pub fn cook_picture_set(w: u32, h: u32, [color, normal, surface]: [Vec<u8>; 3], cutoff: Option<f32>, pool: &Pool) -> Result<[Vec<u8>; 3]> {
    let picture = |pixels| RgbaImage { width: w, height: h, pixels };
    let trouble = |e: aero_codec::CodecError| AssetError::new(e.message, "this is a bug");
    let bc7 = |chain: &[RgbaImage]| chain.iter().map(|m| encode_bc7(m, pool)).collect::<std::result::Result<Vec<_>, _>>().map_err(trouble);
    let color = picture(color);
    let (chain, flags) = match cutoff {
        Some(cutoff) => (generate_cutout_mip_chain(&color, cutoff), ATEX_FLAG_SRGB | ATEX_FLAG_CUTOUT_ALPHA),
        None => (generate_mip_chain(&color, MipKind::ColorSrgb), ATEX_FLAG_SRGB),
    };
    let color = encode_atex(w, h, Some(BcFormat::Bc7), flags, &bc7(&chain)?);
    let (normals, surfaces) = generate_normal_and_orm_mips(&picture(normal), &picture(surface));
    let two = |m: &RgbaImage| {
        let list: Vec<u8> = m.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1]]).collect();
        encode_bc5(m.width, m.height, &list, pool)
    };
    let normals = normals.iter().map(two).collect::<std::result::Result<Vec<_>, _>>().map_err(trouble)?;
    let normal = encode_atex(w, h, Some(BcFormat::Bc5), ATEX_FLAG_NORMAL, &normals);
    Ok([color, normal, encode_atex(w, h, Some(BcFormat::Bc7), ATEX_FLAG_ORM, &bc7(&surfaces)?)])
}

fn cook_bc7_from_chain(
    w: u32, h: u32, chain: &[RgbaImage], srgb: bool, cutout: bool, flags: u32, pool: &Pool,
) -> Result<TextureAsset> {
    let mut mips = Vec::with_capacity(chain.len());
    for mip in chain {
        mips.push(encode_bc7(mip, pool).map_err(|e| AssetError::new(e.message, "resize image"))?);
    }
    let cooked = cook_texture(w, h, Some(BcFormat::Bc7), srgb, &mips, true);
    let atex = encode_atex(w, h, Some(BcFormat::Bc7), flags, &mips);
    Ok(TextureAsset { width: w, height: h, format: Some(BcFormat::Bc7), srgb, cutout_alpha: cutout, mips, cooked, atex })
}

pub(crate) fn cook_orm_bc7(w: u32, h: u32, rgba: &[u8], pool: &Pool) -> Result<TextureAsset> {
    let chain = generate_mip_chain(&RgbaImage { width: w, height: h, pixels: rgba.to_vec() }, MipKind::Linear);
    cook_bc7_from_chain(w, h, &chain, false, false, ATEX_FLAG_ORM, pool)
}

pub(crate) fn cook_cutout_bc7(w: u32, h: u32, rgba: &[u8], cutoff: f32, pool: &Pool) -> Result<TextureAsset> {
    let chain = generate_cutout_mip_chain(&RgbaImage { width: w, height: h, pixels: rgba.to_vec() }, cutoff);
    cook_bc7_from_chain(w, h, &chain, true, true, ATEX_FLAG_SRGB | ATEX_FLAG_CUTOUT_ALPHA, pool)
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
    let kind = if srgb { MipKind::ColorSrgb } else { MipKind::Linear };
    let chain = generate_mip_chain(&RgbaImage { width: w, height: h, pixels: rgba.to_vec() }, kind);
    cook_bc7_from_chain(w, h, &chain, srgb, false, if srgb { ATEX_FLAG_SRGB } else { 0 }, pool)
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
    let atex = encode_atex(w, h, Some(BcFormat::Bc5), ATEX_FLAG_NORMAL, &mips);
    Ok(TextureAsset { width: w, height: h, format: Some(BcFormat::Bc5), srgb: false, cutout_alpha: false, mips, cooked, atex })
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
    let atex = encode_atex(w, h, Some(BcFormat::Bc4), 0, &mips);
    Ok(TextureAsset { width: w, height: h, format: Some(BcFormat::Bc4), srgb: false, cutout_alpha: false, mips, cooked, atex })
}
