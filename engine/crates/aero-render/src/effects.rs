//! Particles of the world's `effect` components. They live on the GPU, and only pictures know about them.
use crate::library::Library;
use crate::scene::{EffectSeen, Scene};
use crate::water_plan::WaterSplash;
use crate::{Eye, Result, Targets};
use aero_fx::{presets, EmitShape, EmitterDesc, FxView, GpuEmitter, GpuFxSystem, RangeF32};
use aero_gpu::{Commands, Format, Gpu};
use aero_math::{Mat4, Vec3};
use std::collections::BTreeMap;

/// Reserved key in `order` for the shared water-splash emitter.
const SPLASH_KEY: u32 = u32::MAX;
const SPLASH_LIFE: f64 = 1.15;

struct Live {
    generation: u32,
    kind: String,
    /// Bursts seen, and how much room was made for particles.
    burst: u32,
    room: u32,
    color: Vec3,
    base: EmitterDesc,
    emitter: GpuEmitter,
}

pub(crate) struct Effects {
    system: GpuFxSystem,
    live: BTreeMap<u32, Live>,
    splashes: Option<GpuEmitter>,
    last_splash: u64,
    splash_until: f64,
    splash_at: Vec3,
    time: f64,
}

/// Longer than this and nothing is left of what flew before.
const CATCH_UP: f64 = 2.0;
/// The renderer's sun is about 20, and fire should still be seen in daylight.
const SHINES: f32 = 5.0;

impl Effects {
    pub fn new(gpu: &mut Gpu) -> Result<Effects> {
        Ok(Effects {
            system: GpuFxSystem::new(gpu, Format::Rgba16f)?,
            live: BTreeMap::new(),
            splashes: None,
            last_splash: 0,
            splash_until: 0.0,
            splash_at: Vec3::ZERO,
            time: 0.0,
        })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.live.into_values().for_each(|l| l.emitter.destroy(gpu));
        if let Some(em) = self.splashes {
            em.destroy(gpu);
        }
        self.system.destroy(gpu);
    }

    /// True while water splashes are waiting to spawn or still flying through the air.
    pub fn has_splashes(&self, now: f64, library: &Library) -> bool {
        now <= self.splash_until || library.water(|w| w.has_recent_splashes(now))
    }

    /// Moves the particles on to the scene's time. Gives those to draw, by their distance and their entity's index.
    pub fn step(
        &mut self,
        c: &mut Commands,
        targets: &Targets,
        scene: &Scene,
        eye: &Eye,
        matrix: Mat4,
        sky: u32,
        part: f32,
        airs: &crate::air::Airs,
        library: &Library,
    ) -> Result<(Vec<(f32, u32)>, FxView)> {
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let is_past = now < self.time - 0.1;
        let passed = if is_past { 0.0 } else { (now - self.time).max(0.0) };
        let prev_time = self.time;
        if is_past || passed > 0.0 {
            self.time = now;
        }
        if is_past {
            self.last_splash = 0;
            self.splash_until = 0.0;
            if let Some(em) = self.splashes.as_mut() {
                c.barrier(Commands::ALL, Commands::COPY);
                em.start(c)?;
            }
        }
        let gone: Vec<u32> = self.live.keys().copied().filter(|i| is_past || !scene.effects.iter().any(|e| e.entity.index == *i)).collect();
        for index in gone {
            if let Some(old) = self.live.remove(&index) {
                old.emitter.destroy(c.gpu);
            }
        }
        let (sun, sun_color, _) = scene.sun(part);
        let (right, up) = (eye.place.rotation * Vec3::X, eye.place.rotation * Vec3::Y);
        let view = FxView {
            view_proj: columns(&matrix),
            inv_view_proj: columns(&matrix.inverse()),
            camera_pos: eye.place.position.to_array(),
            camera_right: right.to_array(),
            camera_up: up.to_array(),
            screen_size: targets.output_size,
            depth_tex: targets.topped_depth.texture,
            light_dir: sun.to_array(),
            light_color: (sun_color * (1.0 / std::f32::consts::PI)).to_array(),
            gain: SHINES,
            sky_tex: sky,
            sky_light: scene.sky.light,
            ..FxView::default()
        };
        let mut order = Vec::new();
        for seen in &scene.effects {
            let Some(place) = scene.place(seen.entity, part) else { continue };
            // Weather is wherever the camera is.
            let at = if seen.is_weather() { eye.place.position + Vec3::Y * 6.0 } else { place.position };
            // There it is real smoke.
            if airs.takes(&seen.kind, at) || !self.ready(c, seen, now)? {
                continue;
            }
            let Some(live) = self.live.get_mut(&seen.entity.index) else { continue };
            aim(live, seen, at, place.rotation, scene);
            if live.color != seen.effect.color {
                live.color = seen.effect.color;
                tint(live);
                live.emitter.set_curves(c)?;
            }
            let mut left = passed.min(CATCH_UP);
            if live.emitter.emitter_time == 0.0 {
                left = (now - seen.since).clamp(scene.dt as f64, CATCH_UP);
            }
            while left > 1e-6 {
                let step = if left > 0.05 { 1.0 / 30.0 } else { left };
                live.emitter.step(c, &self.system, step as f32, &view)?;
                left -= step;
            }
            order.push(((at - eye.place.position).dot(eye.place.rotation * -Vec3::Z), seen.entity.index));
        }
        self.step_splashes(c, scene, eye, library, &view, now, prev_time, passed, &mut order)?;
        c.barrier(Commands::COMPUTE | Commands::COPY, Commands::RASTER | Commands::COMPUTE);
        Ok((order, view))
    }

    fn step_splashes(
        &mut self,
        c: &mut Commands,
        scene: &Scene,
        eye: &Eye,
        library: &Library,
        view: &FxView,
        now: f64,
        prev_time: f64,
        passed: f64,
        order: &mut Vec<(f32, u32)>,
    ) -> Result<()> {
        let mut fresh: Vec<WaterSplash> = library.water(|w| w.splashes_after(self.last_splash));
        fresh.retain(|s| s.time <= now + 0.05 && now - s.time < CATCH_UP);
        fresh.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.id.cmp(&b.id)));
        if fresh.is_empty() && now > self.splash_until {
            return Ok(());
        }
        if self.splashes.is_none() {
            let mut desc = presets::water_splash();
            desc.max_particles = 2048;
            desc.rate = 0.0;
            desc.bursts.clear();
            desc.looping = true;
            self.splashes = Some(GpuEmitter::new_in(c, desc, 0x51a5_4001, true)?);
        }
        let Some(em) = self.splashes.as_mut() else { return Ok(()) };
        if let Some(last) = fresh.last() {
            self.splash_at = last.at;
        }
        let earliest = fresh.first().map_or(now, |s| s.time);
        let mut cursor = if passed > 0.0 {
            prev_time.max(now - CATCH_UP).min(earliest)
        } else {
            earliest.max(now - CATCH_UP)
        };
        let mut idx = 0usize;
        let spawn_due = |em: &mut GpuEmitter, c: &mut Commands, sys: &GpuFxSystem, idx: &mut usize, until_t: f64, last_id: &mut u64, splash_until: &mut f64| -> Result<()> {
            while *idx < fresh.len() && fresh[*idx].time <= until_t + 1e-4 {
                let s = fresh[*idx];
                *idx += 1;
                *last_id = (*last_id).max(s.id);
                *splash_until = (*splash_until).max(s.time + SPLASH_LIFE);
                let r = aero_math::powf(s.size.max(0.005), 1.0 / 3.0).clamp(0.18, 2.5);
                let spd = (s.speed * 0.72).clamp(2.6, 15.0);
                let count = (36.0 + 48.0 * r * (s.speed * 0.28).clamp(0.5, 3.0)).clamp(36.0, 320.0) as u32;
                em.desc.origin = s.at + Vec3::Y * 0.1;
                em.desc.direction = Vec3::Y;
                em.desc.shape = EmitShape::Cone { angle_rad: 0.65, radius: (r * 0.48).clamp(0.14, 1.9) };
                em.desc.size = RangeF32::new((0.18 * r.sqrt()).clamp(0.12, 0.55), (0.38 * r.sqrt()).clamp(0.24, 1.05));
                em.desc.speed = RangeF32::new(spd * 0.55, spd * 1.28);
                em.desc.wind = scene.sky.wind * 0.25;
                em.spawn_burst(c, sys, count)?;
            }
            Ok(())
        };
        let mut stepped = false;
        while cursor + 1e-6 < now {
            let step = (now - cursor).min(1.0 / 30.0);
            spawn_due(em, c, &self.system, &mut idx, cursor + 0.5 * step, &mut self.last_splash, &mut self.splash_until)?;
            em.step(c, &self.system, step as f32, view)?;
            cursor += step;
            stepped = true;
        }
        spawn_due(em, c, &self.system, &mut idx, now + 0.05, &mut self.last_splash, &mut self.splash_until)?;
        if !stepped && !fresh.is_empty() {
            em.step(c, &self.system, scene.dt.max(1.0 / 60.0), view)?;
        }
        if now <= self.splash_until {
            order.push(((self.splash_at - eye.place.position).dot(eye.place.rotation * -Vec3::Z), SPLASH_KEY));
        }
        Ok(())
    }

    /// In a pass that is open.
    pub fn draw(&self, c: &mut Commands, index: u32, view: &FxView) -> Result<()> {
        if index == SPLASH_KEY {
            return self.splashes.as_ref().map_or(Ok(()), |em| self.system.draw_emitter(c, em, view));
        }
        self.live.get(&index).map_or(Ok(()), |live| self.system.draw_emitter(c, &live.emitter, view))
    }

    /// Makes or restarts what an entity needs. `false` if there is no such effect.
    fn ready(&mut self, c: &mut Commands, seen: &EffectSeen, now: f64) -> Result<bool> {
        let (index, e) = (seen.entity.index, &seen.effect);
        let room = e.amount.ceil().max(1.0) as u32;
        let is_same = self.live.get(&index).is_some_and(|l| l.generation == seen.entity.generation && l.kind == seen.kind && l.room == room);
        if !is_same {
            if let Some(old) = self.live.remove(&index) {
                old.emitter.destroy(c.gpu);
            }
            let Some(mut base) = presets::by_name(&seen.kind) else { return Ok(false) };
            base.max_particles *= room as usize;
            let bounces = matches!(seen.kind.as_str(), "sparks" | "rain" | "splash" | "water_splash" | "explosion" | "leaves" | "snow");
            let emitter = GpuEmitter::new_in(c, base.clone(), index as u64 + 1, bounces)?;
            let live = Live { generation: seen.entity.generation, kind: seen.kind.clone(), burst: e.burst, room, color: Vec3::ONE, base, emitter };
            self.live.insert(index, live);
            return Ok(true);
        }
        let Some(live) = self.live.get_mut(&index) else { return Ok(false) };
        if live.burst != e.burst {
            live.burst = e.burst;
            if live.base.looping {
                live.emitter.queue_burst(((live.base.rate * 0.5).max(16.0) * e.amount) as u32);
            } else if now - seen.since < CATCH_UP {
                c.barrier(Commands::ALL, Commands::COPY);
                live.emitter.start(c)?;
            }
        }
        Ok(true)
    }
}

fn tint(live: &mut Live) {
    let k = live.color;
    live.emitter.desc.color_over_life = live.base.color_over_life.clone();
    for (_, c) in &mut live.emitter.desc.color_over_life.keys {
        *c = aero_math::Vec4::new(c.x * k.x, c.y * k.y, c.z * k.z, c.w);
    }
}

/// Puts the component's numbers and the entity's place into the emitter.
fn aim(live: &mut Live, seen: &EffectSeen, at: Vec3, turn: aero_math::Quat, scene: &Scene) {
    let (e, base, desc) = (&seen.effect, &live.base, &mut live.emitter.desc);
    let is_on = e.on != 0;
    desc.origin = at;
    desc.direction = turn * base.direction;
    desc.rate = if is_on { base.rate * e.amount } else { 0.0 };
    for (now, was) in desc.bursts.iter_mut().zip(&base.bursts) {
        now.count = if is_on { (was.count as f32 * e.amount) as u32 } else { 0 };
    }
    let k = e.size;
    desc.size = aero_fx::RangeF32::new(base.size.min * k, base.size.max * k);
    let quick = k.sqrt();
    desc.speed = aero_fx::RangeF32::new(base.speed.min * quick, base.speed.max * quick);
    desc.shape = match &base.shape {
        EmitShape::Cone { angle_rad, radius } => EmitShape::Cone { angle_rad: *angle_rad, radius: radius * k },
        EmitShape::Box(half) => EmitShape::Box(*half * k),
        EmitShape::Sphere { radius, shell } => EmitShape::Sphere { radius: radius * k, shell: *shell },
        other => other.clone(),
    };
    let feels = match seen.kind.as_str() {
        "smoke" | "snow" | "leaves" => 0.5,
        "rain" | "fire" | "dust" => 0.25,
        _ => 0.0,
    };
    desc.wind = base.wind + scene.sky.wind * feels;
}

fn columns(m: &Mat4) -> [[f32; 4]; 4] {
    [m.x.to_array(), m.y.to_array(), m.z.to_array(), m.w.to_array()]
}
