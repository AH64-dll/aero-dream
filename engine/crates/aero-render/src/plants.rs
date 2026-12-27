//! Plants on the GPU: scattered trees, bushes, stones, and flowers (clusters, rays, motion vectors),
//! tightly bounded grass patches (procedural mesh shader), and up to 65k far 8-direction forest
//! impostors culled in a compute pass and rendered straight into the G-buffer with dither fade.
use crate::data::{MaterialData, HOLES};
use crate::draw::SHINE;
use crate::kept::Kept;
use crate::mesh::Stock;
use crate::plant_atlas::PlantAtlasPaths;
use crate::plant_canopy::{stone_biome_tint, CanopyInfo, CanopyMap};
use crate::plant_impostor::{upload_impostor_atex, ImpostorAtlas, ImpostorFrame, IMP_SPECIES};
use aero_gpu::{Buffer, Commands, Gpu, Image, Memory, Structure};
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3, Vec4};
use aero_world::Entity;
use std::collections::BTreeSet;

/// How many grass workgroups may run per 10 m patch at closest range.
pub const GRASS_GROUPS_PER_PATCH: u32 = 32;
/// Far cutoff in metres beyond which grass blades have thinned smoothly to zero.
pub const GRASS_MAX_DIST: f32 = 86.0;
/// Near impostor crossfade band matching the 3D tree cutoff (~92 m).
pub const IMP_NEAR_START: f32 = 72.0;
pub const IMP_NEAR_END: f32 = 94.0;
/// Far canopy crossfade band matching the rough RGBA8 canopy domes beyond ~380 m.
pub const IMP_FAR_START: f32 = 380.0;
pub const IMP_FAR_END: f32 = 560.0;
const MAX_PATCHES: usize = 192;
const MAX_WALKERS: usize = 16;
const MAX_BLASTS: usize = 8;

/// One tree, bush, stone, boulder, or flower instance for near 3D rendering.
#[derive(Clone, Debug)]
pub struct PlantDraw {
    pub position: Vec3,
    pub yaw: f32,
    pub scale: f32,
    pub shape_name: &'static str,
    pub wind_sway: f32,
    pub is_still: bool,
}

/// Compact 16-byte GPU record matching `ImpostorTree` in `aero-terrain` and GLSL shaders.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ImpostorTreeDraw {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub packed: u32,
}

/// GPU-ready 16 m grass patch carrying a 5x5 bilinear height grid so blades hug terrain slopes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GrassPatchDraw {
    pub corner: [f32; 2],
    pub span: f32,
    pub min_y: f32,
    pub max_y: f32,
    pub density: f32,
    pub seed: u32,
    pub pad: u32,
    pub heights: [f32; 25],
    pub path_mask: [u32; 7],
}

impl Default for GrassPatchDraw {
    fn default() -> Self {
        Self {
            corner: [0.0; 2],
            span: 16.0,
            min_y: 0.0,
            max_y: 1.0,
            density: 1.0,
            seed: 0,
            pad: 0,
            heights: [0.0; 25],
            path_mask: [0; 7],
        }
    }
}

/// Shared wind/walker/blast state read by `shaders/render/plant_grass.mesh.glsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GrassEnv {
    pub wind: [f32; 4],
    pub walkers: [[f32; 4]; MAX_WALKERS],
    pub blasts: [[f32; 4]; MAX_BLASTS],
    pub counts: [u32; 4],
}

/// Push constants for `plant_grass.mesh` and `plant_grass.frag` (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GrassPush {
    pub frame: u64,
    pub patches: u64,
    pub env: u64,
    pub time: f32,
    pub time_before: f32,
    pub patch_count: u32,
    pub pad: u32,
}

/// Push constants for `plant_impostor_cull.comp.glsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ImpostorCullPush {
    pub frame: u64,
    pub trees: u64,
    pub vis: u64,
    pub args: u64,
    pub tree_count: u32,
    pub near_fade: f32,
    pub far_fade: f32,
    pub view: u32,
}

/// Push constants for `plant_impostor.mesh.glsl` and `plant_impostor.frag.glsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ImpostorDrawPush {
    pub frame: u64,
    pub trees: u64,
    pub vis: u64,
    pub args: u64,
    pub frames: u64,
    pub color_tex: u32,
    pub normal_tex: u32,
    pub time: f32,
    pub time_before: f32,
    pub near_start: f32,
    pub near_end: f32,
    pub far_start: f32,
    pub far_end: f32,
    pub wind: [f32; 2],
}

/// A tree that no longer stands: where it stood, and its trunk, or the logs that are left of it.
#[derive(Clone, Debug, Default)]
pub struct Felled {
    pub stood: Vec3,
    pub is_broken: bool,
    pub parts: Vec<Log>,
}

/// The middle of a piece of a trunk after this tick, and after the two before.
#[derive(Clone, Copy, Debug, Default)]
pub struct Log {
    pub now: (Vec3, Quat),
    pub before: (Vec3, Quat),
    pub earlier: (Vec3, Quat),
    pub radius: f32,
    pub half: f32,
}

impl Log {
    /// In the picture `part` of the way through a tick, and in the one a tick before that.
    pub fn at(&self, part: f32) -> [(Vec3, Quat); 2] {
        let mix = |a: (Vec3, Quat), b: (Vec3, Quat)| (a.0.lerp(b.0, part), a.1.nlerp(b.1, part));
        [mix(self.before, self.now), mix(self.earlier, self.before)]
    }
}

/// The same for a tree from every source, whatever rounding did to its place.
pub(crate) fn spot(x: f32, z: f32) -> [i32; 2] {
    [x, z].map(|v| (v * 16.0).round() as i32)
}

/// Plant, grass, and horizon forest impostor scene data supplied by the terrain system.
#[derive(Default)]
pub struct PlantPlan {
    pub entity: Entity,
    pub version: u64,
    pub items: Vec<PlantDraw>,
    pub impostors: Vec<ImpostorTreeDraw>,
    pub impostor_version: u64,
    pub felled: Vec<Felled>,
    pub grass: Vec<GrassPatchDraw>,
    pub walkers: Vec<Vec4>,
    pub blasts: Vec<Vec4>,
    pub kind: u32,
    pub style_simple: bool,
}

#[derive(Default)]
pub(crate) struct Plants {
    patch_buf: Option<Buffer>,
    patch_cap: u64,
    env_buf: Option<Buffer>,
    pub patch_count: u32,
    pub push: GrassPush,
    last_time: Option<f32>,
    tree_buf: Option<Buffer>,
    tree_cap: u64,
    tree_count: u32,
    /// The version of the far trees, and how many of them were felled.
    uploaded_imp_ver: (u64, usize),
    vis_buf: Option<Buffer>,
    vis_cap: u64,
    pub args_buf: Option<Buffer>,
    frame_buf: Option<Buffer>,
    imp_color_img: Option<Image>,
    imp_normal_img: Option<Image>,
    foliage_imgs: [Option<Image>; 3],
    birch_imgs: [Option<Image>; 3],
    bark_imgs: [Option<Image>; 3],
    rock_imgs: [Option<Image>; 3],
    canopy: CanopyMap,
    pub imp_cull_push: ImpostorCullPush,
    pub imp_draw_push: ImpostorDrawPush,
}

impl Plants {
    fn patch_visible(p: &GrassPatchDraw, eye: Vec3, planes: &[Vec4; 5]) -> Option<f32> {
        let half = p.span * 0.5;
        let center = Vec3::new(p.corner[0] + half, (p.min_y + p.max_y) * 0.5, p.corner[1] + half);
        let ry = ((p.max_y - p.min_y) * 0.5).max(0.5);
        let radius = (half * half * 2.0 + ry * ry).sqrt();
        let dist = (center - eye).length();
        if dist - radius > GRASS_MAX_DIST { return None; }
        for pl in planes {
            if pl.xyz().dot(center) + pl.w < -radius { return None; }
        }
        Some(dist)
    }

    /// Uploads nearby frustum-visible grass patches and wind/walker/blast state for the mesh shader pass.
    pub fn prepare(
        &mut self,
        c: &mut Commands,
        frame_addr: u64,
        plan: &PlantPlan,
        eye: Vec3,
        matrix: Mat4,
        wind: Vec3,
        time: f32,
    ) -> crate::Result<bool> {
        let time_before = self.last_time.unwrap_or(time);
        self.last_time = Some(time);
        if plan.grass.is_empty() {
            self.patch_count = 0;
            return Ok(false);
        }
        let planes = frustum_planes(&matrix);
        let mut visible: Vec<(f32, usize)> = Vec::new();
        for (i, p) in plan.grass.iter().enumerate() {
            if p.density > 0.05 {
                if let Some(d) = Self::patch_visible(p, eye, &planes) {
                    visible.push((d, i));
                }
            }
        }
        if visible.is_empty() {
            self.patch_count = 0;
            return Ok(false);
        }
        visible.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        visible.truncate(MAX_PATCHES);
        let chosen: Vec<GrassPatchDraw> = visible.iter().map(|&(_, i)| plan.grass[i]).collect();

        let patch_bytes = (chosen.len() * std::mem::size_of::<GrassPatchDraw>()) as u64;
        if self.patch_buf.is_none() || self.patch_cap < patch_bytes {
            if let Some(old) = self.patch_buf.take() { c.gpu.destroy_buffer(&old); }
            let cap = patch_bytes.next_power_of_two().max(4096);
            self.patch_buf = Some(c.gpu.buffer(cap, Memory::Gpu)?);
            self.patch_cap = cap;
        }
        let mut env = GrassEnv {
            wind: [wind.x, wind.y, wind.z, plan.kind as f32],
            walkers: [[0.0; 4]; MAX_WALKERS],
            blasts: [[0.0; 4]; MAX_BLASTS],
            counts: [0; 4],
        };
        let nw = plan.walkers.len().min(MAX_WALKERS);
        for (i, w) in plan.walkers.iter().take(nw).enumerate() { env.walkers[i] = w.to_array(); }
        let nb = plan.blasts.len().min(MAX_BLASTS);
        for (i, b) in plan.blasts.iter().take(nb).enumerate() { env.blasts[i] = b.to_array(); }
        env.counts = [nw as u32, nb as u32, 0, 0];

        let env_bytes = std::mem::size_of::<GrassEnv>() as u64;
        if self.env_buf.is_none() {
            self.env_buf = Some(c.gpu.buffer(env_bytes.max(256), Memory::Gpu)?);
        }
        let pbuf = self.patch_buf.as_ref().unwrap();
        let ebuf = self.env_buf.as_ref().unwrap();
        let room_p = c.room(patch_bytes)?;
        room_p.write(0, &chosen);
        c.copy(&room_p, pbuf, 0);
        let room_e = c.room(env_bytes)?;
        room_e.write(0, &[env]);
        c.copy(&room_e, ebuf, 0);
        c.barrier(Commands::COPY, Commands::RASTER);

        self.patch_count = chosen.len() as u32;
        self.push = GrassPush {
            frame: frame_addr, patches: pbuf.address, env: ebuf.address,
            time, time_before, patch_count: self.patch_count, pad: 0,
        };
        Ok(true)
    }

    /// Uploads resident full-resolution foliage cutout and birch bark atlases once so near trees start sharp.
    pub fn ensure_plant_images(&mut self, c: &mut Commands, pa: &PlantAtlasPaths) -> crate::Result<([u32; 4], [u32; 4])> {
        let srgb = [true, false, false];
        for i in 0..3 {
            if self.foliage_imgs[i].is_none() {
                self.foliage_imgs[i] = Some(upload_impostor_atex(c, &pa.foliage[i], srgb[i])?);
            }
            if self.birch_imgs[i].is_none() {
                self.birch_imgs[i] = Some(upload_impostor_atex(c, &pa.birch_bark[i], srgb[i])?);
            }
        }
        let ids = |arr: &[Option<Image>; 3]| {
            [arr[0].as_ref().unwrap().texture, arr[1].as_ref().unwrap().texture, arr[2].as_ref().unwrap().texture, 0]
        };
        Ok((ids(&self.foliage_imgs), ids(&self.birch_imgs)))
    }

    /// Uploads resident full-resolution bark PBR maps once so descriptor slots never churn mid-frame.
    pub fn ensure_bark_images(&mut self, c: &mut Commands, files: &[aero_assets::PictureFile; 4]) -> crate::Result<[u32; 4]> {
        let srgb = [true, false, false];
        for i in 0..3 {
            if self.bark_imgs[i].is_none() {
                if let aero_assets::PictureFile::Ready(path) = &files[i] {
                    self.bark_imgs[i] = Some(upload_impostor_atex(c, path, srgb[i])?);
                }
            }
        }
        Ok([
            self.bark_imgs[0].as_ref().map_or(0, |img| img.texture),
            self.bark_imgs[1].as_ref().map_or(0, |img| img.texture),
            self.bark_imgs[2].as_ref().map_or(0, |img| img.texture),
            0,
        ])
    }

    /// The numbers of what `plant_look` paints with. 0 is not there yet.
    pub fn images(&self) -> [[u32; 4]; 4] {
        let ids = |all: &[Option<Image>; 3]| {
            let id = |i: usize| all[i].as_ref().map_or(0, |image| image.texture);
            [id(0), id(1), id(2), 0]
        };
        [&self.foliage_imgs, &self.birch_imgs, &self.bark_imgs, &self.rock_imgs].map(ids)
    }

    /// Uploads resident full-resolution rock PBR maps once so boulders never look like smooth grey clay.
    pub fn ensure_rock_images(&mut self, c: &mut Commands, files: &[aero_assets::PictureFile; 4]) -> crate::Result<[u32; 4]> {
        let srgb = [true, false, false];
        for i in 0..3 {
            if self.rock_imgs[i].is_none() {
                if let aero_assets::PictureFile::Ready(path) = &files[i] {
                    self.rock_imgs[i] = Some(upload_impostor_atex(c, path, srgb[i])?);
                }
            }
        }
        Ok([
            self.rock_imgs[0].as_ref().map_or(0, |img| img.texture),
            self.rock_imgs[1].as_ref().map_or(0, |img| img.texture),
            self.rock_imgs[2].as_ref().map_or(0, |img| img.texture),
            0,
        ])
    }

    /// Uploads resident full-resolution impostor albedo/normal atlases once so distant trees never start blurry.
    pub fn ensure_impostor_images(&mut self, c: &mut Commands, imp: &ImpostorAtlas) -> crate::Result<(u32, u32)> {
        if self.imp_color_img.is_none() {
            self.imp_color_img = Some(upload_impostor_atex(c, &imp.color, true)?);
        }
        if self.imp_normal_img.is_none() {
            self.imp_normal_img = Some(upload_impostor_atex(c, &imp.normal, false)?);
        }
        Ok((self.imp_color_img.as_ref().unwrap().texture, self.imp_normal_img.as_ref().unwrap().texture))
    }

    /// Uploads compact horizon impostor tree instances when changed and resets indirect draw args.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_impostors(
        &mut self,
        c: &mut Commands,
        frame_addr: u64,
        plan: &PlantPlan,
        frames: &[ImpostorFrame; IMP_SPECIES],
        color_tex: u32,
        normal_tex: u32,
        wind: Vec3,
        time: f32,
    ) -> crate::Result<u32> {
        if plan.style_simple || plan.impostors.is_empty() || color_tex == 0 || normal_tex == 0 {
            return Ok(0);
        }
        let version = (plan.impostor_version, plan.felled.len());
        let need_upload = self.uploaded_imp_ver != version || self.tree_buf.is_none();
        if need_upload {
            let gone: BTreeSet<[i32; 2]> = plan.felled.iter().map(|f| spot(f.stood.x, f.stood.z)).collect();
            let standing: Vec<ImpostorTreeDraw> =
                plan.impostors.iter().filter(|t| gone.is_empty() || !gone.contains(&spot(t.x, t.z))).copied().take(65_536).collect();
            let count = standing.len();
            if count == 0 {
                self.tree_count = 0;
                self.uploaded_imp_ver = version;
                return Ok(0);
            }
            let bytes = (count * std::mem::size_of::<ImpostorTreeDraw>()) as u64;
            if self.tree_buf.is_none() || self.tree_cap < bytes {
                if let Some(old) = self.tree_buf.take() { c.gpu.destroy_buffer(&old); }
                if let Some(old) = self.vis_buf.take() { c.gpu.destroy_buffer(&old); }
                let cap = bytes.next_power_of_two().max(65_536);
                self.tree_buf = Some(c.gpu.buffer(cap, Memory::Gpu)?);
                self.tree_cap = cap;
                let vcap = (count as u64 * 4).next_power_of_two().max(16_384);
                self.vis_buf = Some(c.gpu.buffer(vcap, Memory::Gpu)?);
                self.vis_cap = vcap;
            }
            let room = c.room(bytes)?;
            room.write(0, &standing);
            c.copy(&room, self.tree_buf.as_ref().unwrap(), 0);
            self.tree_count = count as u32;
            self.uploaded_imp_ver = version;
        }
        if self.args_buf.is_none() {
            self.args_buf = Some(c.gpu.buffer(32, Memory::Gpu)?);
        }
        if self.frame_buf.is_none() {
            let fbytes = (IMP_SPECIES * std::mem::size_of::<ImpostorFrame>()) as u64;
            let fb = c.gpu.buffer(fbytes.max(128), Memory::Gpu)?;
            let room = c.room(fbytes)?;
            room.write(0, frames);
            c.copy(&room, &fb, 0);
            self.frame_buf = Some(fb);
        }
        // Reset indirect draw args `(groupCountX=0, y=1, z=1, count=0)`.
        let zero = c.room(16)?;
        zero.write(0, &[0u32, 1, 1, 0]);
        c.copy(&zero, self.args_buf.as_ref().unwrap(), 0);
        c.barrier(Commands::COPY, Commands::COMPUTE | Commands::INDIRECT);

        let time_before = self.last_time.unwrap_or(time);
        let t_addr = self.tree_buf.as_ref().unwrap().address;
        let v_addr = self.vis_buf.as_ref().unwrap().address;
        let a_addr = self.args_buf.as_ref().unwrap().address;
        let f_addr = self.frame_buf.as_ref().unwrap().address;
        self.imp_cull_push = ImpostorCullPush {
            frame: frame_addr, trees: t_addr, vis: v_addr, args: a_addr,
            tree_count: self.tree_count, near_fade: IMP_NEAR_START - 6.0, far_fade: IMP_FAR_END + 6.0, view: 0,
        };
        self.imp_draw_push = ImpostorDrawPush {
            frame: frame_addr, trees: t_addr, vis: v_addr, args: a_addr, frames: f_addr,
            color_tex, normal_tex, time, time_before,
            near_start: IMP_NEAR_START, near_end: IMP_NEAR_END,
            far_start: IMP_FAR_START, far_end: IMP_FAR_END,
            wind: [wind.x, wind.z],
        };
        Ok(self.tree_count)
    }

    pub fn update_canopy(&mut self, c: &mut Commands, plan: &PlantPlan, eye: Vec3, sun: Vec3) -> crate::Result<CanopyInfo> {
        if plan.style_simple || plan.impostors.is_empty() { return Ok(CanopyInfo::default()); }
        self.canopy.update(c, &plan.impostors, (plan.impostor_version, plan.felled.len()), eye, sun)
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.canopy.destroy(gpu);
        for b in [self.patch_buf, self.env_buf, self.tree_buf, self.vis_buf, self.args_buf, self.frame_buf] {
            if let Some(buf) = b { gpu.destroy_buffer(&buf); }
        }
        for i in [self.imp_color_img, self.imp_normal_img] { if let Some(img) = i { gpu.destroy_image(&img); } }
        for i in self.foliage_imgs.into_iter().chain(self.birch_imgs).chain(self.bark_imgs).chain(self.rock_imgs) { if let Some(img) = i { gpu.destroy_image(&img); } }
    }
}

fn frustum_planes(m: &Mat4) -> [Vec4; 5] {
    let row = |k: usize| Vec4::new(m.x[k], m.y[k], m.z[k], m.w[k]);
    let (rx, ry, rz, rw) = (row(0), row(1), row(2), row(3));
    let norm = |p: Vec4| p * (1.0 / Vec3::new(p.x, p.y, p.z).length().max(1e-6));
    [norm(rw + rx), norm(rw - rx), norm(rw + ry), norm(rw - ry), norm(rz)]
}

/// Computes multi-scale traveling wind gusts and torsional branch wobble tied to `sky.wind`.
pub fn wind_rows(pos: Vec3, yaw: f32, scale: f32, sway: f32, wind: Vec3, time: f32) -> (Mat4, Vec3) {
    let _ = Vec2::ZERO;
    let rot_y = Quat::from_axis_angle(Vec3::Y, yaw);
    let base = Affine { position: pos, rotation: rot_y, scale: Vec3::splat(scale) }.matrix();
    if sway <= 0.0 { return (base, pos); }
    let speed = (wind.x * wind.x + wind.z * wind.z).sqrt().min(22.0);
    if speed < 0.05 { return (base, pos); }
    let (dir_x, dir_z) = (wind.x / speed, wind.z / speed);
    let downwind = pos.x * dir_x + pos.z * dir_z;
    let crosswind = pos.x * (-dir_z) + pos.z * dir_x;
    let wave_spd = 4.5 + speed * 1.15;
    let squall = 0.50 + 0.50 * aero_math::sin((downwind - time * wave_spd) * 0.075 + crosswind * 0.032);
    let eddy = aero_math::sin((downwind - time * wave_spd * 1.45) * 0.24 + crosswind * 0.19);
    let crown = aero_math::sin(time * (0.95 + speed * 0.09) + pos.x * 0.17 + pos.z * 0.21);
    let flutter = aero_math::sin(time * 3.1 + pos.x * 0.83 - pos.z * 0.71) * 0.16;
    let lean = (speed * 0.011 * sway * (0.42 + squall * 0.78 + eddy * 0.26 + crown * 0.22 + flutter)).clamp(-0.16, 0.16);
    let side_lean = (speed * 0.0042 * sway * (eddy * 0.65 + crown * 0.45)).clamp(-0.06, 0.06);
    let axis = Vec3::new(dir_z, 0.0, -dir_x).normalize_or(Vec3::X);
    let cross_axis = Vec3::new(dir_x, 0.0, dir_z).normalize_or(Vec3::Z);
    let rot = Quat::from_axis_angle(axis, lean) * Quat::from_axis_angle(cross_axis, side_lean) * rot_y;
    (Affine { position: pos, rotation: rot, scale: Vec3::splat(scale) }.matrix(), pos)
}

/// A part of a plant in this picture, for all plants of the same shape.
pub(crate) struct PlantPart {
    pub mesh: u32,
    pub material: u32,
    pub clusters: u32,
    pub structure: Option<Structure>,
    pub leaves: Option<Structure>,
    pub cut: Option<Structure>,
}

/// Whether its leaves and bark are on the pictures that forests share.
pub(crate) fn is_forest_plant(name: &str) -> bool {
    name.starts_with("plant_") && !name.starts_with("plant_simple")
}

/// How a part of a plant looks, or `None` while its pictures aren't there. `images` are those of leaves, of birch bark,
/// of other bark and of rock.
pub(crate) fn plant_look(name: &str, look: &aero_assets::CookedMaterial, is_simple: bool, images: [[u32; 4]; 4], kind: u32) -> Option<MaterialData> {
    let [leaf, birch, bark, rock] = images;
    let is_stone = name == "plant_stone" || name == "plant_boulder";
    let is_wooden = !is_stone && !name.starts_with("plant_flower");
    let paint = if is_wooden && !is_simple && look.waxy > 0.35 { Some((leaf, 1u8)) }
        else if is_wooden && look.waxy <= 0.1 { Some((if name.contains("birch") { birch } else { bark }, 2u8)) }
        else if is_stone && rock[0] != 0 { Some((rock, 3u8)) }
        else { None };
    if paint.is_some_and(|(imgs, _)| imgs[0] == 0) {
        return None;
    }
    let color = if is_stone { stone_biome_tint(kind) } else { Vec4::from_array(look.base_color) };
    let plain = MaterialData {
        color, shine: Vec3::from_array(look.emissive) * (look.emissive_strength * SHINE),
        roughness: look.roughness, cutoff: 0.4, clear: look.transmission, coat: look.clearcoat,
        coat_rough: look.clearcoat_roughness.clamp(0.045, 0.3), fuzz: look.fuzz, waxy: look.waxy,
        repeat: Vec2::ONE, ..Default::default()
    };
    Some(match paint {
        Some((imgs, 1)) => MaterialData { images: imgs, flags: plain.flags | HOLES, roughness: 0.92, ..plain },
        Some((imgs, 2)) => MaterialData {
            images: imgs, roughness: 1.0,
            repeat: if imgs == birch { Vec2::new(1.0, 1.4) } else { Vec2::new(1.6, 2.2) },
            color: if imgs == birch { Vec4::new(0.84, 0.81, 0.76, 1.0) } else { Vec4::new(0.48, 0.36, 0.27, 1.0) },
            ..plain
        },
        Some((imgs, 3)) => MaterialData {
            images: imgs, roughness: 0.94, repeat: Vec2::splat(1.8),
            color: stone_biome_tint(kind) * 2.2, ..plain
        },
        _ => plain,
    })
}

/// The parts of a shape whose images are there.
pub(crate) fn plant_parts(kept: &mut Kept, name: &'static str, stock: &Stock, is_simple: bool, images: [[u32; 4]; 4], kind: u32) -> Vec<PlantPart> {
    let looks = stock.model.cooked.materials();
    let mut out = Vec::new();
    for mesh in stock.meshes.iter().filter(|m| m.part.cluster_count > 0) {
        let own = mesh.part.material_index;
        let look = looks.get(own as usize).copied().unwrap_or_default();
        let Some(data) = plant_look(name, &look, is_simple, images, kind) else { continue };
        let has_leaves = data.flags & HOLES != 0;
        let material = kept.plant_material((name, own), || data);
        out.push(PlantPart { mesh: kept.push_mesh(mesh.data), material, clusters: mesh.part.cluster_count, structure: mesh.structure, leaves: mesh.leaves.filter(|_| has_leaves), cut: mesh.cut.filter(|_| has_leaves) });
    }
    out
}
