//! Compact 2D canopy map (`RGBA8`, 2400 m span):
//! R = forest-floor humus & canopy cover, G = sun-projected shadow,
//! B = lumpy crown dome relief height (for >300 m canopy shading), A = species foliage tint.
use crate::plants::ImpostorTreeDraw;
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::Vec3;

const CANOPY_RES: usize = 512;
const CANOPY_SPAN: f32 = 2400.0; // metres across (covers ±1200 m around eye)
const HALF_SPAN: f32 = CANOPY_SPAN * 0.5;
const TEXEL: f32 = CANOPY_SPAN / CANOPY_RES as f32;
const SNAP_M: f32 = 64.0;

/// Biome-matched tint multiplying neutral stone/boulder albedo (granite, basalt, sandstone, limestone).
pub(crate) fn stone_biome_tint(kind: u32) -> aero_math::Vec4 {
    match kind {
        1 => aero_math::Vec4::new(0.15, 0.165, 0.185, 1.0), // cool alpine granite
        2 => aero_math::Vec4::new(0.105, 0.105, 0.112, 1.0), // dark volcanic basalt
        3 => aero_math::Vec4::new(0.25, 0.11, 0.058, 1.0),  // rich canyon terracotta sandstone
        4 => aero_math::Vec4::new(0.38, 0.27, 0.16, 1.0),   // desert sandstone
        _ => aero_math::Vec4::new(0.145, 0.138, 0.128, 1.0),  // weathered dark limestone
    }
}

/// GPU parameters handed to `ground.glsl` via `whole_material_with_params`.
#[derive(Clone, Copy, Debug, Default)]
pub struct CanopyInfo {
    pub tex: u32,
    pub origin_x: f32,
    pub origin_z: f32,
    pub inv_span: f32,
}

#[derive(Default)]
pub(crate) struct CanopyMap {
    img: Option<Image>,
    buf: Vec<u8>,
    last_ver: (u64, usize),
    last_sun: Vec3,
    last_origin: [f32; 2],
}

impl CanopyMap {
    /// Re-stamps canopy litter, shadow, dome relief, and species tint if needed.
    pub fn update(
        &mut self,
        c: &mut Commands,
        trees: &[ImpostorTreeDraw],
        version: (u64, usize),
        eye: Vec3,
        sun: Vec3,
    ) -> Result<CanopyInfo> {
        if trees.is_empty() {
            return Ok(CanopyInfo::default());
        }
        let ox = ((eye.x - HALF_SPAN) / SNAP_M).floor() * SNAP_M;
        let oz = ((eye.z - HALF_SPAN) / SNAP_M).floor() * SNAP_M;
        let sun_n = sun.normalize_or(Vec3::new(0.4, 0.8, 0.4));
        let sun_moved = self.last_sun.dot(sun_n) < 0.997;
        let moved = (ox - self.last_origin[0]).abs() > 1.0 || (oz - self.last_origin[1]).abs() > 1.0;
        let need_rebuild = self.img.is_none() || self.last_ver != version || sun_moved || moved;

        if need_rebuild {
            let pixels = CANOPY_RES * CANOPY_RES * 4;
            if self.buf.len() != pixels {
                self.buf.resize(pixels, 0);
            } else {
                self.buf.fill(0);
            }
            let sy = sun_n.y.max(0.24);
            let dir_x = -sun_n.x / sy;
            let dir_z = -sun_n.z / sy;
            let dir_len = (dir_x * dir_x + dir_z * dir_z).sqrt();
            let (ux, uz) = if dir_len > 1e-4 { (dir_x / dir_len, dir_z / dir_len) } else { (1.0, 0.0) };
            let stretch = (1.0 + dir_len * 0.55).min(2.6);
            let inv_texel = 1.0 / TEXEL;
            let limit = CANOPY_RES as isize;

            for t in trees {
                if t.x < ox - 32.0 || t.x > ox + CANOPY_SPAN + 32.0 { continue; }
                if t.z < oz - 32.0 || t.z > oz + CANOPY_SPAN + 32.0 { continue; }
                let sp = t.packed & 255;
                if sp == 5 { continue; }
                let scale = 0.5 + ((t.packed >> 8) & 255) as f32 / 255.0 * 1.5;
                let base_r = match sp {
                    1 => 6.2,
                    2 => 4.8,
                    0 | 3 => 4.6,
                    _ => 4.8,
                } * scale;
                let species_tint = match sp {
                    0 | 3 => 28u8,  // cool dark evergreen spruce/pine
                    1 => 136u8,     // rich oak green
                    2 => 235u8,     // sunlit birch yellow-green
                    _ => 112u8,
                };
                // R: cover/litter, B: overlapping crown dome, A: species hue.
                stamp_crown(&mut self.buf, t.x - ox, t.z - oz, base_r * 1.28, species_tint, inv_texel, limit);
                // G: sun-projected elliptical canopy shadow offset downhill from crown.
                let crown_h = match sp { 0 | 3 => 13.0, 1 => 9.8, _ => 11.2 } * scale;
                let sh_x = t.x + dir_x * (crown_h * 0.68) - ox;
                let sh_z = t.z + dir_z * (crown_h * 0.68) - oz;
                let density = if sp == 2 { 190 } else { 238 };
                stamp_ellipse(&mut self.buf, sh_x, sh_z, base_r * 1.22, base_r * 1.08 * stretch, ux, uz, 1, density, inv_texel, limit);
            }

            if self.img.is_none() {
                self.img = Some(c.gpu.image(&ImageDesc {
                    width: CANOPY_RES as u32,
                    height: CANOPY_RES as u32,
                    mips: 1,
                    format: Format::Rgba8,
                    ..Default::default()
                })?);
            }
            if let Some(img) = &self.img {
                c.write_image(img, 0, 0, &self.buf)?;
                c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
            }
            self.last_ver = version;
            self.last_sun = sun_n;
            self.last_origin = [ox, oz];
        }
        Ok(CanopyInfo {
            tex: self.img.as_ref().map_or(0, |i| i.texture),
            origin_x: self.last_origin[0],
            origin_z: self.last_origin[1],
            inv_span: 1.0 / CANOPY_SPAN,
        })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        if let Some(img) = self.img {
            gpu.destroy_image(&img);
        }
    }
}

#[inline(always)]
fn stamp_crown(buf: &mut [u8], lx: f32, lz: f32, rad: f32, tint: u8, inv_t: f32, limit: isize) {
    let cx = lx * inv_t;
    let cz = lz * inv_t;
    let rt = (rad * inv_t).max(1.35);
    let r2 = rt * rt;
    let x0 = (cx - rt).floor() as isize;
    let x1 = (cx + rt).ceil() as isize;
    let z0 = (cz - rt).floor() as isize;
    let z1 = (cz + rt).ceil() as isize;
    for iz in z0.max(0)..=z1.min(limit - 1) {
        let dz = (iz as f32 + 0.5) - cz;
        let row = iz as usize * CANOPY_RES;
        for ix in x0.max(0)..=x1.min(limit - 1) {
            let dx = (ix as f32 + 0.5) - cx;
            let d2 = dx * dx + dz * dz;
            if d2 >= r2 { continue; }
            let u = 1.0 - d2 / r2;
            let cover = (u * (0.65 + 0.35 * u) * 245.0) as u8;
            let dome = (u.sqrt() * 240.0) as u8;
            let idx = (row + ix as usize) * 4;
            if cover > buf[idx] { buf[idx] = cover; }
            if dome > buf[idx + 2] {
                buf[idx + 2] = dome;
                buf[idx + 3] = tint;
            }
        }
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn stamp_ellipse(
    buf: &mut [u8], lx: f32, lz: f32, rx: f32, rz: f32, ux: f32, uz: f32,
    ch: usize, peak: u8, inv_t: f32, limit: isize,
) {
    let cx = lx * inv_t;
    let cz = lz * inv_t;
    let ax = (rx * inv_t).max(1.35);
    let az = (rz * inv_t).max(1.35);
    let bound = ax.max(az);
    let inv_ax2 = 1.0 / (ax * ax);
    let inv_az2 = 1.0 / (az * az);
    let x0 = (cx - bound).floor() as isize;
    let x1 = (cx + bound).ceil() as isize;
    let z0 = (cz - bound).floor() as isize;
    let z1 = (cz + bound).ceil() as isize;
    let pk = peak as f32;
    for iz in z0.max(0)..=z1.min(limit - 1) {
        let dz = (iz as f32 + 0.5) - cz;
        let row = iz as usize * CANOPY_RES;
        for ix in x0.max(0)..=x1.min(limit - 1) {
            let dx = (ix as f32 + 0.5) - cx;
            let along = dx * ux + dz * uz;
            let across = -dx * uz + dz * ux;
            let q = along * along * inv_az2 + across * across * inv_ax2;
            if q >= 1.0 { continue; }
            let u = 1.0 - q;
            let v = (u * (0.45 + 0.55 * u) * pk) as u8;
            let idx = (row + ix as usize) * 4 + ch;
            if v > buf[idx] { buf[idx] = v; }
        }
    }
}
