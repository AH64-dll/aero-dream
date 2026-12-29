//! Grass around the eye. Each frame the ground in view is split into squares, near ones small, and each gets as many groups
//! of blades as it needs at its distance. `plant_grass.mesh.glsl` grows the blades.
use crate::plants::PlantPlan;
use aero_gpu::{Buffer, Commands, Gpu, Memory};
use aero_math::{Mat4, Vec3, Vec4};

/// Grass ends here. Beyond it the ground has the colour of a meadow.
const END: f32 = 84.0;
/// From here on four squares count as one, with simpler blades.
const FAR: f32 = 28.0;
/// Patches that one frame may show: their number has 8 bits.
const MAX_PATCHES: usize = 256;
const MAX_WALKERS: usize = 16;
const MAX_BLASTS: usize = 8;
/// Blades on a square metre at the eye.
const MOST: f32 = 520.0;

/// How much of [`MOST`] stands so many metres away. The shader has the same.
fn grass_share(far: f32) -> f32 {
    1.0 / (1.0 + aero_math::powf(far / 7.0, 1.7))
}

/// GPU-ready grass patch carrying a 9x9 bilinear height grid so blades hug terrain slopes.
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
    pub heights: [f32; 81],
    pub path_mask: [u32; 21],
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
            heights: [0.0; 81],
            path_mask: [0; 21],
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

/// What `plant_grass.mesh` and `plant_grass.frag` get.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GrassPush {
    pub frame: u64,
    pub patches: u64,
    pub env: u64,
    pub squares: u64,
    pub time: f32,
    pub time_before: f32,
    pub most: f32,
    pub farther: f32,
}

#[derive(Default)]
pub struct Grass {
    /// Patches, squares and what bends them.
    buffers: [Option<Buffer>; 3],
    pub groups: u32,
    pub push: GrassPush,
    /// How much less of it the player wants: 0 is all.
    pub less: f32,
}

fn frustum_planes(m: &Mat4) -> [Vec4; 5] {
    let row = |k: usize| Vec4::new(m.x[k], m.y[k], m.z[k], m.w[k]);
    let (rx, ry, rz, rw) = (row(0), row(1), row(2), row(3));
    let norm = |p: Vec4| p * (1.0 / Vec3::new(p.x, p.y, p.z).length().max(1e-6));
    [norm(rw + rx), norm(rw - rx), norm(rw + ry), norm(rw - ry), norm(rz)]
}

fn is_in_view(planes: &[Vec4; 5], center: Vec3, radius: f32) -> bool {
    planes.iter().all(|p| p.xyz().dot(center) + p.w >= -radius)
}

/// The squares of one patch that are in view, each as the shader reads it.
fn squares_of(out: &mut Vec<u32>, number: usize, p: &GrassPatchDraw, eye: Vec3, planes: &[Vec4; 5], farther: f32, part: f32) {
    let side = p.span / 8.0;
    let mut add = |x: usize, z: usize, size: usize| {
        let half = size / 2;
        let (a, b) = (p.heights[z * 9 + x], p.heights[(z + size) * 9 + x + size]);
        let wide = side * size as f32;
        let center = Vec3::new(p.corner[0] + (x as f32 + size as f32 * 0.5) * side, if half > 0 { p.heights[(z + half) * 9 + x + half] } else { (a + b) * 0.5 }, p.corner[1] + (z as f32 + size as f32 * 0.5) * side);
        let radius = wide * 0.75 + (a - b).abs() * 0.5 + 0.3;
        let far = ((center - eye).length() - radius).max(0.0) * farther;
        if far > END || !is_in_view(planes, center, radius) {
            return;
        }
        let blades = MOST * p.density * part * wide * wide * grass_share(far);
        let groups = (blades / if size > 1 { 64.0 } else { 32.0 }).ceil().min(63.0) as u32;
        let square = number as u32 | (x as u32) << 8 | (z as u32) << 11 | u32::from(size > 1) << 14;
        out.extend((0..groups).map(|group| square | group << 15));
    };
    for z in (0..8).step_by(2) {
        for x in (0..8).step_by(2) {
            let center = Vec3::new(p.corner[0] + (x + 1) as f32 * side, p.heights[(z + 1) * 9 + x + 1], p.corner[1] + (z + 1) as f32 * side);
            if (center - eye).length() * farther > FAR {
                add(x, z, 2);
            } else {
                [(0, 0), (1, 0), (0, 1), (1, 1)].iter().for_each(|(dx, dz)| add(x + dx, z + dz, 1));
            }
        }
    }
}

impl Grass {
    fn put<T: Copy>(&mut self, c: &mut Commands, which: usize, values: &[T]) -> crate::Result<u64> {
        let bytes = (values.len() * std::mem::size_of::<T>()) as u64;
        if self.buffers[which].as_ref().is_none_or(|b| b.size < bytes) {
            if let Some(old) = self.buffers[which].take() { c.gpu.destroy_buffer(&old); }
            self.buffers[which] = Some(c.gpu.buffer(bytes.next_power_of_two().max(4096), Memory::Gpu)?);
        }
        let room = c.room(bytes)?;
        room.write(0, values);
        let buffer = self.buffers[which].as_ref().ok_or("no room for grass")?;
        c.copy(&room, buffer, 0);
        Ok(buffer.address)
    }

    /// Finds the grass in view. `rows` is the height of the picture in pixels.
    pub fn prepare(&mut self, c: &mut Commands, frame: u64, plan: &PlantPlan, eye: Vec3, matrix: Mat4, wind: Vec3, times: [f32; 2], rows: u32) -> crate::Result<bool> {
        self.groups = 0;
        // Small pictures have no room for as many blades.
        let farther = (1080.0 / rows.max(1) as f32).clamp(0.75, 1.6);
        let planes = frustum_planes(&matrix);
        let mut visible: Vec<(f32, usize)> = Vec::new();
        for (i, p) in plan.grass.iter().enumerate().filter(|(_, p)| p.density > 0.05) {
            let half = p.span * 0.5;
            let center = Vec3::new(p.corner[0] + half, (p.min_y + p.max_y) * 0.5, p.corner[1] + half);
            let radius = (half * half * 2.0 + ((p.max_y - p.min_y) * 0.5).max(0.5).powi(2)).sqrt();
            let far = (center - eye).length();
            if (far - radius) * farther < END && is_in_view(&planes, center, radius) {
                visible.push((far, i));
            }
        }
        visible.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        visible.truncate(MAX_PATCHES);
        let mut squares = Vec::with_capacity(4096);
        for (number, &(_, i)) in visible.iter().enumerate() {
            squares_of(&mut squares, number, &plan.grass[i], eye, &planes, farther, 1.0 - self.less);
        }
        if squares.is_empty() {
            return Ok(false);
        }
        let chosen: Vec<GrassPatchDraw> = visible.iter().map(|&(_, i)| plan.grass[i]).collect();
        let mut env = GrassEnv { wind: [wind.x, wind.y, wind.z, plan.kind as f32], ..Default::default() };
        for (to, w) in env.walkers.iter_mut().zip(&plan.walkers) { *to = w.to_array(); }
        for (to, b) in env.blasts.iter_mut().zip(&plan.blasts) { *to = b.to_array(); }
        env.counts = [plan.walkers.len().min(MAX_WALKERS) as u32, plan.blasts.len().min(MAX_BLASTS) as u32, 0, 0];
        // A graphics chip starts at least 65535 groups in a row.
        squares.truncate(65_535);
        self.groups = squares.len() as u32;
        self.push = GrassPush {
            frame,
            patches: self.put(c, 0, &chosen)?,
            env: self.put(c, 1, &[env])?,
            squares: self.put(c, 2, &squares)?,
            time: times[0],
            time_before: times[1],
            most: MOST,
            farther,
        };
        c.barrier(Commands::COPY, Commands::RASTER);
        Ok(true)
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.buffers.iter().flatten().for_each(|b| gpu.destroy_buffer(b));
    }
}
