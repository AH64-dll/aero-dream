//! Bakes and caches the procedural foliage cutout atlas and birch bark PBR textures as streaming `ATEX` files.
use crate::plant_atlas_draw::{paint_slot, ATLAS_COLS, ATLAS_H, ATLAS_ROWS, ATLAS_W, SLOT_H, SLOT_W};
use crate::Result;
use aero_assets::stream_tex::{encode_atex, ATEX_FLAG_CUTOUT_ALPHA, ATEX_FLAG_NORMAL, ATEX_FLAG_ORM, ATEX_FLAG_SRGB};
use aero_assets::DiskCache;
use aero_codec::{generate_cutout_mip_chain, generate_mip_chain, MipKind, RgbaImage};
use aero_math::{cos, sin, TAU};
use std::path::{Path, PathBuf};

const ATLAS_VER: u32 = 7;

/// Raw CPU copy of the foliage atlas retained briefly to bake 8-direction tree impostor atlases.
pub struct FoliagePixels {
    pub width: usize,
    pub height: usize,
    /// Linear-ish sRGB RGBA bytes (4 per pixel).
    pub rgba: Vec<u8>,
    /// Tangent-space normal RGB bytes (3 per pixel, `0..=255`).
    pub normal: Vec<u8>,
}

impl FoliagePixels {
    /// Nearest sample matching Vulkan UV convention (`v = 0` is top row, `v = 1` is bottom row).
    #[inline(always)]
    pub fn sample(&self, u: f32, v: f32) -> ([f32; 4], [f32; 3]) {
        let x = ((u.clamp(0.0, 0.9999) * self.width as f32) as usize).min(self.width - 1);
        let y = ((v.clamp(0.0, 0.9999) * self.height as f32) as usize).min(self.height - 1);
        let i4 = (y * self.width + x) * 4;
        let i3 = (y * self.width + x) * 3;
        (
            [
                self.rgba[i4] as f32 / 255.0,
                self.rgba[i4 + 1] as f32 / 255.0,
                self.rgba[i4 + 2] as f32 / 255.0,
                self.rgba[i4 + 3] as f32 / 255.0,
            ],
            [
                self.normal[i3] as f32 / 127.5 - 1.0,
                self.normal[i3 + 1] as f32 / 127.5 - 1.0,
                self.normal[i3 + 2] as f32 / 127.5 - 1.0,
            ],
        )
    }
}

/// Cached paths `[albedo, normal, surface]` for the foliage atlas and birch bark material.
pub struct PlantAtlasPaths {
    pub foliage: [PathBuf; 3],
    pub birch_bark: [PathBuf; 3],
}

fn lin_to_srgb_u8(v: f32) -> u8 {
    let x = v.clamp(0.0, 1.0);
    let s = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * aero_math::powf(x, 1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

/// Bleeds opaque leaf RGB into neighboring transparent pixels so linear filtering never shows black halos.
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

fn mip_bytes(chain: &[RgbaImage]) -> Vec<Vec<u8>> {
    chain.iter().map(|m| m.pixels.clone()).collect()
}

/// Builds raw foliage atlas pixels (used both for ATEX export and software impostor baking).
pub fn build_foliage_pixels() -> (FoliagePixels, Vec<u8>, Vec<u8>) {
    let mut col = vec![0u8; ATLAS_W * ATLAS_H * 4];
    let mut norm = vec![128u8; ATLAS_W * ATLAS_H * 4];
    let mut norm_rgb = vec![128u8; ATLAS_W * ATLAS_H * 3];
    let mut orm = vec![255u8; ATLAS_W * ATLAS_H * 4];

    for slot in 0..(ATLAS_COLS * ATLAS_ROWS) {
        let sx = (slot % ATLAS_COLS) * SLOT_W;
        let sy = (slot / ATLAS_COLS) * SLOT_H;
        let canvas = paint_slot(slot);
        for y in 0..SLOT_H {
            for x in 0..SLOT_W {
                let si = y * SLOT_W + x;
                let di = (sy + y) * ATLAS_W + (sx + x);
                let p = canvas.rgba[si];
                let d4 = di * 4;
                col[d4] = lin_to_srgb_u8(p[0]);
                col[d4 + 1] = lin_to_srgb_u8(p[1]);
                col[d4 + 2] = lin_to_srgb_u8(p[2]);
                col[d4 + 3] = (p[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                // Finite-difference normal from leaf height/vein field.
                let xl = x.saturating_sub(1);
                let xr = (x + 1).min(SLOT_W - 1);
                let yu = y.saturating_sub(1);
                let yd = (y + 1).min(SLOT_H - 1);
                let gx = (canvas.height[y * SLOT_W + xr] - canvas.height[y * SLOT_W + xl]) * 2.4;
                let gy = (canvas.height[yd * SLOT_W + x] - canvas.height[yu * SLOT_W + x]) * 2.4;
                let len = (gx * gx + gy * gy + 1.0).sqrt();
                let nx = (-gx / len * 127.5 + 127.5).clamp(0.0, 255.0) as u8;
                let ny = (gy / len * 127.5 + 127.5).clamp(0.0, 255.0) as u8;
                let nz = (1.0 / len * 127.5 + 127.5).clamp(0.0, 255.0) as u8;
                norm[d4] = nx;
                norm[d4 + 1] = ny;
                norm[d4 + 2] = nz;
                norm[d4 + 3] = 255;
                norm_rgb[di * 3] = nx;
                norm_rgb[di * 3 + 1] = ny;
                norm_rgb[di * 3 + 2] = nz;
                orm[d4] = (canvas.ao[si].clamp(0.0, 1.0) * 255.0) as u8;
                orm[d4 + 1] = (canvas.rough[si].clamp(0.1, 1.0) * 255.0) as u8;
                orm[d4 + 2] = 0;
                orm[d4 + 3] = 255;
            }
        }
    }
    dilate_rgba(&mut col, ATLAS_W, ATLAS_H, 10);
    (FoliagePixels { width: ATLAS_W, height: ATLAS_H, rgba: col, normal: norm_rgb }, norm, orm)
}

fn build_birch_bark() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let sz = 256usize;
    let mut col = vec![0u8; sz * sz * 4];
    let mut hgt = vec![0.5f32; sz * sz];
    let mut orm = vec![255u8; sz * sz * 4];
    let hash = |x: i32, y: i32| -> f32 {
        let mut h = (x as u32).wrapping_mul(0x27D4_EB2D) ^ (y as u32).wrapping_mul(0x1656_67B1);
        h = (h ^ (h >> 15)).wrapping_mul(0x85EB_CA6B);
        ((h ^ (h >> 13)) & 0xFFFF) as f32 / 65536.0
    };
    for y in 0..sz {
        let v = y as f32 / sz as f32;
        for x in 0..sz {
            let u = x as f32 / sz as f32;
            let wave = 0.03 * sin(v * TAU * 6.0 + cos(u * TAU * 2.0));
            let stripe = sin((v + wave) * TAU * 14.0) * 0.5 + 0.5;
            let fine = sin((v * 44.0 + u * 2.0) * TAU) * 0.5 + 0.5;
            let dash = hash((x / 22) as i32, (y / 4) as i32);
            let knot = hash((x / 10) as i32, (y / 7) as i32);
            let lenticel = if dash > 0.62 && stripe > 0.34 { ((dash - 0.62) * 3.8).clamp(0.0, 1.0) } else { 0.0 };
            let diamond = if knot > 0.88 { ((knot - 0.88) * 9.0).clamp(0.0, 1.0) } else { 0.0 };
            let dark = lenticel.max(diamond).clamp(0.0, 1.0);
            // Real silver-birch linear reflectance (~0.36-0.48), never glowing white chalk.
            let base = 0.36 + 0.11 * fine + 0.04 * (hash((x / 32) as i32, (y / 16) as i32) - 0.5);
            let r = (base * (1.0 - dark) + 0.045 * dark).clamp(0.0, 1.0);
            let g = ((base * 0.96) * (1.0 - dark) + 0.040 * dark).clamp(0.0, 1.0);
            let b = ((base * 0.88) * (1.0 - dark) + 0.034 * dark).clamp(0.0, 1.0);
            let i = y * sz + x;
            let i4 = i * 4;
            col[i4] = lin_to_srgb_u8(r);
            col[i4 + 1] = lin_to_srgb_u8(g);
            col[i4 + 2] = lin_to_srgb_u8(b);
            col[i4 + 3] = 255;
            hgt[i] = 0.65 - 0.35 * dark + 0.10 * fine;
            orm[i4] = ((1.0 - dark * 0.45) * 255.0) as u8;
            orm[i4 + 1] = ((0.76 + dark * 0.18) * 255.0) as u8;
            orm[i4 + 2] = 0;
        }
    }
    let mut norm = vec![128u8; sz * sz * 4];
    for y in 0..sz {
        for x in 0..sz {
            let gx = (hgt[y * sz + (x + 1) % sz] - hgt[y * sz + (x + sz - 1) % sz]) * 3.0;
            let gy = (hgt[((y + 1) % sz) * sz + x] - hgt[((y + sz - 1) % sz) * sz + x]) * 3.0;
            let len = (gx * gx + gy * gy + 1.0).sqrt();
            let i4 = (y * sz + x) * 4;
            norm[i4] = (-gx / len * 127.5 + 127.5).clamp(0.0, 255.0) as u8;
            norm[i4 + 1] = (gy / len * 127.5 + 127.5).clamp(0.0, 255.0) as u8;
            norm[i4 + 2] = (1.0 / len * 127.5 + 127.5).clamp(0.0, 255.0) as u8;
            norm[i4 + 3] = 255;
        }
    }
    (col, norm, orm)
}

/// Ensures foliage cutout atlas and birch bark `ATEX` files exist inside `cache_dir` (returns paths).
pub fn ensure_plant_atlases(cache_dir: &Path) -> Result<(PlantAtlasPaths, Option<FoliagePixels>)> {
    let cache = DiskCache::new(cache_dir);
    let f_names = [
        format!("land_foliage_v{ATLAS_VER}-c"),
        format!("land_foliage_v{ATLAS_VER}-n"),
        format!("land_foliage_v{ATLAS_VER}-s"),
    ];
    let b_names = [
        format!("land_birch_v{ATLAS_VER}-c"),
        format!("land_birch_v{ATLAS_VER}-n"),
        format!("land_birch_v{ATLAS_VER}-s"),
    ];
    let f_paths = [cache.atex_path(&f_names[0]), cache.atex_path(&f_names[1]), cache.atex_path(&f_names[2])];
    let b_paths = [cache.atex_path(&b_names[0]), cache.atex_path(&b_names[1]), cache.atex_path(&b_names[2])];
    let mut pixels = None;

    if !f_paths.iter().all(|p| p.is_file()) {
        let (fol, norm, orm) = build_foliage_pixels();
        let c_img = RgbaImage { width: ATLAS_W as u32, height: ATLAS_H as u32, pixels: fol.rgba.clone() };
        let c_mips = mip_bytes(&generate_cutout_mip_chain(&c_img, 0.42));
        let n_img = RgbaImage { width: ATLAS_W as u32, height: ATLAS_H as u32, pixels: norm };
        let n_mips = mip_bytes(&generate_mip_chain(&n_img, MipKind::NormalMap));
        let s_img = RgbaImage { width: ATLAS_W as u32, height: ATLAS_H as u32, pixels: orm };
        let s_mips = mip_bytes(&generate_mip_chain(&s_img, MipKind::Linear));
        let ec = encode_atex(ATLAS_W as u32, ATLAS_H as u32, None, ATEX_FLAG_SRGB | ATEX_FLAG_CUTOUT_ALPHA, &c_mips);
        let en = encode_atex(ATLAS_W as u32, ATLAS_H as u32, None, ATEX_FLAG_NORMAL, &n_mips);
        let es = encode_atex(ATLAS_W as u32, ATLAS_H as u32, None, ATEX_FLAG_ORM, &s_mips);
        if !cache.store_atex(&f_names[0], &ec) || !cache.store_atex(&f_names[1], &en) || !cache.store_atex(&f_names[2], &es) {
            return Err("failed writing procedural foliage atlas ATEX files".into());
        }
        pixels = Some(fol);
    }

    if !b_paths.iter().all(|p| p.is_file()) {
        let (bc, bn, bs) = build_birch_bark();
        let c_img = RgbaImage { width: 256, height: 256, pixels: bc };
        let n_img = RgbaImage { width: 256, height: 256, pixels: bn };
        let s_img = RgbaImage { width: 256, height: 256, pixels: bs };
        let ec = encode_atex(256, 256, None, ATEX_FLAG_SRGB, &mip_bytes(&generate_mip_chain(&c_img, MipKind::ColorSrgb)));
        let en = encode_atex(256, 256, None, ATEX_FLAG_NORMAL, &mip_bytes(&generate_mip_chain(&n_img, MipKind::NormalMap)));
        let es = encode_atex(256, 256, None, ATEX_FLAG_ORM, &mip_bytes(&generate_mip_chain(&s_img, MipKind::Linear)));
        if !cache.store_atex(&b_names[0], &ec) || !cache.store_atex(&b_names[1], &en) || !cache.store_atex(&b_names[2], &es) {
            return Err("failed writing birch bark ATEX files".into());
        }
    }
    Ok((PlantAtlasPaths { foliage: f_paths, birch_bark: b_paths }, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rays meet triangles that are smaller by this instead of leaves with holes.
    #[test]
    fn leaves_cover_this_much() {
        let (leaves, ..) = build_foliage_pixels();
        let (mut all, mut leaf) = (0.0, 0.0);
        for name in ["oak_1", "birch_1", "spruce_1", "pine_1"] {
            let tree = aero_shape::plants::plant_by_name(&format!("plant_{name}")).unwrap();
            for part in tree.parts.iter().filter(|p| p.name.contains("leaf") || p.name.contains("needle")) {
                for t in tree.mesh.indices[part.tri_start * 3..][..part.tri_count * 3].chunks(3) {
                    let [a, b, c] = [0, 1, 2].map(|i| t[i] as usize);
                    let (p, uv) = (&tree.mesh.positions, &tree.mesh.uvs);
                    let area = (p[b] - p[a]).cross(p[c] - p[a]).length();
                    let hits = (0..64).filter(|i| {
                        let (u, v) = ((i % 8) as f32 / 8.0 + 0.06, (i / 8) as f32 / 8.0 + 0.06);
                        let (u, v) = if u + v > 1.0 { (1.0 - u, 1.0 - v) } else { (u, v) };
                        let at = uv[a] * (1.0 - u - v) + uv[b] * u + uv[c] * v;
                        leaves.sample(at.x, at.y).0[3] > 0.4
                    });
                    leaf += area * hits.count() as f32 / 64.0;
                    all += area;
                }
            }
        }
        let cover = leaf / all;
        assert!(all > 0.0 && (cover - crate::mesh::LEAF_COVER).abs() < 0.08, "{cover}");
    }
}
