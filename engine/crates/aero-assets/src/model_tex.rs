//! The pictures that a model's materials need. The geometry is ready first, and these follow from another thread, each
//! as an `ATEX` file whose name follows from the model's key, so that nothing has to be looked up.
use crate::amod::{CookedMaterial, CookedModelData, NONE_U32};
use crate::cache::DiskCache;
use crate::convert::{cook_cutout_bc7, cook_normal_and_orm, cook_orm_bc7, cook_rgba_bc7, read_stable};
use crate::sniff::detect_kind;
use crate::types::{AssetError, AssetKind, Result, TextureAsset};
use aero_codec::{decode_dds, decode_hdr, decode_jpeg, decode_ktx2, decode_png, decode_tga, generate_mip_chain, MipKind, RgbaImage};
use aero_jobs::Pool;
use aero_model::{load_gltf, load_image_bytes, load_obj, read_safe_relative, Model};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Larger ones are made smaller when they are cooked.
const MOST_SIDE: u32 = 4096;
const MAX_DECODED_BYTES: usize = 400 * 1024 * 1024;

/// What a picture says about a surface, and the numbers of the file's images that it is made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModelTexture {
    /// Colour and opacity.
    Color { image: u32 },
    /// Colour with holes. They stay as large as they are when the picture gets smaller.
    Holes { image: u32, cutoff: u32 },
    Normal { image: u32 },
    /// Red is how much of the sky arrives, green is roughness, blue is metal. Far away, the bumps of `normal` count as
    /// roughness.
    Surface { rough: u32, dark: u32, normal: u32 },
    Glow { image: u32 },
}

/// In the order in which the renderer's materials take them.
pub type MaterialTextures = [Option<ModelTexture>; 4];

impl ModelTexture {
    pub fn file_name(&self, key: &str) -> String {
        let n = |i: u32| if i == NONE_U32 { "x".to_string() } else { i.to_string() };
        match *self {
            ModelTexture::Color { image } => format!("{key}-c{image}"),
            ModelTexture::Holes { image, cutoff } => format!("{key}-h{image}-{cutoff}"),
            ModelTexture::Normal { image } => format!("{key}-n{image}"),
            ModelTexture::Surface { rough, dark, normal } => format!("{key}-s{}-{}-{}", n(rough), n(dark), n(normal)),
            ModelTexture::Glow { image } => format!("{key}-g{image}"),
        }
    }
}

/// Colour, normal, surface and glow.
pub fn material_textures(m: &CookedMaterial) -> MaterialTextures {
    let some = |slot: usize| (m.tex_slots[slot] != NONE_U32).then_some(m.tex_slots[slot]);
    let color = some(0).map(|image| match m.alpha_mode {
        1 => ModelTexture::Holes { image, cutoff: (m.alpha_cutoff * 100.0).round().clamp(1.0, 99.0) as u32 },
        _ => ModelTexture::Color { image },
    });
    let normal = some(2).map(|image| ModelTexture::Normal { image });
    let has_surface = [1, 2, 3].iter().any(|s| some(*s).is_some());
    let surface = has_surface.then(|| ModelTexture::Surface { rough: m.tex_slots[1], dark: m.tex_slots[3], normal: m.tex_slots[2] });
    [color, normal, surface, some(4).map(|image| ModelTexture::Glow { image })]
}

impl CookedModelData {
    pub fn material_textures(&self, material: u32) -> MaterialTextures {
        self.materials().get(material as usize).map_or([None; 4], material_textures)
    }
}

/// All pictures of one material, for the thread that cooks them.
pub(crate) struct TextureJob {
    pub key: String,
    pub path: PathBuf,
    /// Spares reading the file again, if it was just converted.
    pub model: Option<Arc<Model>>,
    pub wanted: MaterialTextures,
}

/// Reads the file only if something is missing, and keeps the last one for the next material.
#[derive(Default)]
pub(crate) struct TextureCook {
    last: Option<(String, Arc<Model>)>,
}

impl TextureCook {
    /// For each picture of the job: its name, and its file or what went wrong.
    pub fn run(&mut self, job: &TextureJob, cache: &DiskCache, pool: &Pool) -> Vec<(String, std::result::Result<PathBuf, String>)> {
        let mut out = Vec::new();
        for texture in job.wanted.iter().flatten() {
            let name = texture.file_name(&job.key);
            let path = cache.atex_path(&name);
            // Normal maps come with their surface.
            if !path.is_file() {
                if let Err(e) = self.cook(job, *texture, cache, pool) {
                    out.push((name, Err(e.to_string())));
                    continue;
                }
            }
            out.push((name, if path.is_file() { Ok(path) } else { Err("the cache folder can't be written".into()) }));
        }
        out
    }

    fn model(&mut self, job: &TextureJob) -> Result<Arc<Model>> {
        if let Some((key, model)) = &self.last {
            if *key == job.key {
                return Ok(model.clone());
            }
        }
        let model = match &job.model {
            Some(model) => model.clone(),
            None => Arc::new(read_model(&job.path)?),
        };
        self.last = Some((job.key.clone(), model.clone()));
        Ok(model)
    }

    /// Nothing more to do for now.
    pub fn rest(&mut self) {
        self.last = None;
    }

    fn cook(&mut self, job: &TextureJob, texture: ModelTexture, cache: &DiskCache, pool: &Pool) -> Result<()> {
        let model = self.model(job)?;
        let folder = job.path.parent().unwrap_or_else(|| Path::new("."));
        let load_raw = |number: u32| -> Result<Vec<u8>> {
            let data = model.images.get(number as usize).ok_or_else(|| AssetError::new("a material names an image that isn't there", "export the model again"))?;
            load_image_bytes(folder, data).map_err(|e| AssetError::new(e.message, "keep the model's images next to it"))
        };
        let image = |number: u32| -> Result<RgbaImage> { decode_picture(&load_raw(number)?) };
        let try_direct_bc = |texture: ModelTexture, i: u32| -> Result<bool> {
            let raw = load_raw(i)?;
            let kind = detect_kind(&raw)?;
            if !matches!(kind, AssetKind::Dds | AssetKind::Ktx2) {
                return Ok(false);
            }
            let ct = match kind {
                AssetKind::Dds => decode_dds(&raw, MAX_DECODED_BYTES),
                _ => decode_ktx2(&raw, MAX_DECODED_BYTES),
            }
            .map_err(|e| AssetError::new(e.to_string(), "re-export DDS/KTX2 with BC1-BC7 data"))?;
            let flags = if ct.srgb { crate::stream_tex::ATEX_FLAG_SRGB } else { 0 };
            let atex = crate::stream_tex::encode_atex(ct.width, ct.height, ct.format, flags, &ct.mips);
            cache.store_atex(&texture.file_name(&job.key), &atex);
            Ok(true)
        };
        let store = |texture: ModelTexture, cooked: &TextureAsset| cache.store_atex(&texture.file_name(&job.key), &cooked.atex);
        match texture {
            ModelTexture::Color { image: i } | ModelTexture::Glow { image: i } => {
                if !try_direct_bc(texture, i)? {
                    let p = image(i)?;
                    store(texture, &cook_rgba_bc7(p.width, p.height, &p.pixels, true, pool)?);
                }
            }
            ModelTexture::Holes { image: i, cutoff } => {
                if !try_direct_bc(texture, i)? {
                    let p = image(i)?;
                    store(texture, &cook_cutout_bc7(p.width, p.height, &p.pixels, cutoff as f32 / 100.0, pool)?);
                }
            }
            ModelTexture::Normal { image: i } => {
                if !try_direct_bc(texture, i)? {
                    let p = image(i)?;
                    store(texture, &crate::convert::cook_normal_bc5(p.width, p.height, &p.pixels, pool)?);
                }
            }
            ModelTexture::Surface { rough, dark, normal } => {
                let load = |i: u32| if i == NONE_U32 { Ok(None) } else { image(i).map(Some) };
                let (rough, dark, bumps) = (load(rough)?, if dark == rough { None } else { load(dark)? }, load(normal)?);
                let is_both = matches!(texture, ModelTexture::Surface { rough, dark, .. } if rough == dark && dark != NONE_U32);
                let all = [&rough, &dark, &bumps];
                let size = |side: fn(&RgbaImage) -> u32| all.iter().filter_map(|p| p.as_ref().map(side)).max().unwrap_or(1);
                let (w, h) = (size(|p| p.width), size(|p| p.height));
                let mut pixels = match &rough {
                    Some(p) => fit(p, w, h),
                    None => vec![255; (w * h * 4) as usize],
                };
                let dark = dark.as_ref().map(|p| fit(p, w, h));
                for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
                    p[0] = dark.as_ref().map_or(if is_both { p[0] } else { 255 }, |d| d[i * 4]);
                    p[3] = 255;
                }
                match &bumps {
                    Some(p) => {
                        let (n, s) = cook_normal_and_orm(w, h, &fit(p, w, h), &pixels, pool)?;
                        store(ModelTexture::Normal { image: normal }, &n);
                        store(texture, &s);
                    }
                    None => {
                        store(texture, &cook_orm_bc7(w, h, &pixels, pool)?);
                    }
                }
            }
        }
        Ok(())
    }
}

fn read_model(path: &Path) -> Result<Model> {
    let (bytes, _) = read_stable(path)?;
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let model = match detect_kind(&bytes)? {
        AssetKind::Obj => load_obj(&String::from_utf8_lossy(&bytes), &mut |uri| Ok(String::from_utf8_lossy(&read_safe_relative(folder, uri)?).into_owned())),
        // It has no pictures.
        AssetKind::Shape => return Ok(Model::default()),
        _ => load_gltf(&bytes, &mut |uri| read_safe_relative(folder, uri)),
    };
    model.map_err(|e| AssetError::new(e.message, "export the model again"))
}

/// Any still picture as four bytes for each pixel.
pub fn decode_picture(bytes: &[u8]) -> Result<RgbaImage> {
    let kind = detect_kind(bytes)?;
    let made = match kind {
        AssetKind::Png => decode_png(bytes, MAX_DECODED_BYTES),
        AssetKind::Jpg => decode_jpeg(bytes, MAX_DECODED_BYTES),
        AssetKind::Tga => decode_tga(bytes, MAX_DECODED_BYTES),
        AssetKind::Hdr => decode_hdr(bytes, MAX_DECODED_BYTES).map(|hdr| {
            let mut pixels = Vec::with_capacity((hdr.width as usize) * (hdr.height as usize) * 4);
            for p in hdr.pixels.chunks_exact(3) {
                for &c in p {
                    let m = aero_math::powf(c.max(0.0) / (1.0 + c.max(0.0)), 1.0 / 2.2);
                    pixels.push((m.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
                pixels.push(255);
            }
            RgbaImage { width: hdr.width, height: hdr.height, pixels }
        }),
        _ => return Err(AssetError::new(format!("a {} can't be a picture of a model", kind.as_str()), "use PNG, JPEG, HDR, DDS, or KTX2 images")),
    };
    let mut image = made.map_err(|e| AssetError::new(e.message, "save the image again as PNG or JPEG"))?;
    while image.width.max(image.height) > MOST_SIDE {
        image = generate_mip_chain(&image, MipKind::Linear).swap_remove(1);
    }
    Ok(image)
}

/// The same picture at another size, for maps that are packed together.
fn fit(p: &RgbaImage, w: u32, h: u32) -> Vec<u8> {
    if (p.width, p.height) == (w, h) {
        return p.pixels.clone();
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    let along = |i: u32, to: u32, from: u32| {
        let at = ((i as f32 + 0.5) * from as f32 / to as f32 - 0.5).max(0.0);
        let first = (at as u32).min(from - 1);
        (first, (first + 1).min(from - 1), at - first as f32)
    };
    for y in 0..h {
        let (y0, y1, fy) = along(y, h, p.height);
        for x in 0..w {
            let (x0, x1, fx) = along(x, w, p.width);
            for k in 0..4 {
                let at = |x: u32, y: u32| p.pixels[((y * p.width + x) * 4 + k) as usize] as f32;
                let (top, low) = (at(x0, y0) + (at(x1, y0) - at(x0, y0)) * fx, at(x0, y1) + (at(x1, y1) - at(x0, y1)) * fx);
                out.push((top + (low - top) * fy + 0.5) as u8);
            }
        }
    }
    out
}
