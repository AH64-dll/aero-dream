//! Bakes 8-direction ortho impostor atlases (albedo+alpha, object-space normal+depth) directly from
//! the engine's own 3D tree models so far forests match near trees seamlessly.
use crate::plant_atlas::{build_foliage_pixels, FoliagePixels};
use crate::Result;
use aero_assets::stream_tex::{encode_atex, AtexHeader, ATEX_FLAG_CUTOUT_ALPHA, ATEX_FLAG_SRGB};
use aero_assets::{CookedModelData, DiskCache};
use aero_codec::{generate_cutout_mip_chain, generate_mip_chain, MipKind, RgbaImage};
use aero_gpu::{Commands, Image, ImageDesc};
use aero_math::{cos, sin, Vec3, TAU};
use std::path::{Path, PathBuf};

pub const IMP_VER: u32 = 12;
pub const IMP_DIRS: usize = 8;
pub const IMP_SPECIES: usize = 6;
pub const IMP_CELL: usize = 128;
/// Trees are drawn at twice that size first.
const FINE: usize = IMP_CELL * 2;
pub const IMP_ATLAS_W: usize = IMP_DIRS * IMP_CELL; // 1024
pub const IMP_ATLAS_H: usize = 8 * IMP_CELL;        // 1024 (power-of-two; rows 0..6 used)

/// Canonical species ordering for impostor atlas rows.
pub const IMP_NAMES: [&str; IMP_SPECIES] = ["pine", "oak", "birch", "spruce", "palm", "dead"];

/// Per-species ortho framing bounds stored alongside the impostor atlas.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ImpostorFrame {
    pub half_w: f32,
    pub min_y: f32,
    pub max_y: f32,
    pub row: f32,
}

/// Cached paths `[albedo, normal]` and framing bounds for all 6 impostor species.
pub struct ImpostorAtlas {
    pub color: PathBuf,
    pub normal: PathBuf,
    pub frames: [ImpostorFrame; IMP_SPECIES],
}

fn lin_to_srgb_u8(v: f32) -> u8 {
    let x = v.clamp(0.0, 1.0);
    let s = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * aero_math::powf(x, 1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

fn dilate_rgba(rgba: &mut [u8], w: usize, h: usize, passes: usize) {
    let mut tmp = rgba.to_vec();
    for _ in 0..passes {
        tmp.copy_from_slice(rgba);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                if tmp[i + 3] > 24 {
                    continue;
                }
                let (mut r, mut g, mut b, mut cnt) = (0u32, 0u32, 0u32, 0u32);
                for dy in -1isize..=1 {
                    let ny = y as isize + dy;
                    if ny < 0 || ny >= h as isize { continue; }
                    for dx in -1isize..=1 {
                        let nx = x as isize + dx;
                        if nx < 0 || nx >= w as isize { continue; }
                        let ni = (ny as usize * w + nx as usize) * 4;
                        if tmp[ni + 3] > 24 {
                            r += tmp[ni] as u32;
                            g += tmp[ni + 1] as u32;
                            b += tmp[ni + 2] as u32;
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 {
                    rgba[i] = (r / cnt) as u8;
                    rgba[i + 1] = (g / cnt) as u8;
                    rgba[i + 2] = (b / cnt) as u8;
                }
            }
        }
    }
}

/// Software-rasterizes one cooked tree model into an 8-direction row inside `(col_out, norm_out)`.
#[allow(clippy::too_many_arguments)]
fn raster_species(
    cooked: &CookedModelData,
    foliage: &FoliagePixels,
    row: usize,
    is_birch: bool,
    col_out: &mut [u8],
    norm_out: &mut [u8],
) -> ImpostorFrame {
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    let mut max_r = 0.5f32;
    let verts = cooked.vertices();
    for v in verts {
        min_y = min_y.min(v.position.y);
        max_y = max_y.max(v.position.y);
        max_r = max_r.max((v.position.x * v.position.x + v.position.z * v.position.z).sqrt());
    }
    if !min_y.is_finite() || max_y <= min_y + 0.1 {
        return ImpostorFrame { half_w: 3.0, min_y: 0.0, max_y: 8.0, row: row as f32 };
    }
    let min_y = min_y.max(-0.2);
    let height = (max_y - min_y).max(1.0);
    let half_w = (max_r * 1.08).max(height * 0.25);
    let mid_y = (min_y + max_y) * 0.5;
    let half_h = height * 0.54;
    let colors = cooked.colors();
    let mats = cooked.materials();
    let clusters = cooked.clusters();
    let corners = cooked.corners();
    let tris = cooked.triangles();

    let mut depth = vec![f32::MAX; FINE * FINE];
    let mut cell_c = vec![[0u8; 4]; FINE * FINE];
    let mut cell_n = vec![[128u8, 128, 255, 0]; FINE * FINE];

    for dir_i in 0..IMP_DIRS {
        depth.fill(f32::MAX);
        cell_c.fill([0u8; 4]);
        cell_n.fill([128u8, 128, 255, 0]);
        let yaw = dir_i as f32 / IMP_DIRS as f32 * TAU;
        // Camera looks from direction `(sin(yaw), 0, cos(yaw))` toward origin.
        let right = Vec3::new(cos(yaw), 0.0, -sin(yaw));
        let fwd = Vec3::new(-sin(yaw), 0.0, -cos(yaw));
        let up = Vec3::Y;

        for part in cooked.parts() {
            let mat = mats.get(part.material_index as usize).copied().unwrap_or_default();
            let mat_name = cooked.string(mat.name);
            let is_leaf = mat.waxy > 0.35 || mat_name.contains("leaf") || mat_name.contains("needle") || mat_name.contains("frond")
                || mat_name.contains("canopy") || mat_name.contains("foliage") || mat.alpha_mode == 1;
            // Pictures of bark are a third as bright as white, that of birches almost white.
            let bright = if is_birch { 0.85 } else { 0.30 };
            let bark_col = [mat.base_color[0] * bright, mat.base_color[1] * bright, mat.base_color[2] * bright];
            let leaf_tint = [mat.base_color[0].sqrt(), mat.base_color[1].sqrt(), mat.base_color[2].sqrt()];
            let p_clusters = &clusters[part.cluster_first as usize..(part.cluster_first + part.cluster_count) as usize];
            for cl in p_clusters.iter().filter(|c| c.own_error == 0.0) {
                for t in 0..cl.triangles {
                    let packed = tris[(cl.first_triangle + t) as usize];
                    let i0 = corners[(cl.first_vertex + (packed & 255)) as usize] as usize;
                    let i1 = corners[(cl.first_vertex + ((packed >> 8) & 255)) as usize] as usize;
                    let i2 = corners[(cl.first_vertex + ((packed >> 16) & 255)) as usize] as usize;
                    let v0 = verts[i0];
                    let v1 = verts[i1];
                    let v2 = verts[i2];
                    let c0 = colors.get(i0).copied().unwrap_or([255; 4]);
                    let c1 = colors.get(i1).copied().unwrap_or([255; 4]);
                    let c2 = colors.get(i2).copied().unwrap_or([255; 4]);
                    let n0 = aero_cluster::unfold(v0.normal);
                    let n1 = aero_cluster::unfold(v1.normal);
                    let n2 = aero_cluster::unfold(v2.normal);
                    let proj = |p: Vec3| -> (f32, f32, f32) {
                        let px = (p.dot(right) / half_w * 0.5 + 0.5) * FINE as f32;
                        let py = (0.5 - (p.y - mid_y) / (half_h * 2.0)) * FINE as f32;
                        let pz = p.dot(fwd);
                        (px, py, pz)
                    };
                    let (ax, ay, az) = proj(v0.position);
                    let (bx, by, bz) = proj(v1.position);
                    let (cx, cy, cz) = proj(v2.position);
                    let area = (bx - ax) * (cy - ay) - (by - ay) * (cx - ax);
                    if area.abs() < 1e-4 {
                        continue;
                    }
                    let inv_a = 1.0 / area;
                    let min_x = (ax.min(bx).min(cx).floor() as isize).max(0) as usize;
                    let max_x = (ax.max(bx).max(cx).ceil() as isize).min(FINE as isize - 1) as usize;
                    let min_y_p = (ay.min(by).min(cy).floor() as isize).max(0) as usize;
                    let max_y_p = (ay.max(by).max(cy).ceil() as isize).min(FINE as isize - 1) as usize;
                    for py in min_y_p..=max_y_p {
                        let sy = py as f32 + 0.5;
                        for px in min_x..=max_x {
                            let sx = px as f32 + 0.5;
                            let w0 = ((bx - sx) * (cy - sy) - (by - sy) * (cx - sx)) * inv_a;
                            let w1 = ((cx - sx) * (ay - sy) - (cy - sy) * (ax - sx)) * inv_a;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -0.02 || w1 < -0.02 || w2 < -0.02 {
                                continue;
                            }
                            let z = w0 * az + w1 * bz + w2 * cz;
                            let di = py * FINE + px;
                            if z >= depth[di] {
                                continue;
                            }
                            let ao_r = (w0 * c0[0] as f32 + w1 * c1[0] as f32 + w2 * c2[0] as f32) / 255.0;
                            let ao_g = (w0 * c0[1] as f32 + w1 * c1[1] as f32 + w2 * c2[1] as f32) / 255.0;
                            let ao_b = (w0 * c0[2] as f32 + w1 * c1[2] as f32 + w2 * c2[2] as f32) / 255.0;
                            let (rgb, alpha) = if is_leaf {
                                let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                                let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                                let (tex_c, _) = foliage.sample(u, v);
                                if tex_c[3] < 0.36 {
                                    continue;
                                }
                                ([
                                    tex_c[0] * leaf_tint[0] * ao_r.sqrt(),
                                    tex_c[1] * leaf_tint[1] * ao_g.sqrt(),
                                    tex_c[2] * leaf_tint[2] * ao_b.sqrt(),
                                ], tex_c[3])
                            } else {
                                ([bark_col[0] * ao_r, bark_col[1] * ao_g, bark_col[2] * ao_b], 1.0)
                            };
                            let n = (n0 * w0 + n1 * w1 + n2 * w2).normalize_or(up);
                            depth[di] = z;
                            // Stored as linear sRGB from atlas sample (if leaf) or linear bark.
                            cell_c[di] = if is_leaf {
                                [
                                    (rgb[0].clamp(0.0, 1.0) * 255.0) as u8,
                                    (rgb[1].clamp(0.0, 1.0) * 255.0) as u8,
                                    (rgb[2].clamp(0.0, 1.0) * 255.0) as u8,
                                    (alpha.clamp(0.0, 1.0) * 255.0) as u8,
                                ]
                            } else {
                                [lin_to_srgb_u8(rgb[0]), lin_to_srgb_u8(rgb[1]), lin_to_srgb_u8(rgb[2]), 255]
                            };
                            let zn = ((-z / half_w.max(1.0)) * 0.5 + 0.5).clamp(0.0, 1.0);
                            cell_n[di] = [
                                (n.x * 127.5 + 127.5).clamp(0.0, 255.0) as u8,
                                (n.y * 127.5 + 127.5).clamp(0.0, 255.0) as u8,
                                (n.z * 127.5 + 127.5).clamp(0.0, 255.0) as u8,
                                (zn * 255.0) as u8,
                            ];
                        }
                    }
                }
            }
        }
        let open = how_open(&depth, half_w);
        for py in 0..IMP_CELL {
            for px in 0..IMP_CELL {
                let di = ((row * IMP_CELL + py) * IMP_ATLAS_W + dir_i * IMP_CELL + px) * 4;
                let four = [0, 1, FINE, FINE + 1].map(|k| py * 2 * FINE + px * 2 + k);
                let seen = four.iter().filter(|&&i| cell_c[i][3] > 0).count();
                if seen == 0 {
                    norm_out[di..di + 4].copy_from_slice(&[128, 128, 255, 0]);
                    continue;
                }
                for k in 0..4 {
                    let mean = |of: &dyn Fn(usize) -> f32| four.iter().filter(|&&i| cell_c[i][3] > 0).map(|&i| of(i)).sum::<f32>() / seen as f32;
                    // The pictures are in sRGB, where the root of light is about right.
                    col_out[di + k] = if k == 3 { (seen * 255 / 4) as u8 } else { mean(&|i| cell_c[i][k] as f32 * open[i].sqrt()) as u8 };
                    norm_out[di + k] = mean(&|i| cell_n[i][k] as f32) as u8;
                }
            }
        }
    }
    ImpostorFrame { half_w, min_y, max_y, row: row as f32 }
}

/// How much light gets to each dot of a baked tree: less the deeper it lies behind what is around it.
fn how_open(depth: &[f32], half_w: f32) -> Vec<f32> {
    const FAR: isize = 14;
    (0..FINE * FINE)
        .map(|i| {
            if depth[i] == f32::MAX { return 1.0; }
            let (x, y) = ((i % FINE) as isize, (i / FINE) as isize);
            let (mut sum, mut count) = (0.0, 0.0);
            for dy in (-FAR..=FAR).step_by(3) {
                for dx in (-FAR..=FAR).step_by(3) {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= FINE as isize || ny >= FINE as isize { continue; }
                    count += 1.0;
                    let other = depth[ny as usize * FINE + nx as usize];
                    if other != f32::MAX { sum += ((depth[i] - other) / half_w * 2.2).clamp(-0.15, 1.0); }
                }
            }
            (1.0 - 0.60 * (sum / count + 0.10)).clamp(0.30, 1.0)
        })
        .collect()
}

fn mip_bytes(chain: &[RgbaImage]) -> Vec<Vec<u8>> {
    chain.iter().map(|m| m.pixels.clone()).collect()
}

fn save_meta(path: &Path, frames: &[ImpostorFrame; IMP_SPECIES]) {
    let mut bytes = Vec::with_capacity(IMP_SPECIES * 16);
    for f in frames {
        for v in [f.half_w, f.min_y, f.max_y, f.row] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let _ = std::fs::write(path, bytes);
}

fn load_meta(path: &Path) -> Option<[ImpostorFrame; IMP_SPECIES]> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() != IMP_SPECIES * 16 {
        return None;
    }
    let mut frames = [ImpostorFrame::default(); IMP_SPECIES];
    for (i, f) in frames.iter_mut().enumerate() {
        let off = i * 16;
        let rf = |k: usize| f32::from_le_bytes([bytes[off + k], bytes[off + k + 1], bytes[off + k + 2], bytes[off + k + 3]]);
        *f = ImpostorFrame { half_w: rf(0), min_y: rf(4), max_y: rf(8), row: rf(12) };
    }
    Some(frames)
}

/// Ensures the 8-direction tree impostor atlas (`color`, `normal`, and framing metadata) exists in `cache_dir`.
pub fn ensure_impostor_atlas(
    cache_dir: &Path,
    foliage: Option<&FoliagePixels>,
    models: &[Option<&CookedModelData>; IMP_SPECIES],
) -> Result<Option<ImpostorAtlas>> {
    let cache = DiskCache::new(cache_dir);
    let c_name = format!("land_imp_v{IMP_VER}-c");
    let n_name = format!("land_imp_v{IMP_VER}-n");
    let c_path = cache.atex_path(&c_name);
    let n_path = cache.atex_path(&n_name);
    let m_path = cache_dir.join(format!("land_imp_v{IMP_VER}.meta"));
    if c_path.is_file() && n_path.is_file() {
        if let Some(frames) = load_meta(&m_path) {
            return Ok(Some(ImpostorAtlas { color: c_path, normal: n_path, frames }));
        }
    }
    // Require all 6 species models before baking so atlas rows never hold blanks.
    if models.iter().any(Option::is_none) {
        return Ok(None);
    }
    let owned_fol;
    let fol = match foliage {
        Some(f) => f,
        None => {
            owned_fol = build_foliage_pixels().0;
            &owned_fol
        }
    };
    let mut col_out = vec![0u8; IMP_ATLAS_W * IMP_ATLAS_H * 4];
    let mut norm_out = vec![128u8; IMP_ATLAS_W * IMP_ATLAS_H * 4];
    let mut frames = [ImpostorFrame::default(); IMP_SPECIES];
    for (row, model_opt) in models.iter().enumerate() {
        if let Some(cooked) = model_opt {
            frames[row] = raster_species(cooked, fol, row, row == 2, &mut col_out, &mut norm_out);
        }
    }
    dilate_rgba(&mut col_out, IMP_ATLAS_W, IMP_ATLAS_H, 6);
    dilate_rgba(&mut norm_out, IMP_ATLAS_W, IMP_ATLAS_H, 6);
    let c_img = RgbaImage { width: IMP_ATLAS_W as u32, height: IMP_ATLAS_H as u32, pixels: col_out };
    let n_img = RgbaImage { width: IMP_ATLAS_W as u32, height: IMP_ATLAS_H as u32, pixels: norm_out };
    let ec = encode_atex(
        IMP_ATLAS_W as u32, IMP_ATLAS_H as u32, None,
        ATEX_FLAG_SRGB | ATEX_FLAG_CUTOUT_ALPHA,
        &mip_bytes(&generate_cutout_mip_chain(&c_img, 0.36)),
    );
    let en = encode_atex(
        IMP_ATLAS_W as u32, IMP_ATLAS_H as u32, None, 0,
        &mip_bytes(&generate_mip_chain(&n_img, MipKind::Linear)),
    );
    if !cache.store_atex(&c_name, &ec) || !cache.store_atex(&n_name, &en) {
        return Err("failed writing tree impostor atlas ATEX files".into());
    }
    save_meta(&m_path, &frames);
    Ok(Some(ImpostorAtlas { color: c_path, normal: n_path, frames }))
}

/// Uploads the full mip chain of one uncompressed `ATEX` impostor atlas directly to a resident GPU image,
/// bypassing the 64x64 streaming base mip that turns distant trees into blurry 8x8 cones on early frames.
pub fn upload_impostor_atex(c: &mut Commands, path: &Path, srgb: bool) -> Result<Image> {
    let (hdr, base_mips) = AtexHeader::read_base_from_file(path).map_err(|e| e.to_string())?;
    let mips = hdr.mip_count() as u32;
    let base_mip = hdr.base_mip;
    let format = crate::textures::gpu_format(&hdr);
    let _ = srgb;
    let img = c.gpu.image(&ImageDesc { width: hdr.width, height: hdr.height, mips, format, ..Default::default() })?;
    for level in 0..mips {
        let res = if level >= base_mip {
            c.write_image(&img, level, 0, &base_mips[(level - base_mip) as usize])
        } else {
            let bytes = hdr.read_mip_from_file(path, level as usize).map_err(|e| e.to_string())?;
            c.write_image(&img, level, 0, &bytes)
        };
        if let Err(e) = res {
            c.gpu.destroy_image(&img);
            return Err(e);
        }
    }
    c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
    Ok(img)
}
