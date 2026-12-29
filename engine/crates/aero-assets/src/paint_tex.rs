//! Caches `aero-paint` seamless procedural PBR recipes as streaming BC7/BC5 `ATEX` files.
use crate::cache::DiskCache;
use crate::stream_tex::{encode_atex, ATEX_FLAG_CUTOUT_ALPHA, ATEX_FLAG_NORMAL, ATEX_FLAG_ORM, ATEX_FLAG_SRGB};
use crate::types::{AssetError, Result};
use aero_codec::{generate_cutout_mip_chain, generate_mip_chain, hash64, sha256, BcFormat, MipKind, RgbaImage};
use aero_jobs::Pool;
use aero_paint::{pack_bc, paint_with_mips};
use std::path::PathBuf;

/// Bump when `aero-paint` recipes or packing change so disk caches regenerate.
pub const PAINT_CACHE_VERSION: u32 = 11;
/// Default resolution for procedural world/ground material tiles.
pub const DEFAULT_PAINT_SIZE: u32 = 512;

/// Default `aero-paint` recipes and world-space repeats matching `aero_render::LOOKS`.
pub const DEFAULT_GROUND_RECIPES: [(&str, &str, f32); 8] = [
    ("grass", "grass scale=2 seed=11", 0.30),
    ("dirt", "dirt scale=2 seed=23", 0.32),
    ("rock", "granite scale=2 seed=37 | dirt 0.18", 0.25),
    ("sand", "sand scale=2 seed=41", 0.28),
    ("snow", "snow scale=2 seed=53", 0.22),
    ("mud", "mud scale=2 seed=67 | wet 0.30", 0.32),
    ("road", "asphalt scale=2 seed=79 wear=0.35", 0.25),
    ("river", "pebbles scale=2 seed=97 | wet 0.55", 0.35),
];

/// Returns the deterministic cache key for a painted recipe and resolution.
pub fn paint_cache_key(recipe: &str, size: u32) -> String {
    let trimmed = recipe.trim();
    let mut buf = Vec::with_capacity(8 + trimmed.len());
    buf.extend_from_slice(&PAINT_CACHE_VERSION.to_le_bytes());
    buf.extend_from_slice(&size.to_le_bytes());
    buf.extend_from_slice(trimmed.as_bytes());
    let h64 = hash64(&buf);
    let h256 = sha256(&buf);
    format!(
        "paint_{h64:016x}_{:02x}{:02x}{:02x}{:02x}",
        h256[0], h256[1], h256[2], h256[3]
    )
}

/// Returns the three `ATEX` cache stem names `[albedo, normal, surface]` for `key`.
pub fn paint_atex_names(key: &str) -> [String; 3] {
    [format!("{key}-c"), format!("{key}-n"), format!("{key}-s")]
}

/// The recipe for one of `aero_paint::LEAVES` starts with this.
pub const LEAVES_RECIPE: &str = "leaves ";

/// Leaves keep their holes and letters their edges, so nothing may be lost in blocks of four by four.
fn cook_whole(pictures: &[RgbaImage; 3], has_holes: bool, names: &[String; 3], cache: &DiskCache) -> Result<()> {
    let kinds = [if has_holes { ATEX_FLAG_SRGB | ATEX_FLAG_CUTOUT_ALPHA } else { ATEX_FLAG_SRGB }, ATEX_FLAG_NORMAL, ATEX_FLAG_ORM];
    for (i, (picture, flags)) in pictures.iter().zip(kinds).enumerate() {
        let chain = match i {
            0 if has_holes => generate_cutout_mip_chain(picture, 0.42),
            0 => generate_mip_chain(picture, MipKind::ColorSrgb),
            1 => generate_mip_chain(picture, MipKind::NormalMap),
            _ => generate_mip_chain(picture, MipKind::Linear),
        };
        let levels: Vec<Vec<u8>> = chain.into_iter().map(|m: RgbaImage| m.pixels).collect();
        if !cache.store_atex(&names[i], &encode_atex(picture.width, picture.height, None, flags, &levels)) {
            return Err(AssetError::new("failed writing a picture", "check disk space and cache folder permissions"));
        }
    }
    Ok(())
}

/// Ensures `[albedo, normal, surface]` `ATEX` files exist in `cache`, baking them on demand.
pub fn cook_painted_material(
    recipe: &str,
    size: u32,
    cache: &DiskCache,
    pool: &Pool,
) -> Result<[PathBuf; 3]> {
    let key = paint_cache_key(recipe, size);
    let names = paint_atex_names(&key);
    let paths = [
        cache.atex_path(&names[0]),
        cache.atex_path(&names[1]),
        cache.atex_path(&names[2]),
    ];
    if paths.iter().all(|p| p.is_file()) {
        return Ok(paths);
    }
    if let Some(name) = recipe.strip_prefix(LEAVES_RECIPE) {
        let name = name.trim();
        let pictures = aero_paint::leaf_pictures(name).ok_or_else(|| AssetError::new(format!("no leaves '{name}'"), aero_paint::LEAVES.join(" ")))?;
        return cook_whole(&pictures, true, &names, cache).map(|()| paths);
    }
    if recipe.starts_with(crate::signs::WORDS) {
        let pictures = crate::signs::paint(recipe).map_err(|e| AssetError::new(e, "look=words:OPEN/ink=#fff/paper=#b33"))?;
        return cook_whole(&pictures, false, &names, cache).map(|()| paths);
    }
    if aero_paint::parse_recipe(recipe).is_ok_and(|r| r.has_holes()) {
        let maps = aero_paint::paint(recipe, size, pool).map_err(|e| AssetError::new(e.to_string(), "check material look name or recipe"))?;
        // From afar its threads become a veil.
        return cook_whole(&[maps.base_color, maps.normal, maps.orm], false, &names, cache).map(|()| paths);
    }
    let (_, mips) = paint_with_mips(recipe, size, pool)
        .map_err(|e| AssetError::new(e.to_string(), "check material look name or recipe"))?;
    let packed = pack_bc(&mips, pool)
        .map_err(|e| AssetError::new(e.to_string(), "BC7/BC5 encoding failed"))?;
    let albedo_atex = encode_atex(
        packed.size,
        packed.size,
        Some(BcFormat::Bc7),
        ATEX_FLAG_SRGB,
        &packed.base_color_bc7,
    );
    let normal_atex = encode_atex(
        packed.size,
        packed.size,
        Some(BcFormat::Bc5),
        ATEX_FLAG_NORMAL,
        &packed.normal_bc5,
    );
    let surface_atex = encode_atex(
        packed.size,
        packed.size,
        Some(BcFormat::Bc7),
        ATEX_FLAG_ORM,
        &packed.orm_bc7,
    );
    if !cache.store_atex(&names[0], &albedo_atex)
        || !cache.store_atex(&names[1], &normal_atex)
        || !cache.store_atex(&names[2], &surface_atex)
    {
        return Err(AssetError::new(
            "failed writing painted material ATEX files",
            "check disk space and cache folder permissions",
        ));
    }
    Ok(paths)
}

/// Returns the default recipe and repeat for one of the eight named ground looks.
pub fn default_ground_recipe(name: &str) -> Option<(&'static str, f32)> {
    DEFAULT_GROUND_RECIPES
        .iter()
        .find(|(k, _, _)| *k == name)
        .map(|(_, recipe, repeat)| (*recipe, *repeat))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooks_and_caches_bc7_bc5_atex_files() {
        let dir = std::env::temp_dir().join(format!("aero_paint_tex_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = DiskCache::new(&dir);
        let pool = Pool::new(2);
        let t0 = std::time::Instant::now();
        let paths = cook_painted_material("oak planks=4 wear=0.3", 128, &cache, &pool).unwrap();
        let cold_ms = t0.elapsed().as_secs_f64() * 1e3;
        for p in &paths {
            assert!(p.is_file(), "missing {}", p.display());
            let (hdr, _) = crate::AtexHeader::read_base_from_file(p).unwrap();
            assert_eq!(hdr.width, 128);
            assert_eq!(hdr.height, 128);
        }
        let t1 = std::time::Instant::now();
        let paths2 = cook_painted_material("oak planks=4 wear=0.3", 128, &cache, &pool).unwrap();
        let warm_ms = t1.elapsed().as_secs_f64() * 1e3;
        assert_eq!(paths, paths2);
        assert!(warm_ms < cold_ms || warm_ms < 5.0, "warm={warm_ms:.2}ms cold={cold_ms:.2}ms");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_recipe_returns_actionable_error() {
        let dir = std::env::temp_dir().join(format!("aero_paint_bad_test_{}", std::process::id()));
        let cache = DiskCache::new(&dir);
        let pool = Pool::new(1);
        let err = cook_painted_material("nonexistent_stuff_xyz", 64, &cache, &pool).unwrap_err();
        assert!(err.message.to_lowercase().contains("unknown") || !err.hint.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_eight_ground_looks_have_valid_recipes() {
        for (name, recipe, repeat) in DEFAULT_GROUND_RECIPES {
            let parsed = aero_paint::parse_recipe(recipe);
            assert!(parsed.is_ok(), "{name} -> {recipe}: {parsed:?}");
            assert!(repeat > 0.0 && repeat < 2.0, "{name} repeat={repeat}");
        }
    }
}
