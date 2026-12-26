//! Plants on the GPU: scattered trees, bushes, stones, and flowers (clusters, rays, motion vectors),
//! tightly bounded grass patches (procedural mesh shader), and up to 65k far 8-direction forest
//! impostors culled in a compute pass and rendered straight into the G-buffer with dither fade.
use crate::plant_impostor::{ImpostorFrame, IMP_SPECIES};
use aero_gpu::{Buffer, Commands, Gpu, Memory};
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3, Vec4};
use aero_world::Entity;

/// How many grass workgroups may run per 16 m patch at closest range.
pub const GRASS_GROUPS_PER_PATCH: u32 = 16;
/// Far cutoff in metres beyond which grass blades have thinned smoothly to zero.
pub const GRASS_MAX_DIST: f32 = 96.0;
/// Near impostor crossfade band matching the 3D tree cutoff (~115 m).
pub const IMP_NEAR_START: f32 = 82.0;
pub const IMP_NEAR_END: f32 = 112.0;
/// Far horizon impostor fade blending seamlessly into darkened forest-floor ground.
pub const IMP_FAR_START: f32 = 1050.0;
pub const IMP_FAR_END: f32 = 1480.0;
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
    pub pad2: [f32; 3],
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
            pad2: [0.0; 3],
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
}

/// Plant, grass, and horizon forest impostor scene data supplied by the terrain system.
#[derive(Default)]
pub struct PlantPlan {
    pub entity: Entity,
    pub version: u64,
    pub items: Vec<PlantDraw>,
    pub impostors: Vec<ImpostorTreeDraw>,
    pub impostor_version: u64,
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
    uploaded_imp_ver: u64,
    vis_buf: Option<Buffer>,
    vis_cap: u64,
    pub args_buf: Option<Buffer>,
    frame_buf: Option<Buffer>,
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
        time: f32,
    ) -> crate::Result<u32> {
        if plan.style_simple || plan.impostors.is_empty() || color_tex == 0 || normal_tex == 0 {
            return Ok(0);
        }
        let count = plan.impostors.len().min(65_536);
        let need_upload = self.uploaded_imp_ver != plan.impostor_version || self.tree_buf.is_none();
        if need_upload {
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
            room.write(0, &plan.impostors[..count]);
            c.copy(&room, self.tree_buf.as_ref().unwrap(), 0);
            self.tree_count = count as u32;
            self.uploaded_imp_ver = plan.impostor_version;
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
        };
        Ok(self.tree_count)
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        for b in [self.patch_buf, self.env_buf, self.tree_buf, self.vis_buf, self.args_buf, self.frame_buf] {
            if let Some(buf) = b { gpu.destroy_buffer(&buf); }
        }
    }
}

fn frustum_planes(m: &Mat4) -> [Vec4; 5] {
    let row = |k: usize| Vec4::new(m.x[k], m.y[k], m.z[k], m.w[k]);
    let (rx, ry, rz, rw) = (row(0), row(1), row(2), row(3));
    let norm = |p: Vec4| p * (1.0 / Vec3::new(p.x, p.y, p.z).length().max(1e-6));
    [norm(rw + rx), norm(rw - rx), norm(rw + ry), norm(rw - ry), norm(rz)]
}

/// Computes deterministic wind-sway tilt rows for a tree/bush at `time`.
pub fn wind_rows(pos: Vec3, yaw: f32, scale: f32, sway: f32, wind: Vec3, time: f32) -> (Mat4, Vec3) {
    let _ = Vec2::ZERO;
    let rot_y = Quat::from_axis_angle(Vec3::Y, yaw);
    let base = Affine { position: pos, rotation: rot_y, scale: Vec3::splat(scale) }.matrix();
    if sway <= 0.0 { return (base, pos); }
    let speed = (wind.x * wind.x + wind.z * wind.z).sqrt().min(20.0);
    if speed < 0.05 { return (base, pos); }
    let (dir_x, dir_z) = (wind.x / speed, wind.z / speed);
    let phase = pos.x * 0.13 + pos.z * 0.17;
    let gust = 0.55 + 0.45 * aero_math::sin(time * (1.1 + speed * 0.11) + phase)
        + 0.20 * aero_math::sin(time * 2.7 + phase * 1.9);
    let lean = (speed * 0.012 * sway * gust).clamp(-0.14, 0.14);
    let axis = Vec3::new(dir_z, 0.0, -dir_x).normalize_or(Vec3::X);
    let rot = Quat::from_axis_angle(axis, lean) * rot_y;
    (Affine { position: pos, rotation: rot, scale: Vec3::splat(scale) }.matrix(), pos)
}
