//! Water surfaces on the GPU. Each `Water` component uploads its height, depth, foam and flow textures only when
//! they change; one compute pass shades refraction, depth colour, reflections, caustics and foam.
use crate::book::Book;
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
    ripples_tex: u32,
}

/// Metres that the square of small waves covers, and its pixels along a side. Match `RIPPLES_WIDE` and `RIPPLES_SIDE` in water.glsl.
const WIDE: f32 = 24.0;
const SIDE: u32 = 512;
/// Seconds that they are good for: less than a tick.
const FRESH: f64 = 1.0 / 75.0;

/// The small waves that wind makes. All water shares them.
struct Ripples {
    image: Image,
    /// The time and the wind that they are of.
    made: Option<(f64, [f32; 2])>,
}

/// Push constants for `render/ripples.comp`.
#[repr(C)]
#[derive(Clone, Copy)]
struct RipplesPush {
    waves: u64,
    to: u32,
    count: u32,
    side: u32,
    wide: f32,
}

/// Every wave that goes about where the wind goes: how many radians a metre has along X and Z, how steep it is, and where it is now.
/// Each fits a whole number of times into the square. Many with sizes and ways of their own, because a few that cross draw squares.
fn ripples(wind: [f32; 2], now: f64) -> Vec<[f32; 4]> {
    const COUNT: usize = 240;
    const LONG: f32 = 1.1;
    const SHORT: f32 = 38.0;
    /// The mean square of the slope of all together.
    const ROUGH: f32 = 0.0115;
    let speed = (wind[0] * wind[0] + wind[1] * wind[1]).sqrt();
    let wind = if speed > 0.1 { [wind[0] / speed, wind[1] / speed] } else { [0.8, 0.6] };
    let still = (1.0 - speed / 3.0).clamp(0.0, 1.0);
    let base = std::f32::consts::TAU / WIDE;
    let mut out = Vec::with_capacity(COUNT / 2);
    let mut sum = 0.0;
    for i in 0..COUNT {
        let part = i as f32 / COUNT as f32;
        let (size, turn) = (LONG * aero_math::powf(SHORT / LONG, part), i as f32 * 2.399_963);
        let [x, z] = [aero_math::cos(turn), aero_math::sin(turn)].map(|v| (v * size / base).round() * base);
        let long = (x * x + z * z).sqrt().max(base);
        // They turn up slowly as the wind turns, and never jump.
        let along = ((x * wind[0] + z * wind[1]) / long / 0.9).clamp(0.0, 1.0);
        // Without wind there are only the ones that come back from all sides.
        let steep = (still + (1.0 - still) * along * along * (3.0 - 2.0 * along)) * aero_math::powf(long / LONG, -0.25);
        if steep <= 0.0 {
            continue;
        }
        sum += steep * steep * 0.5;
        let start = (i * i) as f64 * 0.7548 + i as f64 * 1.913;
        let phase = (start - (9.81 * long as f64).sqrt() * now).rem_euclid(std::f64::consts::TAU);
        out.push([x, z, steep, phase as f32]);
    }
    let all = (ROUGH / sum.max(1e-6)).sqrt();
    out.iter_mut().for_each(|w| w[2] *= all);
    out
}

impl Ripples {
    fn new(gpu: &mut Gpu) -> Result<Ripples> {
        let image = gpu.image(&ImageDesc { width: SIDE, height: SIDE, mips: 10, format: Format::Rgba16f, ..Default::default() })?;
        Ok(Ripples { image, made: None })
    }

    fn step(&mut self, c: &mut Commands, book: &Book, wind: [f32; 2], now: f64) -> Result<()> {
        // A picture every 240th of a second needs no new waves each time. Every tick still has its own.
        if self.made.is_some_and(|(then, old)| old == wind && (0.0..FRESH).contains(&(now - then))) {
            return Ok(());
        }
        self.made = Some((now, wind));
        // What is the same for all pixels is worked out once.
        let waves: Vec<[[f32; 4]; 2]> = ripples(wind, now)
            .into_iter()
            .map(|w| {
                let square = w[0] * w[0] + w[1] * w[1];
                let (slope, drag) = (w[2] / square.sqrt(), w[2] * 1.8 / square);
                [w, [w[0] * slope, w[1] * slope, w[0] * drag, w[1] * drag]]
            })
            .collect();
        let push = RipplesPush { waves: c.data(&waves)?, to: self.image.storage, count: waves.len() as u32, side: SIDE, wide: WIDE };
        // Other pictures may still look at the last ones.
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        c.dispatch(&book.get("render/ripples.comp")?, &push, [SIDE / 8, SIDE / 8, 1]);
        crate::draw::smaller(c, &book.get("render/half.comp")?, &self.image, true, 3e4, (0, 0.0));
        c.barrier(Commands::COMPUTE, Commands::COMPUTE);
        Ok(())
    }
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
        c.write_image_of(&self.height_foam, 0, 0, &state.height_foam)?;
        c.write_image_of(&self.flow, 0, 0, &state.flow)?;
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
    ripples: Option<Ripples>,
}

fn light(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { aero_math::powf((c + 0.055) / 1.055, 2.4) }
}

impl Waters {
    pub fn destroy(self, gpu: &mut Gpu) {
        self.live.into_iter().for_each(|l| l.destroy(gpu));
        self.ripples.iter().for_each(|r| gpu.destroy_image(&r.image));
    }

    /// Uploads any changed water grids and builds the GPU water list for this frame.
    pub fn step(&mut self, c: &mut Commands, book: &Book, library: &Library, scene: &Scene, part: f32) -> Result<ReadyWater> {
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
            let wind = [scene.sky.wind.x, scene.sky.wind.z];
            let ripples_tex = if plan.states.iter().any(|s| s.has_water) {
                if self.ripples.is_none() {
                    self.ripples = Some(Ripples::new(c.gpu)?);
                }
                self.ripples.as_mut().map(|r| c.zone("ripples", |c| r.step(c, book, wind, now)).map(|()| r.image.texture)).transpose()?.unwrap_or(0)
            } else {
                0
            };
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
                    wind,
                    net: water.net,
                    glints: water.glints,
                    mirror: water.mirror,
                    edge: state.edge,
                    ripples_tex,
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
