//! Window-resolution UI overlay (`aero-ui` + `aero-draw`) with quarter-res Dual-Kawase backdrop blur,
//! shared `aero-assets` font discovery, image/nine-slice textures, and crisp antialiased glyph sampling.
use crate::book::Book;
use crate::library::Library;
use crate::{Result, Targets};
use aero_assets::load_font_chain;
use aero_draw::ui_bridge::ear_clip;
use aero_draw::{kind, Batch, Draw2d, DrawItem};
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::{powf, Vec2};
use aero_ui::{AeroFont, BlendMode, DrawList, Gradient};
use std::collections::BTreeMap;
use std::path::Path;

const ATLAS_SIZE: u32 = 1024;
const ATLAS_PAD: u32 = 2;
const MAX_UI_IMAGE_BYTES: usize = 32 * 1024 * 1024;

#[repr(C)]
#[derive(Clone, Copy)]
struct BlurPush {
    from: u32,
    to: u32,
    size: [u32; 2],
    offset: f32,
    mode: u32,
}

#[derive(Clone, Copy)]
struct PackedGlyph {
    uv: [f32; 4],
}

pub(crate) struct GlyphAtlas {
    image: Image,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_h: u32,
    map: BTreeMap<(u32, u16), PackedGlyph>,
    dirty: bool,
}

impl GlyphAtlas {
    fn new(gpu: &mut Gpu) -> Result<Self> {
        let pixels = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE) as usize];
        let image = gpu.image(&ImageDesc {
            width: ATLAS_SIZE,
            height: ATLAS_SIZE,
            format: Format::R8,
            ..Default::default()
        })?;
        gpu.now(|c| c.write_image(&image, 0, 0, &pixels))?;
        Ok(Self {
            image,
            pixels,
            cursor_x: ATLAS_PAD,
            cursor_y: ATLAS_PAD,
            row_h: 0,
            map: BTreeMap::new(),
            dirty: false,
        })
    }

    fn clear(&mut self) {
        self.pixels.fill(0);
        self.cursor_x = ATLAS_PAD;
        self.cursor_y = ATLAS_PAD;
        self.row_h = 0;
        self.map.clear();
        self.dirty = true;
    }

    fn get_or_raster(&mut self, font: &AeroFont, packed_gid: u32, px_size: f32) -> (Option<[f32; 4]>, bool) {
        let key_px = (px_size.clamp(4.0, 256.0) * 2.0).round() as u16;
        let key = (packed_gid, key_px);
        if let Some(g) = self.map.get(&key) {
            return (Some(g.uv), false);
        }
        let Some((w, h, bmp)) = font.rasterize_packed(packed_gid, key_px as f32 * 0.5) else {
            return (None, false);
        };
        if w == 0 || h == 0 || w + ATLAS_PAD * 2 >= ATLAS_SIZE || h + ATLAS_PAD * 2 >= ATLAS_SIZE {
            return (None, false);
        }
        let mut cleared = false;
        if self.cursor_x + w + ATLAS_PAD > ATLAS_SIZE {
            self.cursor_x = ATLAS_PAD;
            self.cursor_y += self.row_h + ATLAS_PAD;
            self.row_h = 0;
        }
        if self.cursor_y + h + ATLAS_PAD > ATLAS_SIZE {
            self.clear();
            cleared = true;
        }
        let (ox, oy) = (self.cursor_x, self.cursor_y);
        for row in 0..h {
            let src_start = (row * w) as usize;
            let dst_start = ((oy + row) * ATLAS_SIZE + ox) as usize;
            self.pixels[dst_start..dst_start + w as usize]
                .copy_from_slice(&bmp[src_start..src_start + w as usize]);
        }
        self.cursor_x += w + ATLAS_PAD;
        self.row_h = self.row_h.max(h);
        self.dirty = true;
        let inv = 1.0 / ATLAS_SIZE as f32;
        let uv = [ox as f32 * inv, oy as f32 * inv, (ox + w) as f32 * inv, (oy + h) as f32 * inv];
        self.map.insert(key, PackedGlyph { uv });
        (Some(uv), cleared)
    }

    pub(crate) fn sync(&mut self, c: &mut Commands) -> Result<()> {
        if self.dirty {
            // A panel may have read it in this frame.
            c.barrier(Commands::RASTER, Commands::COPY);
            c.write_image(&self.image, 0, 0, &self.pixels)?;
            self.dirty = false;
            c.barrier(Commands::COPY, Commands::RASTER);
        }
        Ok(())
    }

    fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_image(&self.image);
    }
}

/// By their numbers in a screen, from 1 on, with their names.
pub(crate) type UiImages = BTreeMap<u32, (Image, String)>;

/// Loads any `image=` / `src=` files declared by `.ui` screens into GPU textures keyed by 1-based ID.
pub(crate) fn load_images(ui_images: &mut UiImages, gpu: &mut Gpu, library: &Library, names: &[String]) {
    for (idx, name) in names.iter().enumerate() {
        let id = idx as u32 + 1;
        if ui_images.get(&id).is_some_and(|(_, old)| old == name) {
            continue;
        }
        let Some(path) = library.find(name) else { continue };
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let decoded = match path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
            "png" => aero_codec::decode_png(&bytes, MAX_UI_IMAGE_BYTES).ok(),
            "jpg" | "jpeg" => aero_codec::decode_jpeg(&bytes, MAX_UI_IMAGE_BYTES).ok(),
            "tga" => aero_codec::decode_tga(&bytes, MAX_UI_IMAGE_BYTES).ok(),
            _ => None,
        };
        let Some(img_data) = decoded else { continue };
        let desc = ImageDesc {
            width: img_data.width,
            height: img_data.height,
            format: Format::Rgba8,
            ..Default::default()
        };
        let Ok(img) = gpu.image(&desc) else { continue };
        if gpu.now(|c| c.write_image(&img, 0, 0, &img_data.pixels)).is_err() {
            gpu.destroy_image(&img);
            continue;
        }
        if let Some((old, _)) = ui_images.insert(id, (img, name.clone())) {
            gpu.destroy_image(&old);
        }
    }
}

/// Manages `Draw2d`, dynamic Latin+Arabic glyph atlas, UI textures, and quarter-res backdrop blur.
pub struct UiOverlay {
    pub(crate) draw2d: Draw2d,
    pub(crate) font: AeroFont,
    pub(crate) atlas: GlyphAtlas,
    pub(crate) batch: Batch,
    blur: Option<([Image; 2], [u32; 2])>,
    ui_images: UiImages,
    pub(crate) panels: Vec<crate::panels::PanelPicture>,
    pub list: DrawList,
    pub last_viewport: [u32; 2],
}

impl UiOverlay {
    pub fn new(gpu: &mut Gpu, font_dir: Option<&Path>) -> Result<Self> {
        let draw2d = Draw2d::new(gpu, Format::Rgba8)?;
        let white_tex = draw2d.white.texture;
        let atlas = GlyphAtlas::new(gpu)?;
        let (primary, fallbacks) = load_font_chain(font_dir);
        let font = AeroFont::from_chain(primary, fallbacks);
        let batch = Batch::new(1280.0, 720.0, white_tex, atlas.image.texture);
        Ok(Self {
            draw2d,
            font,
            atlas,
            batch,
            blur: None,
            ui_images: BTreeMap::new(),
            panels: Vec::new(),
            list: DrawList::default(),
            last_viewport: [0, 0],
        })
    }

    pub fn set_font_dir(&mut self, font_dir: &Path) {
        let (primary, fallbacks) = load_font_chain(Some(font_dir));
        self.font = AeroFont::from_chain(primary, fallbacks);
        self.atlas.clear();
    }

    /// The images of the screen that is shown.
    pub fn sync_images(&mut self, gpu: &mut Gpu, library: &Library, names: &[String]) {
        load_images(&mut self.ui_images, gpu, library, names);
    }

    /// Registers an RGBA8 image under `id` directly (for procedural UI textures or tests).
    pub fn register_image(&mut self, gpu: &mut Gpu, id: u32, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
        let img = gpu.image(&ImageDesc { width: w, height: h, format: Format::Rgba8, ..Default::default() })?;
        gpu.now(|c| c.write_image(&img, 0, 0, rgba))?;
        if let Some((old, _)) = self.ui_images.insert(id, (img, String::new())) {
            gpu.destroy_image(&old);
        }
        Ok(())
    }

    pub fn font(&self) -> &AeroFont {
        &self.font
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        if let Some(([a, b], _)) = self.blur {
            gpu.destroy_image(&a);
            gpu.destroy_image(&b);
        }
        for (_, (img, _)) in self.ui_images {
            gpu.destroy_image(&img);
        }
        self.panels.into_iter().for_each(|p| p.destroy(gpu));
        self.atlas.destroy(gpu);
        self.draw2d.destroy(gpu);
    }

    fn ensure_blur(&mut self, gpu: &mut Gpu, output_size: [u32; 2]) -> Result<([Image; 2], [u32; 2])> {
        let quarter = output_size.map(|n| n.div_ceil(4).max(16));
        if let Some((imgs, sz)) = self.blur {
            if sz == quarter {
                return Ok((imgs, sz));
            }
            gpu.destroy_image(&imgs[0]);
            gpu.destroy_image(&imgs[1]);
        }
        let desc = ImageDesc { width: quarter[0], height: quarter[1], format: Format::Rgba8, ..Default::default() };
        let pair = [gpu.image(&desc)?, gpu.image(&desc)?];
        self.blur = Some((pair, quarter));
        Ok((pair, quarter))
    }

    /// Runs optional backdrop blur and draws `self.list` over `targets.output` at full window resolution.
    pub fn draw(&mut self, c: &mut Commands, book: &Book, targets: &Targets) -> Result<()> {
        if self.list.quads.is_empty()
            && self.list.glyphs.is_empty()
            && self.list.paths.is_empty()
            && self.list.blurs.is_empty()
        {
            return Ok(());
        }
        let [ow, oh] = targets.output_size;
        let (vw, vh) = (ow.max(1) as f32, oh.max(1) as f32);

        let blur_tex = if !self.list.blurs.is_empty() {
            let max_r = self.list.blurs.iter().map(|b| b.radius).fold(0.0f32, f32::max).max(4.0);
            let ([blur_a, blur_b], bsz) = self.ensure_blur(c.gpu, targets.output_size)?;
            let blur_pipe = book.get("render/ui_blur.comp")?;
            let groups = [bsz[0].div_ceil(8), bsz[1].div_ceil(8), 1];
            let (off1, off2) = ((max_r * 0.14).clamp(1.0, 2.5), (max_r * 0.24).clamp(1.5, 4.0));
            c.zone("ui blur", |c| {
                c.barrier(Commands::COMPUTE | Commands::RASTER, Commands::COMPUTE);
                c.dispatch(&blur_pipe, &BlurPush { from: targets.output.texture, to: blur_a.storage, size: bsz, offset: 1.0, mode: 0 }, groups);
                c.barrier(Commands::COMPUTE, Commands::COMPUTE);
                c.dispatch(&blur_pipe, &BlurPush { from: blur_a.texture, to: blur_b.storage, size: bsz, offset: off1, mode: 1 }, groups);
                c.barrier(Commands::COMPUTE, Commands::COMPUTE);
                c.dispatch(&blur_pipe, &BlurPush { from: blur_b.texture, to: blur_a.storage, size: bsz, offset: off2, mode: 1 }, groups);
            });
            Some(blur_a.texture)
        } else {
            None
        };

        let (list, images) = (std::mem::take(&mut self.list), std::mem::take(&mut self.ui_images));
        self.fill([vw, vh], &list, &images, blur_tex);
        (self.list, self.ui_images) = (list, images);
        if self.batch.items.is_empty() {
            return Ok(());
        }
        self.atlas.sync(c)?;
        let addr = self.draw2d.upload_items(c.gpu, &self.batch.items)?;
        let count = self.batch.items.len() as u32;
        c.zone("ui", |c| {
            c.barrier(Commands::COMPUTE | Commands::COPY, Commands::RASTER);
            self.draw2d.record(c, &targets.output, None, None, addr, count);
            c.barrier(Commands::RASTER, Commands::ALL);
            Ok(())
        })
    }

    /// Everything of a list as `self.batch`.
    pub(crate) fn fill(&mut self, [vw, vh]: [f32; 2], list: &DrawList, images: &UiImages, blur_tex: Option<u32>) {
        self.batch.clear(vw, vh);
        let white_tex = self.draw2d.white.texture;
        let atlas_tex = self.atlas.image.texture;

        if let Some(btex) = blur_tex {
            let (inv_w, inv_h) = (1.0 / vw, 1.0 / vh);
            for b in &list.blurs {
                self.batch.items.push(DrawItem {
                    rect: [b.rect.x, b.rect.y, b.rect.w, b.rect.h],
                    clip: [b.clip.x, b.clip.y, b.clip.w, b.clip.h],
                    color: [1.0; 4],
                    uv: [b.rect.x * inv_w, b.rect.y * inv_h, (b.rect.x + b.rect.w) * inv_w, (b.rect.y + b.rect.h) * inv_h],
                    radii: b.radii,
                    xform: [0.0, 1.0, 1.0, 1.0],
                    meta: [kind::IMAGE, btex, 1, 0], // SMOOTH_CLAMP = 1
                    ..Default::default()
                });
            }
        }

        for q in &list.quads {
            let clip = [q.clip.x, q.clip.y, q.clip.w, q.clip.h];
            let mut flags = blend_flag(q.blend);
            let mut rect = [q.rect.x, q.rect.y, q.rect.w, q.rect.h];
            if q.transform.translate != Vec2::ZERO {
                rect[0] += q.transform.translate.x;
                rect[1] += q.transform.translate.y;
            }
            let mut item = DrawItem {
                rect,
                clip,
                color: lin_to_srgb(q.color.to_array()),
                border_color: lin_to_srgb(q.border_color.to_array()),
                radii: q.radii,
                extra: [0.0, 0.0, 0.0, if q.is_shadow { q.shadow_blur } else { q.border_width }],
                xform: [q.transform.rotation, q.transform.scale.x, q.transform.scale.y, q.opacity],
                meta: [0, white_tex, 1, 0],
                ..Default::default()
            };
            if q.is_shadow {
                flags |= kind::SHADOW;
            } else if let Some(ns) = q.nine_slice {
                if let Some((img, _)) = images.get(&ns.image_id) {
                    item.meta[1] = img.texture;
                    item.color = if q.color.w > 0.001 { lin_to_srgb(q.color.to_array()) } else { [1.0; 4] };
                    item.radii = [ns.left, ns.right, ns.top, ns.bottom];
                    item.extra = ns.uv_border.to_array();
                    flags |= kind::NINE_SLICE;
                } else {
                    flags |= kind::QUAD;
                }
            } else if let Some((img_id, uv)) = q.image {
                if let Some((img, _)) = images.get(&img_id) {
                    item.meta[1] = img.texture;
                    item.uv = uv.to_array();
                    item.color = if q.color.w > 0.001 { lin_to_srgb(q.color.to_array()) } else { [1.0; 4] };
                    flags |= kind::IMAGE;
                } else {
                    flags |= kind::QUAD;
                }
            } else if let Some(g) = q.gradient {
                match g {
                    Gradient::Linear { angle_rad, start, end } => {
                        item.color = lin_to_srgb(start.to_array());
                        item.color2 = lin_to_srgb(end.to_array());
                        item.extra[0] = angle_rad;
                        flags |= kind::QUAD | kind::FLAG_GRAD_LINEAR;
                    }
                    Gradient::Radial { center, radius, inner, outer } => {
                        item.color = lin_to_srgb(inner.to_array());
                        item.color2 = lin_to_srgb(outer.to_array());
                        item.extra[0] = center.x;
                        item.extra[1] = center.y;
                        item.extra[2] = radius;
                        flags |= kind::QUAD | kind::FLAG_GRAD_RADIAL;
                    }
                }
            } else {
                flags |= kind::QUAD;
            }
            item.meta[0] = flags;
            self.batch.items.push(item);
        }

        for p in &list.paths {
            let polys = p.path.flatten(8);
            let prev_clip = self.batch.default_clip;
            self.batch.default_clip = [p.clip.x, p.clip.y, p.clip.w, p.clip.h];
            if let Some(fill) = p.fill {
                let mut col = lin_to_srgb(fill.to_array());
                col[3] *= p.opacity;
                for poly in &polys {
                    for (a, b, d) in ear_clip(poly) {
                        self.batch.push_triangle(a, b, d, col, 0.0);
                    }
                }
            }
            if let Some((sc, width)) = p.stroke {
                let mut col = lin_to_srgb(sc.to_array());
                col[3] *= p.opacity;
                for poly in &polys {
                    for w in poly.windows(2) {
                        self.batch.push_line(w[0], w[1], width, col);
                    }
                }
            }
            self.batch.default_clip = prev_clip;
        }

        let glyph_base = self.batch.items.len();
        for attempt in 0..2 {
            self.batch.items.truncate(glyph_base);
            let mut restarted = false;
            for g in &list.glyphs {
                // `AeroFont` stores quantized font pixel size in `uv_min.x`.
                let px_size = g.uv_min.x.max(8.0);
                let (uv_opt, cleared) = self.atlas.get_or_raster(&self.font, g.glyph_id, px_size);
                if cleared && attempt == 0 {
                    restarted = true;
                    break;
                }
                let Some(uv) = uv_opt else { continue };
                let color = lin_to_srgb(g.color.to_array());
                self.batch.items.push(DrawItem {
                    rect: [g.rect.x, g.rect.y, g.rect.w, g.rect.h],
                    clip: [g.clip.x, g.clip.y, g.clip.w, g.clip.h],
                    color,
                    uv,
                    xform: [0.0, 1.0, 1.0, g.opacity],
                    // Use SMOOTH_CLAMP (1) with 2 px padded bitmaps for crisp antialiased stems.
                    meta: [kind::GLYPH_COV | blend_flag(g.blend), atlas_tex, 1, 0],
                    ..Default::default()
                });
                if g.underline {
                    let uh = (g.rect.h * 0.08).max(1.0);
                    self.batch.items.push(DrawItem {
                        rect: [g.rect.x, g.rect.y + g.rect.h, g.rect.w, uh],
                        clip: [g.clip.x, g.clip.y, g.clip.w, g.clip.h],
                        color,
                        xform: [0.0, 1.0, 1.0, g.opacity],
                        meta: [kind::QUAD | blend_flag(g.blend), white_tex, 1, 0],
                        ..Default::default()
                    });
                }
            }
            if !restarted {
                break;
            }
        }
    }
}

fn blend_flag(b: BlendMode) -> u32 {
    match b {
        BlendMode::Normal => 0,
        BlendMode::Additive => kind::FLAG_ADDITIVE,
        BlendMode::Multiply => kind::FLAG_MULTIPLY,
        BlendMode::Screen => kind::FLAG_SCREEN,
    }
}

/// Encodes linear RGB from `aero-ui` to sRGB because `targets.output` stores sRGB bytes in `Format::Rgba8`.
fn lin_to_srgb(c: [f32; 4]) -> [f32; 4] {
    let f = |x: f32| {
        let l = x.clamp(0.0, 1.0);
        if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * powf(l, 1.0 / 2.4) - 0.055 }
    };
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}
