//! Game-relative file access and PNG texture uploads.
use crate::Result;
use std::io::Read;
use std::path::Path;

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

use aero_gpu::{Commands, Format, Image, ImageDesc};
use std::collections::BTreeMap;

/// Resolve images once. Keep the staging array between frames.
#[derive(Default)]
pub(crate) struct Maps {
    pub images: BTreeMap<String, Image>,
    pub materials: Vec<crate::data::MaterialData>,
}

impl Maps {
    pub fn prepare(&mut self, c: &mut Commands, root: &Path, scene: &crate::Scene) -> Result<()> {
        self.materials.clone_from(&scene.materials);
        for (m, name) in self.materials.iter_mut().zip(&scene.images) {
            if name.is_empty() {
                continue;
            }
            if !self.images.contains_key(name) {
                let data = bytes(root, name)?;
                let png =
                    aero_codec::decode_png(&data, 64 * 1024 * 1024).map_err(|e| format!("{name}: {e}"))?;
                if png.width > 8192 || png.height > 8192 {
                    return Err(format!("{name}: image exceeds 8192 per side"));
                }
                let image = c.gpu.image(&ImageDesc {
                    width: png.width,
                    height: png.height,
                    format: Format::Rgba8Srgb,
                    ..Default::default()
                })?;
                if let Err(e) = c.write_image(&image, 0, 0, &png.pixels) {
                    c.gpu.destroy_image(&image);
                    return Err(e);
                }
                c.barrier(Commands::COPY, Commands::COMPUTE);
                self.images.insert(name.clone(), image);
            }
            m.image = self.images[name].texture;
        }
        Ok(())
    }
}
