//! Compact 2D canopy map (`RG8`: R = forest-floor leaf litter/AO, G = sun-projected far tree shadow).
//! Updated only when visible impostors change, the sun moves meaningfully, or the camera shifts far.
use crate::plants::ImpostorTreeDraw;
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::Vec3;

const CANOPY_RES: usize = 512;
const CANOPY_SPAN: f32 = 1600.0; // metres across (covers ±800 m around eye)
const HALF_SPAN: f32 = CANOPY_SPAN * 0.5;
const TEXEL: f32 = CANOPY_SPAN / CANOPY_RES as f32;
const SNAP_M: f32 = 64.0;

/// Biome-matched tint multiplying neutral stone/boulder albedo (granite, basalt, sandstone, limestone).
pub(crate) fn stone_biome_tint(kind: u32) -> aero_math::Vec4 {
    match kind {
        1 => aero_math::Vec4::new(0.16, 0.175, 0.195, 1.0), // cool alpine granite
        2 => aero_math::Vec4::new(0.11, 0.11, 0.115, 1.0),  // dark volcanic basalt
        3 => aero_math::Vec4::new(0.25, 0.11, 0.058, 1.0),  // rich canyon terracotta sandstone
        4 => aero_math::Vec4::new(0.38, 0.27, 0.16, 1.0),   // desert sandstone
        _ => aero_math::Vec4::new(0.22, 0.21, 0.195, 1.0),  // weathered limestone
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
    /// Re-stamps canopy litter and sun-projected shadow if needed and returns shader sampling info.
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
        let sun_moved = self.last_sun.dot(sun_n) < 0.997; // ~4.5 degrees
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
            // Elongate cast shadow along sun angle so low morning/evening sun casts long shadows.
            let stretch = (1.0 + dir_len * 0.55).min(2.6);
            let inv_texel = 1.0 / TEXEL;
            let limit = CANOPY_RES as isize;

            for t in trees {
                if t.x < ox - 32.0 || t.x > ox + CANOPY_SPAN + 32.0 { continue; }
                if t.z < oz - 32.0 || t.z > oz + CANOPY_SPAN + 32.0 { continue; }
                let sp = t.packed & 255;
                if sp == 5 { continue; } // leafless dead snag casts minimal crown canopy
                let scale = 0.5 + ((t.packed >> 8) & 255) as f32 / 255.0 * 1.5;
                let base_r = match sp {
                    1 => 4.9, // broad oak crown
                    2 => 3.7, // airy birch
                    0 | 3 => 3.4, // conifer
                    _ => 3.8, // palm
                } * scale;
                // R channel: straight-down litter/humus circle directly beneath tree crown.
                stamp_circle(&mut self.buf, t.x - ox, t.z - oz, base_r * 1.35, 0, 210, inv_texel, limit);
                // G channel: soft sun-projected elliptical canopy shadow offset downhill from crown.
                let crown_h = match sp { 0 | 3 => 7.2, 1 => 5.6, _ => 6.2 } * scale;
                let sh_x = t.x + dir_x * (crown_h * 0.72) - ox;
                let sh_z = t.z + dir_z * (crown_h * 0.72) - oz;
                let density = if sp == 2 { 175 } else { 225 };
                stamp_ellipse(&mut self.buf, sh_x, sh_z, base_r * 1.18, base_r * 1.05 * stretch, ux, uz, 1, density, inv_texel, limit);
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
#[allow(clippy::too_many_arguments)]
fn stamp_circle(
    buf: &mut [u8], lx: f32, lz: f32, rad: f32, ch: usize, peak: u8, inv_t: f32, limit: isize,
) {
    let cx = lx * inv_t;
    let cz = lz * inv_t;
    let rt = (rad * inv_t).max(1.2);
    let r2 = rt * rt;
    let x0 = (cx - rt).floor() as isize;
    let x1 = (cx + rt).ceil() as isize;
    let z0 = (cz - rt).floor() as isize;
    let z1 = (cz + rt).ceil() as isize;
    let pk = peak as f32;
    for iz in z0.max(0)..=z1.min(limit - 1) {
        let dz = (iz as f32 + 0.5) - cz;
        let row = iz as usize * CANOPY_RES;
        for ix in x0.max(0)..=x1.min(limit - 1) {
            let dx = (ix as f32 + 0.5) - cx;
            let d2 = dx * dx + dz * dz;
            if d2 >= r2 { continue; }
            let u = 1.0 - d2 / r2;
            let v = (u * u * pk) as u8;
            let idx = (row + ix as usize) * 4 + ch;
            if v > buf[idx] { buf[idx] = v; }
        }
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn stamp_ellipse(
    buf: &mut [u8],
    lx: f32,
    lz: f32,
    rx: f32,
    rz: f32,
    ux: f32,
    uz: f32,
    ch: usize,
    peak: u8,
    inv_t: f32,
    limit: isize,
) {
    let cx = lx * inv_t;
    let cz = lz * inv_t;
    let ax = (rx * inv_t).max(1.25);
    let az = (rz * inv_t).max(1.25);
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
