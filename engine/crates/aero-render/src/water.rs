//! Water surfaces on the GPU. Each `Water` component uploads its height, depth, foam and flow textures only when
//! they change; one compute pass shades refraction, depth colour, reflections, caustics and foam.
use crate::library::Library;
use crate::scene::Scene;
use crate::water_plan::{WaterState, MOST_WATERS};
use crate::Result;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::Vec3;
use aero_world::Entity;

/// Matches `Water` in `shaders/render/water.glsl` field by field.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct WaterGpu {
    corner: [f32; 2],
    size: [i32; 2],
    cell: f32,
    base_y: f32,
    low_y: f32,
    surf_min: f32,
    surf_max: f32,
    clear: f32,
    wave_amp: f32,
    wave_freq: f32,
    color: Vec3,
    time: f32,
    flow: Vec3,
    height_tex: u32,
    flow_tex: u32,
    open: u32,
    wind: [f32; 2],
    net: f32,
    glints: f32,
    mirror: f32,
    edge: f32,
}

/// Push constants for `render/water.comp`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct WaterPush {
    pub frame: u64,
    pub waters: u64,
    pub count: u32,
    pub behind: u32,
    pub to: u32,
    pub motion: u32,
    /// How much water flies in front of each pixel, or 0.
    pub spray: u32,
    pub seconds: f32,
}

/// Push constants for `render/spray.vert`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct SprayPush {
    pub frame: u64,
    pub drops: u64,
    /// Seconds from the tick that they come from to the picture. Not above 0.
    pub late: f32,
}
/// Matches `PARTS` in `spray.glsl`.
pub(crate) const PARTS: u32 = 6;
/// Matches `COARSE` there.
pub(crate) const COARSE: u32 = 2;

struct LiveWater {
    entity: Entity,
    size: [u32; 2],
    version: u64,
    height_foam: Image,
    flow: Image,
}

impl LiveWater {
    fn new(gpu: &mut Gpu, size: [u32; 2], entity: Entity) -> Result<LiveWater> {
        let height_foam = gpu.image(&ImageDesc { width: size[0], height: size[1], format: Format::Rgba16f, ..Default::default() })?;
        let flow = match gpu.image(&ImageDesc { width: size[0], height: size[1], format: Format::Rg16f, ..Default::default() }) {
            Ok(img) => img,
            Err(why) => {
                gpu.destroy_image(&height_foam);
                return Err(why);
            }
        };
        Ok(LiveWater { entity, size, version: 0, height_foam, flow })
    }

    fn destroy(self, gpu: &mut Gpu) {
        gpu.destroy_image(&self.height_foam);
        gpu.destroy_image(&self.flow);
    }

    fn upload(&mut self, c: &mut Commands, state: &WaterState) -> Result<bool> {
        if self.version == state.version {
            return Ok(false);
        }
        self.version = state.version;
        let bytes = |slice: &[u16]| -> &[u8] {
            // Safe: `u16` has no padding and is aligned to 2 bytes, always valid as bytes.
            unsafe { std::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), slice.len() * 2) }
        };
        c.write_image(&self.height_foam, 0, 0, bytes(&state.height_foam))?;
        c.write_image(&self.flow, 0, 0, bytes(&state.flow))?;
        Ok(true)
    }
}

/// Ready to hand to `render/water.comp`.
#[derive(Clone, Copy, Default)]
pub(crate) struct ReadyWater {
    pub list: u64,
    pub count: u32,
    pub drops: u64,
    pub drop_count: u32,
}

#[derive(Default)]
pub(crate) struct Waters {
    live: Vec<LiveWater>,
}

fn light(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { aero_math::powf((c + 0.055) / 1.055, 2.4) }
}

impl Waters {
    pub fn destroy(self, gpu: &mut Gpu) {
        self.live.into_iter().for_each(|l| l.destroy(gpu));
    }

    /// Uploads any changed water grids and builds the GPU water list for this frame.
    pub fn step(&mut self, c: &mut Commands, library: &Library, scene: &Scene, part: f32) -> Result<ReadyWater> {
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let placed: Vec<_> = scene.waters.iter().filter_map(|(e, w)| Some((*e, *w, scene.place(*e, part)?.position))).collect();
        library.water(|plan| {
            plan.sync(&placed, now);
            let old = std::mem::take(&mut self.live);
            for live in old {
                if plan.states.iter().any(|s| s.entity == live.entity && s.size == live.size) {
                    self.live.push(live);
                } else {
                    live.destroy(c.gpu);
                }
            }
            let mut gpu_list: Vec<WaterGpu> = Vec::with_capacity(plan.states.len().min(MOST_WATERS));
            let mut uploaded = false;
            for state in &plan.states {
                if !state.has_water || gpu_list.len() >= MOST_WATERS {
                    continue;
                }
                let Some((_, water, _)) = placed.iter().find(|p| p.0 == state.entity) else { continue };
                let at = match self.live.iter().position(|l| l.entity == state.entity) {
                    Some(i) => i,
                    None => {
                        self.live.push(LiveWater::new(c.gpu, state.size, state.entity)?);
                        self.live.len() - 1
                    }
                };
                let live = &mut self.live[at];
                uploaded |= live.upload(c, state)?;
                let color = Vec3::new(light(water.color.x), light(water.color.y), light(water.color.z));
                // Interpolate swell phase smoothly between physics ticks.
                let swell_time = if state.from_physics {
                    state.sim_time + (part - 1.0) * scene.dt
                } else {
                    now as f32
                };
                gpu_list.push(WaterGpu {
                    corner: state.corner,
                    size: state.size.map(|n| n as i32),
                    cell: state.cell,
                    base_y: state.base_y,
                    low_y: state.low_y,
                    surf_min: state.surf_min,
                    surf_max: state.surf_max,
                    clear: water.clear.max(0.05),
                    wave_amp: water.wave_amp.max(0.0),
                    wave_freq: water.wave_freq.clamp(0.05, 10.0),
                    color,
                    time: swell_time,
                    flow: water.flow,
                    height_tex: live.height_foam.texture,
                    flow_tex: live.flow.texture,
                    open: water.open,
                    wind: [scene.sky.wind.x, scene.sky.wind.z],
                    net: water.net,
                    glints: water.glints,
                    mirror: water.mirror,
                    edge: state.edge,
                });
            }
            if uploaded {
                c.barrier(Commands::COPY, Commands::COMPUTE);
            }
            if gpu_list.is_empty() {
                return Ok(ReadyWater::default());
            }
            let drops: Vec<[f32; 8]> = plan.states.iter().flat_map(|s| s.flying.iter().copied()).collect();
            let list = if drops.is_empty() { 0 } else { c.data(&drops)? };
            Ok(ReadyWater { list: c.data(&gpu_list)?, count: gpu_list.len() as u32, drops: list, drop_count: drops.len() as u32 })
        })
    }
}
