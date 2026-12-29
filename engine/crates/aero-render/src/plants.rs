//! Plants on the GPU: scattered trees, bushes, stones, and flowers (clusters, rays, motion vectors),
//! tightly bounded grass patches (procedural mesh shader), and up to 65k far 8-direction forest
//! impostors culled in a compute pass and rendered straight into the G-buffer with dither fade.
use crate::data::{MaterialData, HOLES};
use crate::draw::SHINE;
use crate::kept::Kept;
use crate::mesh::Stock;
use crate::plant_atlas::PlantAtlasPaths;
use crate::plant_grass::{Grass, GrassPatchDraw};
use crate::plant_canopy::{stone_biome_tint, CanopyInfo, CanopyMap};
use crate::plant_impostor::{upload_impostor_atex, ImpostorAtlas, ImpostorFrame, IMP_SPECIES};
use aero_gpu::{Buffer, Commands, Gpu, Image, Memory, Structure};
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3, Vec4};
use aero_world::Entity;
use std::collections::BTreeSet;

/// Near impostor crossfade band matching the 3D tree cutoff (~92 m).
pub const IMP_NEAR_START: f32 = 72.0;
pub const IMP_NEAR_END: f32 = 94.0;
/// Far canopy crossfade band matching the rough RGBA8 canopy domes beyond ~380 m.
pub const IMP_FAR_START: f32 = 380.0;
pub const IMP_FAR_END: f32 = 560.0;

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
    /// How much nearer flat pictures take the place of trees, for weak cards: 0 is at 94 metres.
    pub nearer: f32,
    pub grass: Grass,
    /// When this frame is, and when the one before was.
    times: [f32; 2],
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
    pub fn times(&self) -> [f32; 2] {
        self.times
    }

    pub fn start(&mut self, time: f32) {
        self.times = [time, if self.times[0] == 0.0 { time } else { self.times[0] }];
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
        // No groups and no trees yet, and for cards without mesh shaders no instances of six corners.
        let zero = c.room(32)?;
        zero.write(0, &[0u32, 1, 1, 0, 6, 0, 0, 0]);
        c.copy(&zero, self.args_buf.as_ref().unwrap(), 0);
        c.barrier(Commands::COPY, Commands::COMPUTE | Commands::INDIRECT);

        let [time, time_before] = self.times;
        let t_addr = self.tree_buf.as_ref().unwrap().address;
        let v_addr = self.vis_buf.as_ref().unwrap().address;
        let a_addr = self.args_buf.as_ref().unwrap().address;
        let f_addr = self.frame_buf.as_ref().unwrap().address;
        let near = 1.0 - self.nearer;
        self.imp_cull_push = ImpostorCullPush {
            frame: frame_addr, trees: t_addr, vis: v_addr, args: a_addr,
            tree_count: self.tree_count, near_fade: IMP_NEAR_START * near - 6.0, far_fade: IMP_FAR_END + 6.0, view: 0,
        };
        self.imp_draw_push = ImpostorDrawPush {
            frame: frame_addr, trees: t_addr, vis: v_addr, args: a_addr, frames: f_addr,
            color_tex, normal_tex, time, time_before,
            near_start: IMP_NEAR_START * near, near_end: IMP_NEAR_END * near,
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
        self.grass.destroy(gpu);
        for b in [self.tree_buf, self.vis_buf, self.args_buf, self.frame_buf] {
            if let Some(buf) = b { gpu.destroy_buffer(&buf); }
        }
        for i in [self.imp_color_img, self.imp_normal_img] { if let Some(img) = i { gpu.destroy_image(&img); } }
        for i in self.foliage_imgs.into_iter().chain(self.birch_imgs).chain(self.bark_imgs).chain(self.rock_imgs) { if let Some(img) = i { gpu.destroy_image(&img); } }
    }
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
        Some((imgs, 1)) => MaterialData { images: imgs, flags: plain.flags | HOLES, roughness: 1.0, ..plain },
        Some((imgs, 2)) => MaterialData {
            images: imgs, roughness: 1.0,
            repeat: Vec2::ONE,
            ..plain
        },
        Some((imgs, 3)) => MaterialData {
            images: imgs, roughness: 0.94, repeat: Vec2::splat(0.6),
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
