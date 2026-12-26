//! Plants on the GPU: scattered trees, bushes, stones, and flowers (going through clusters, rays, and motion
//! vectors) plus tightly bounded grass patches drawn by a procedural mesh shader directly into the G-buffer.
use aero_gpu::{Buffer, Commands, Gpu, Memory};
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3, Vec4};
use aero_world::Entity;

/// How many grass workgroups may run per 16 m patch at closest range.
pub const GRASS_GROUPS_PER_PATCH: u32 = 16;
/// Far cutoff in metres beyond which grass blades have thinned smoothly to zero.
pub const GRASS_MAX_DIST: f32 = 96.0;
/// Maximum grass patches sent to the GPU per frame (closest visible first).
const MAX_PATCHES: usize = 192;
const MAX_WALKERS: usize = 16;
const MAX_BLASTS: usize = 8;

/// One tree, bush, stone, boulder, or flower instance for rendering.
#[derive(Clone, Debug)]
pub struct PlantDraw {
    pub position: Vec3,
    pub yaw: f32,
    pub scale: f32,
    pub shape_name: &'static str,
    /// Bending multiplier from `sky.wind` (0 for stones/boulders).
    pub wind_sway: f32,
    pub is_still: bool,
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

/// Plant and grass scene data supplied each tick by the ground/terrain system.
#[derive(Default)]
pub struct PlantPlan {
    pub entity: Entity,
    pub version: u64,
    pub items: Vec<PlantDraw>,
    pub grass: Vec<GrassPatchDraw>,
    pub walkers: Vec<Vec4>,
    /// Recent blasts: `xyz` world position, `w` effective flatten radius.
    pub blasts: Vec<Vec4>,
    /// Active terrain biome kind so grass color harmonizes with the ground beneath it.
    pub kind: u32,
}

#[derive(Default)]
pub(crate) struct Plants {
    patch_buf: Option<Buffer>,
    patch_cap: u64,
    env_buf: Option<Buffer>,
    pub patch_count: u32,
    pub push: GrassPush,
    last_time: Option<f32>,
}

impl Plants {
    /// Returns true if a grass patch AABB intersects the camera frustum planes and lies within `GRASS_MAX_DIST`.
    fn patch_visible(p: &GrassPatchDraw, eye: Vec3, planes: &[Vec4; 5]) -> Option<f32> {
        let half = p.span * 0.5;
        let cx = p.corner[0] + half;
        let cz = p.corner[1] + half;
        let cy = (p.min_y + p.max_y) * 0.5;
        let center = Vec3::new(cx, cy, cz);
        let ry = ((p.max_y - p.min_y) * 0.5).max(0.5);
        let radius = (half * half * 2.0 + ry * ry).sqrt();
        let dist = (center - eye).length();
        if dist - radius > GRASS_MAX_DIST {
            return None;
        }
        for pl in planes {
            if pl.xyz().dot(center) + pl.w < -radius {
                return None;
            }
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
            if let Some(old) = self.patch_buf.take() {
                c.gpu.destroy_buffer(&old);
            }
            let cap = patch_bytes.next_power_of_two().max(4096);
            self.patch_buf = Some(c.gpu.buffer(cap, Memory::Gpu)?);
            self.patch_cap = cap;
        }
        let mut env = GrassEnv {
            wind: [wind.x, wind.y, wind.z, (plan.kind as f32)],
            walkers: [[0.0; 4]; MAX_WALKERS],
            blasts: [[0.0; 4]; MAX_BLASTS],
            counts: [0; 4],
        };
        let nw = plan.walkers.len().min(MAX_WALKERS);
        for (i, w) in plan.walkers.iter().take(nw).enumerate() {
            env.walkers[i] = w.to_array();
        }
        let nb = plan.blasts.len().min(MAX_BLASTS);
        for (i, b) in plan.blasts.iter().take(nb).enumerate() {
            env.blasts[i] = b.to_array();
        }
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
            frame: frame_addr,
            patches: pbuf.address,
            env: ebuf.address,
            time,
            time_before,
            patch_count: self.patch_count,
            pad: 0,
        };
        Ok(true)
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        if let Some(b) = self.patch_buf {
            gpu.destroy_buffer(&b);
        }
        if let Some(b) = self.env_buf {
            gpu.destroy_buffer(&b);
        }
    }
}

/// Extracts five view frustum planes (left, right, bottom, top, near) matching `cull.comp.glsl`.
fn frustum_planes(m: &Mat4) -> [Vec4; 5] {
    let row = |k: usize| Vec4::new(m.x[k], m.y[k], m.z[k], m.w[k]);
    let (rx, ry, rz, rw) = (row(0), row(1), row(2), row(3));
    let norm = |p: Vec4| {
        let len = Vec3::new(p.x, p.y, p.z).length().max(1e-6);
        p * (1.0 / len)
    };
    [norm(rw + rx), norm(rw - rx), norm(rw + ry), norm(rw - ry), norm(rz)]
}

/// Computes deterministic wind-sway tilt rows for a tree/bush at `time` (for current or previous frame).
pub fn wind_rows(pos: Vec3, yaw: f32, scale: f32, sway: f32, wind: Vec3, time: f32) -> (Mat4, Vec3) {
    let _ = Vec2::ZERO;
    let rot_y = Quat::from_axis_angle(Vec3::Y, yaw);
    let base = Affine { position: pos, rotation: rot_y, scale: Vec3::splat(scale) }.matrix();
    if sway <= 0.0 {
        return (base, pos);
    }
    let speed = (wind.x * wind.x + wind.z * wind.z).sqrt().min(20.0);
    if speed < 0.05 {
        return (base, pos);
    }
    let dir_x = wind.x / speed;
    let dir_z = wind.z / speed;
    let phase = pos.x * 0.13 + pos.z * 0.17;
    let gust = 0.55 + 0.45 * aero_math::sin(time * (1.1 + speed * 0.11) + phase)
        + 0.20 * aero_math::sin(time * 2.7 + phase * 1.9);
    let lean = (speed * 0.012 * sway * gust).clamp(-0.14, 0.14);
    let axis = Vec3::new(dir_z, 0.0, -dir_x).normalize_or(Vec3::X);
    let rot = Quat::from_axis_angle(axis, lean) * rot_y;
    let tilted = Affine { position: pos, rotation: rot, scale: Vec3::splat(scale) }.matrix();
    (tilted, pos)
}
