//! Game-relative file access and PNG texture uploads.
use crate::flat::Loaded;
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

pub(crate) fn bytes(root: &Path, name: &str) -> Result<Vec<u8>> {
    const MAX: u64 = 64 * 1024 * 1024;
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let safe = aero_model::safe_asset_path(name).map_err(|e| e.message)?;
    let path = root
        .join(safe)
        .canonicalize()
        .map_err(|e| format!("{name}: {e}"))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!("{name}: expected a regular file in the game folder"));
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut data))
        .map_err(|e| format!("{name}: {e}"))?;
    if data.len() as u64 > MAX {
        return Err(format!("{name}: exceeds 64 MiB"));
    }
    Ok(data)
}


/// Resolve images once. Keep the staging array between frames.
#[derive(Default)]
pub(crate) struct Maps {
    images: BTreeMap<String, Kept>,
    pub materials: Vec<crate::data::MaterialData>,
    looked: Option<Instant>,
}

struct Kept {
    image: Image,
    time: Option<SystemTime>,
}

impl Maps {
    pub fn prepare(&mut self, c: &mut Commands, root: &Path, scene: &crate::Scene) -> Result<()> {
        self.forget_changed(c, root);
        self.materials.clone_from(&scene.materials);
        for i in 0..self.materials.len() {
            if !scene.images[i].is_empty() {
                self.materials[i].image = self.image(c, root, &scene.images[i])?.texture;
            }
        }
        Ok(())
    }

    /// A picture that was saved again is loaded again, while the game runs.
    fn forget_changed(&mut self, c: &mut Commands, root: &Path) {
        if self.looked.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        self.looked = Some(Instant::now());
        let changed = |(name, kept): (&String, &Kept)| (changed_at(root, name) != kept.time).then(|| name.clone());
        let names: Vec<String> = self.images.iter().filter_map(changed).collect();
        for name in names {
            if let Some(old) = self.images.remove(&name) {
                c.gpu.destroy_image(&old.image);
            }
        }
    }

    pub fn image(&mut self, c: &mut Commands, root: &Path, name: &str) -> Result<Loaded> {
        if let Some(kept) = self.images.get(name) {
            return Ok(Loaded { texture: kept.image.texture, size: kept.image.size() });
        }
        let time = changed_at(root, name);
        let data = bytes(root, name)?;
        let png = aero_codec::decode_png(&data, 64 * 1024 * 1024).map_err(|e| format!("{name}: {e}"))?;
        if png.width > 8192 || png.height > 8192 {
            return Err(format!("{name}: image exceeds 8192 per side"));
        }
        let size = [png.width, png.height];
        let mips = 32 - png.width.max(png.height).leading_zeros();
        let desc = ImageDesc { width: png.width, height: png.height, mips, format: Format::Rgba8Srgb, ..Default::default() };
        let image = c.gpu.image(&desc)?;
        let mut level = png.pixels;
        let mut at = size;
        for mip in 0..mips {
            if mip > 0 {
                (level, at) = halve(&level, at);
            }
            if let Err(e) = c.write_image(&image, mip, 0, &level) {
                c.gpu.destroy_image(&image);
                return Err(e);
            }
        }
        c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
        self.images.insert(name.into(), Kept { image, time });
        Ok(Loaded { texture: image.texture, size })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.images.values().for_each(|kept| gpu.destroy_image(&kept.image));
    }
}

fn changed_at(root: &Path, name: &str) -> Option<SystemTime> {
    let safe = aero_model::safe_asset_path(name).ok()?;
    std::fs::metadata(root.join(safe)).and_then(|m| m.modified()).ok()
}

/// Half the width and height. Colours are added up as light, and clear pixels don't darken their neighbours.
fn halve(from: &[u8], size: [u32; 2]) -> (Vec<u8>, [u32; 2]) {
    let to_light: [f32; 256] = std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { aero_math::powf((c + 0.055) / 1.055, 2.4) }
    });
    // Fine enough that no step of 1 in 255 is lost.
    let to_byte: Vec<u8> = (0..=4095)
        .map(|i| {
            let c = i as f32 / 4095.0;
            // Dark steps are small, so the table is indexed by the square root.
            let c = c * c;
            let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * aero_math::powf(c, 1.0 / 2.4) - 0.055 };
            (s * 255.0 + 0.5) as u8
        })
        .collect();
    let small = size.map(|n| (n / 2).max(1));
    let mut out = Vec::with_capacity((small[0] * small[1] * 4) as usize);
    for y in 0..small[1] {
        for x in 0..small[0] {
            let (mut sum, mut alpha) = ([0.0f32; 3], 0.0f32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = ((x * 2 + dx).min(size[0] - 1), (y * 2 + dy).min(size[1] - 1));
                let at = ((py * size[0] + px) * 4) as usize;
                let a = from[at + 3] as f32 + 0.01;
                alpha += a;
                for k in 0..3 {
                    sum[k] += to_light[from[at + k] as usize] * a;
                }
            }
            out.extend(sum.map(|s| to_byte[((s / alpha).max(0.0).sqrt() * 4095.0 + 0.5).min(4095.0) as usize]));
            out.push((alpha * 0.25).round().min(255.0) as u8);
        }
    }
    (out, small)
}

#[cfg(test)]
mod tests {
    #[test]
    fn smaller_pictures_keep_colours_and_clear_edges() {
        // One red pixel among clear ones that are black underneath.
        let mut from = vec![0u8; 16];
        from[..4].copy_from_slice(&[200, 10, 10, 255]);
        let (out, size) = super::halve(&from, [2, 2]);
        assert_eq!(size, [1, 1]);
        assert!(out[0] >= 198 && out[3] == 64, "{out:?}");
        for c in [0u8, 1, 17, 128, 254, 255] {
            let (out, _) = super::halve(&[c, c, c, 255].repeat(6), [3, 2]);
            assert_eq!(out, [c, c, c, 255]);
        }
    }
}
