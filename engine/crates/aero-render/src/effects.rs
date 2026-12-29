//! Particles of the world's `effect` components, sharing one GPU pool (`GpuPoolFx`),
//! scene lamps, water splashes, and rate-limited physics impact dust bursts.
use crate::library::Library;
use crate::scene::{EffectSeen, Scene};
use crate::water_plan::WaterSplash;
use crate::{Eye, Result, Targets};
use aero_fx::{
    presets, slice_bounds, Attractor, EmitShape, EmitterDesc, FxBody, FxLight, FxView, GpuPoolFx,
    PoolEmitterHandle, RangeF32, DEPTH_SLICES, MAX_FX_BODIES,
};
use aero_gpu::{Commands, Format, Gpu};
use aero_math::{Mat4, Vec3};
use std::collections::BTreeMap;

const POOL_CAPACITY: usize = 200_000;
const SPLASH_SLOTS: usize = 8;
const SPLASH_LIFE: f64 = 1.15;
const DUST_SLOTS: usize = 12;
const DUST_LIFE: f64 = 1.6;
const CATCH_UP: f64 = 2.0;
/// Explosions whose particles are alive at the same time.
const BOOM_SLOTS: usize = 64;
const BOOM_LIFE: f64 = 4.5;
/// How far the fire of the preset goes.
const BOOM_FIRE: f32 = 3.2;
const SHINES: f32 = 5.0;

/// One physics impact event rendered as a material-tinted dust puff.
#[derive(Clone, Copy, Debug)]
pub struct ImpactDust {
    pub at: Vec3,
    pub speed: f32,
    pub color: [f32; 3],
}

struct Live {
    generation: u32,
    kind: String,
    burst: u32,
    room: u32,
    color: Vec3,
    base: EmitterDesc,
    handle: PoolEmitterHandle,
}

pub(crate) struct Effects {
    pool: GpuPoolFx,
    live: BTreeMap<u32, Live>,
    splashes: Vec<PoolEmitterHandle>,
    splash_next: usize,
    splash_desc: EmitterDesc,
    last_splash: u64,
    splash_until: f64,
    dusts: Vec<PoolEmitterHandle>,
    dust_next: usize,
    dust_desc: EmitterDesc,
    pending_dust: Vec<ImpactDust>,
    dust_until: f64,
    booms: Vec<PoolEmitterHandle>,
    boom_next: usize,
    boom_desc: EmitterDesc,
    last_boom: u64,
    boom_until: f64,
    time: f64,
    any_new: bool,
}

impl Effects {
    pub fn new(gpu: &mut Gpu) -> Result<Effects> {
        let mut splash_desc = presets::water_splash();
        splash_desc.rate = 0.0;
        splash_desc.bursts.clear();
        splash_desc.looping = true;
        let mut dust_desc = presets::dust();
        dust_desc.rate = 0.0;
        dust_desc.bursts.clear();
        dust_desc.looping = true;
        dust_desc.direction = Vec3::Y;
        dust_desc.shape = EmitShape::Cone { angle_rad: 1.05, radius: 0.25 };
        dust_desc.life = RangeF32::new(0.65, 1.5);
        dust_desc.gravity = Vec3::new(0.0, 0.25, 0.0);
        dust_desc.drag = 1.65;
        Ok(Effects {
            pool: GpuPoolFx::new(gpu, POOL_CAPACITY, Format::Rgba16f)?,
            live: BTreeMap::new(),
            splashes: Vec::new(),
            splash_next: 0,
            splash_desc,
            last_splash: 0,
            splash_until: 0.0,
            dusts: Vec::new(),
            dust_next: 0,
            dust_desc,
            pending_dust: Vec::new(),
            dust_until: 0.0,
            booms: Vec::new(),
            boom_next: 0,
            boom_desc: presets::explosion(),
            last_boom: 0,
            boom_until: 0.0,
            time: 0.0,
            any_new: false,
        })
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.pool.destroy(gpu);
    }

    /// Queues physics impact dust bursts (capped to prevent runaway spawning).
    pub fn queue_impacts(&mut self, items: &[ImpactDust]) {
        for &it in items.iter().take(DUST_SLOTS) {
            if self.pending_dust.len() >= DUST_SLOTS * 2 {
                break;
            }
            if it.speed >= 2.2 && it.at.is_finite() {
                self.pending_dust.push(it);
            }
        }
    }

    /// Queues one material-aware physics hit burst (metal sparks, stone/brick chips, wood
    /// splinters, glass glitter, water drops, or small earth dust puffs).
    pub fn hit(&mut self, at: Vec3, normal: Vec3, impulse: f32, mat_a: u8, mat_b: u8) {
        self.pool.hit(at, normal, impulse, mat_a, mat_b);
        self.dust_until = self.dust_until.max(self.time + 1.2);
    }

    /// Switches particle quality to the slow-GPU / `--spare` fast path.
    pub fn set_spare(&mut self, spare: bool) {
        self.pool.set_spare(spare);
    }

    pub fn has_splashes(&self, now: f64, library: &Library) -> bool {
        self.is_busy(now)
            || library.air(|a| a.booms.last().is_some_and(|b| b.number > self.last_boom))
            || !self.pending_dust.is_empty()
            || self.pool.pending_hits() > 0
            || library.water(|w| w.has_recent_splashes(now))
    }

    /// Uploads scene lamps, steps the single GPU pool, and returns back-to-front depth slice ranges.
    pub fn step(
        &mut self,
        c: &mut Commands,
        targets: &Targets,
        scene: &Scene,
        eye: &Eye,
        matrix: Mat4,
        sky: u32,
        sun_seen: u32,
        part: f32,
        airs: &crate::air::Airs,
        library: &Library,
    ) -> Result<(Vec<(f32, u32)>, FxView)> {
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let is_past = now < self.time - 0.1;
        let passed = if is_past { 0.0 } else { (now - self.time).max(0.0) };
        if is_past || passed > 0.0 {
            self.time = now;
        }
        if is_past {
            self.last_splash = 0;
            self.splash_until = 0.0;
            (self.dust_until, self.boom_until) = (0.0, 0.0);
            self.pending_dust.clear();
            self.any_new = false;
            for &h in self.splashes.iter().chain(&self.dusts) {
                self.pool.restart(h);
            }
            for h in self.booms.drain(..) {
                self.pool.remove_emitter(h);
            }
        }
        let gone: Vec<u32> = self
            .live
            .keys()
            .copied()
            .filter(|i| is_past || !scene.effects.iter().any(|e| e.entity.index == *i))
            .collect();
        for index in gone {
            if let Some(old) = self.live.remove(&index) {
                self.pool.remove_emitter(old.handle);
            }
        }
        let crate::scene::Sun { way: sun, color: sun_color, .. } = scene.sun(part);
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
            sun_seen_tex: sun_seen,
            airs: airs.now.0,
            air_count: airs.now.1,
            meter: targets.meter.address,
            exposure: eye.camera.exposure,
            ..FxView::default()
        };
        self.pool.set_near_plane(eye.camera.near);
        self.pool.set_scene_color(targets.color.texture);
        // What came since the last picture starts at its own time, not at that of the picture.
        let last = self.last_boom;
        let booms = library.air(|a| a.booms.iter().filter(|b| b.number > last).map(|b| b.since).fold(now, f64::min));
        let others = scene.effects.iter().filter(|e| !self.live.contains_key(&e.entity.index)).map(|e| e.since);
        // The tick that brings something ends at its time.
        let birth = (others.fold(booms, f64::min) - scene.dt as f64).clamp(now - passed, now);
        let is_busy = !self.live.is_empty() || self.is_busy(now - passed);
        if is_busy {
            self.flow(c, birth - (now - passed), &view)?;
        }
        let passed = now - birth;
        let mut any_live = false;
        for seen in &scene.effects {
            let Some(place) = scene.place(seen.entity, part) else { continue };
            let at = if seen.is_weather() { eye.place.position + Vec3::Y * 6.0 } else { place.position };
            // The air plan has all explosions, those of `blast`s too.
            if seen.kind == "explosion" || airs.takes(&seen.kind, at) {
                continue;
            }
            if !self.ready(seen, now)? {
                continue;
            }
            let Some(live) = self.live.get_mut(&seen.entity.index) else { continue };
            let desc = aim(&live.base, seen, at, place.rotation, scene);
            let tint = [seen.effect.color.x, seen.effect.color.y, seen.effect.color.z, 1.0];
            live.color = seen.effect.color;
            self.pool.update_emitter(live.handle, desc, tint, seen.effect.on != 0);
            any_live = true;
        }
        any_live |= self.queue_splashes(scene, library, now);
        any_live |= self.drain_impact_dust(scene, now);
        any_live |= self.throw_bits(scene, library, now);
        let had_hits = self.pool.pending_hits() > 0;
        if any_live || self.is_busy(now) || had_hits {
            let mut fx_bodies: Vec<FxBody> = Vec::with_capacity(MAX_FX_BODIES);
            library.air(|plan| {
                for b in &plan.boxes {
                    let Some(m) = b.moments.back() else { continue };
                    for s in &m.moving {
                        let spd = s.velocity.length_squared();
                        if spd < 0.04 || !s.at.is_finite() { continue; }
                        fx_bodies.push(FxBody {
                            pos_radius: [s.at.x, s.at.y, s.at.z, s.half.x.max(s.half.z).clamp(0.25, 3.0)],
                            vel_halfh: [s.velocity.x, s.velocity.y, s.velocity.z, s.half.y.clamp(0.25, 3.0)],
                        });
                    }
                }
            });
            let inv_dt = 1.0 / scene.dt.max(1.0 / 240.0);
            let moving = scene.moving();
            if !moving.is_empty() && fx_bodies.len() < MAX_FX_BODIES {
                for item in &scene.things.items {
                    if !moving.contains(&item.entity.index) { continue; }
                    let (Some(p0), Some(p1)) = (scene.place(item.entity, 0.0), scene.place(item.entity, 1.0)) else {
                        continue;
                    };
                    let vel = (p1.position - p0.position) * inv_dt;
                    if vel.length_squared() < 0.04 || !vel.is_finite() { continue; }
                    let pos = p1.position;
                    if fx_bodies.iter().any(|b| {
                        let bp = Vec3::new(b.pos_radius[0], b.pos_radius[1], b.pos_radius[2]);
                        (bp - pos).length_squared() < 0.16
                    }) {
                        continue;
                    }
                    fx_bodies.push(FxBody {
                        pos_radius: [pos.x, pos.y, pos.z, 0.65],
                        vel_halfh: [vel.x, vel.y, vel.z, 1.0],
                    });
                    if fx_bodies.len() >= MAX_FX_BODIES { break; }
                }
            }
            fx_bodies.sort_by(|a, b| {
                let da = (Vec3::new(a.pos_radius[0], a.pos_radius[1], a.pos_radius[2]) - eye.place.position).length_squared();
                let db = (Vec3::new(b.pos_radius[0], b.pos_radius[1], b.pos_radius[2]) - eye.place.position).length_squared();
                da.total_cmp(&db)
            });
            fx_bodies.truncate(MAX_FX_BODIES);
            self.pool.set_moving_bodies(c, &fx_bodies)?;

            // Upload closest/brightest scene point and spot lamps so smoke/dust/explosion catch real lights.
            let scene_lamps = scene.lights(part);
            let mut fx_lights: Vec<FxLight> = scene_lamps
                .iter()
                .map(|l| {
                    let intensity = (l.color.x.max(l.color.y).max(l.color.z)).max(0.0);
                    let inv = if intensity > 1e-4 { 1.0 / intensity } else { 0.0 };
                    FxLight {
                        pos_radius: [l.position.x, l.position.y, l.position.z, l.reach.max(0.5)],
                        color_intensity: [l.color.x * inv, l.color.y * inv, l.color.z * inv, intensity * 4.0],
                    }
                })
                .collect();
            fx_lights.sort_by(|a, b| {
                let da = (Vec3::new(a.pos_radius[0], a.pos_radius[1], a.pos_radius[2]) - eye.place.position).length_squared();
                let db = (Vec3::new(b.pos_radius[0], b.pos_radius[1], b.pos_radius[2]) - eye.place.position).length_squared();
                da.total_cmp(&db)
            });
            fx_lights.truncate(48);
            self.pool.set_scene_lights(c, &fx_lights)?;
            let mut left = passed;
            if left <= 1e-6 && self.any_new {
                left = scene.dt.max(1.0 / 60.0) as f64;
            }
            self.any_new = false;
            self.flow(c, left, &view)?;
        }
        let mut order = Vec::with_capacity(DEPTH_SLICES as usize);
        if any_live || self.is_busy(now) || had_hits {
            for slice in 0..DEPTH_SLICES {
                let (near, far) = slice_bounds(slice);
                let mid = if far.is_finite() { 0.5 * (near + far) } else { near + 40.0 };
                order.push((mid, slice));
            }
        }
        Ok((order, view))
    }

    fn is_busy(&self, now: f64) -> bool {
        now <= self.splash_until || now <= self.dust_until || now <= self.boom_until
    }

    fn flow(&mut self, c: &mut Commands, long: f64, view: &FxView) -> Result<()> {
        let mut left = long.min(CATCH_UP);
        while left > 1e-6 {
            let step = if left > 0.05 { 1.0 / 30.0 } else { left };
            self.pool.step(c, step as f32, view)?;
            left -= step;
        }
        Ok(())
    }

    /// Sparks, stones and embers of the explosions since the last picture. Where the air has no room for the fire and
    /// smoke of one, those are particles too.
    fn throw_bits(&mut self, scene: &Scene, library: &Library, now: f64) -> bool {
        let last = self.last_boom;
        let fresh: Vec<_> = library.air(|a| a.booms.iter().filter(|b| b.number > last).copied().collect());
        for boom in fresh {
            self.last_boom = self.last_boom.max(boom.number);
            if now - boom.since > CATCH_UP || boom.power < 0.02 {
                continue;
            }
            // An old number would let the sparks of an older one jump to this size.
            if self.booms.len() == BOOM_SLOTS {
                self.pool.remove_emitter(self.booms[self.boom_next % BOOM_SLOTS]);
            }
            let k = crate::air_plan::fireball(boom.power) / BOOM_FIRE;
            let mut desc = self.boom_desc.clone();
            if boom.is_in_air {
                desc.name = "blast_bits".into();
            }
            desc.origin = boom.at;
            desc.size = RangeF32::new(desc.size.min * k, desc.size.max * k);
            desc.wind = scene.sky.wind;
            let Ok(handle) = self.pool.add_emitter(desc, 0xb00_0001 + boom.number, true) else { break };
            if self.booms.len() == BOOM_SLOTS {
                self.booms[self.boom_next % BOOM_SLOTS] = handle;
                self.boom_next += 1;
            } else {
                self.booms.push(handle);
            }
            self.any_new = true;
            self.boom_until = self.boom_until.max(now + if boom.is_in_air { BOOM_LIFE } else { self.boom_desc.duration as f64 });
        }
        now <= self.boom_until
    }

    fn drain_impact_dust(&mut self, scene: &Scene, now: f64) -> bool {
        if self.pending_dust.is_empty() {
            return now <= self.dust_until;
        }
        let batch = std::mem::take(&mut self.pending_dust);
        while self.dusts.len() < DUST_SLOTS {
            let seed = 0xd057_1001 + self.dusts.len() as u64;
            match self.pool.add_emitter(self.dust_desc.clone(), seed, false) {
                Ok(h) => self.dusts.push(h),
                Err(_) => break,
            }
        }
        if self.dusts.is_empty() {
            return false;
        }
        for d in batch.into_iter().take(DUST_SLOTS) {
            self.dust_until = self.dust_until.max(now + DUST_LIFE);
            let h = self.dusts[self.dust_next % self.dusts.len()];
            self.dust_next = self.dust_next.wrapping_add(1);
            let force = (d.speed * 0.18).clamp(0.4, 2.8);
            let count = (12.0 + 18.0 * force).clamp(10.0, 56.0) as u32;
            let mut desc = self.dust_desc.clone();
            desc.origin = d.at + Vec3::Y * 0.08;
            desc.speed = RangeF32::new(0.8 * force, 2.4 * force);
            desc.size = RangeF32::new(0.32 * force.sqrt(), 0.72 * force.sqrt());
            desc.wind = scene.sky.wind * 0.3;
            let tint = [d.color[0].clamp(0.15, 1.0), d.color[1].clamp(0.15, 1.0), d.color[2].clamp(0.15, 1.0), 0.75];
            self.pool.update_emitter(h, desc, tint, true);
            self.pool.queue_burst(h, count);
        }
        true
    }

    fn queue_splashes(&mut self, scene: &Scene, library: &Library, now: f64) -> bool {
        let mut fresh: Vec<WaterSplash> = library.water(|w| w.splashes_after(self.last_splash));
        fresh.retain(|s| s.time <= now + 0.05 && now - s.time < CATCH_UP);
        fresh.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.id.cmp(&b.id)));
        if fresh.is_empty() {
            return now <= self.splash_until;
        }
        while self.splashes.len() < SPLASH_SLOTS {
            let seed = 0x51a5_4001 + self.splashes.len() as u64;
            match self.pool.add_emitter(self.splash_desc.clone(), seed, true) {
                Ok(h) => self.splashes.push(h),
                Err(_) => break,
            }
        }
        if self.splashes.is_empty() {
            return false;
        }
        for s in fresh {
            self.last_splash = self.last_splash.max(s.id);
            self.splash_until = self.splash_until.max(s.time + SPLASH_LIFE);
            let h = self.splashes[self.splash_next % self.splashes.len()];
            self.splash_next = self.splash_next.wrapping_add(1);
            let r = aero_math::powf(s.size.max(0.005), 1.0 / 3.0).clamp(0.18, 2.5);
            let spd = (s.speed * 0.72).clamp(2.6, 15.0);
            let count = (36.0 + 48.0 * r * (s.speed * 0.28).clamp(0.5, 3.0)).clamp(36.0, 320.0) as u32;
            let mut desc = self.splash_desc.clone();
            desc.origin = s.at + Vec3::Y * 0.1;
            desc.direction = Vec3::Y;
            desc.shape = EmitShape::Cone { angle_rad: 0.65, radius: (r * 0.48).clamp(0.14, 1.9) };
            desc.size = RangeF32::new((0.18 * r.sqrt()).clamp(0.12, 0.55), (0.38 * r.sqrt()).clamp(0.24, 1.05));
            desc.speed = RangeF32::new(spd * 0.55, spd * 1.28);
            desc.wind = scene.sky.wind * 0.25;
            self.pool.update_emitter(h, desc, [1.0; 4], true);
            self.pool.queue_burst(h, count);
        }
        true
    }

    /// Draws one back-to-front depth slice (`0` farthest, `31` nearest) inside an open pass.
    #[allow(dead_code)]
    pub fn draw(&self, c: &mut Commands, slice: u32, view: &FxView) -> Result<()> {
        self.pool.draw_slice(c, slice, view)
    }

    /// Draws all live particles at half resolution and depth-aware merges onto `targets.topped`.
    pub fn draw_half(&mut self, c: &mut Commands, targets: &Targets, view: &FxView) -> Result<()> {
        self.pool.draw_all_half(c, &targets.topped, targets.output_size, targets.topped_depth.texture, view)
    }

    /// Draws a contiguous run of slices at half resolution and depth-aware merges onto `targets.topped`.
    pub fn draw_slices_half(
        &mut self,
        c: &mut Commands,
        targets: &Targets,
        slices: &[u32],
        view: &FxView,
    ) -> Result<()> {
        self.pool.draw_slices_half(c, &targets.topped, targets.output_size, targets.topped_depth.texture, slices, view)
    }

    fn ready(&mut self, seen: &EffectSeen, now: f64) -> Result<bool> {
        let (index, e) = (seen.entity.index, &seen.effect);
        let room = e.amount.ceil().max(1.0) as u32;
        let is_same = self
            .live
            .get(&index)
            .is_some_and(|l| l.generation == seen.entity.generation && l.kind == seen.kind && l.room == room);
        if !is_same {
            if let Some(old) = self.live.remove(&index) {
                self.pool.remove_emitter(old.handle);
            }
            let Some(base) = presets::by_name(&seen.kind) else { return Ok(false) };
            let bounces = matches!(
                seen.kind.as_str(),
                "sparks" | "rain" | "splash" | "water_splash" | "spray" | "leaves" | "snow"
            );
            let handle = self.pool.add_emitter(base.clone(), index as u64 + 1, bounces)?;
            self.any_new = true;
            let live = Live {
                generation: seen.entity.generation,
                kind: seen.kind.clone(),
                burst: e.burst,
                room,
                color: Vec3::ONE,
                base,
                handle,
            };
            self.live.insert(index, live);
            return Ok(true);
        }
        let Some(live) = self.live.get_mut(&index) else { return Ok(false) };
        if live.burst != e.burst {
            live.burst = e.burst;
            if live.base.looping {
                self.pool.queue_burst(live.handle, ((live.base.rate * 0.5).max(16.0) * e.amount) as u32);
            } else if now - seen.since < CATCH_UP {
                self.pool.restart(live.handle);
            }
        }
        Ok(true)
    }
}

fn aim(base: &EmitterDesc, seen: &EffectSeen, at: Vec3, turn: aero_math::Quat, scene: &Scene) -> EmitterDesc {
    let e = &seen.effect;
    let mut desc = base.clone();
    let is_on = e.on != 0;
    desc.origin = at;
    desc.direction = turn * base.direction;
    desc.rate = if is_on { base.rate * e.amount } else { 0.0 };
    for (now, was) in desc.bursts.iter_mut().zip(&base.bursts) {
        now.count = if is_on { (was.count as f32 * e.amount) as u32 } else { 0 };
    }
    let k = e.size;
    desc.size = RangeF32::new(base.size.min * k, base.size.max * k);
    let quick = k.sqrt();
    desc.speed = RangeF32::new(base.speed.min * quick, base.speed.max * quick);
    desc.shape = match &base.shape {
        EmitShape::Cone { angle_rad, radius } => EmitShape::Cone { angle_rad: *angle_rad, radius: radius * k },
        EmitShape::Box(half) => EmitShape::Box(*half * k),
        EmitShape::Sphere { radius, shell } => EmitShape::Sphere { radius: radius * k, shell: *shell },
        other => other.clone(),
    };
    let feels = match seen.kind.as_str() {
        "smoke" | "snow" | "leaves" => 0.55,
        "rain" | "fire" | "dust" => 0.25,
        _ => 0.0,
    };
    desc.wind = base.wind + scene.sky.wind * feels;
    // What makes a kind of its own.
    desc.life = RangeF32::new(base.life.min * e.life, base.life.max * e.life);
    desc.speed = RangeF32::new(desc.speed.min * e.speed, desc.speed.max * e.speed);
    desc.gravity = base.gravity * e.weight;
    desc.turbulence_strength = base.turbulence_strength + e.swirl;
    if e.around > 0.0 {
        desc.shape = EmitShape::Sphere { radius: e.around, shell: false };
    }
    if e.pull != 0.0 {
        desc.attractors.push(Attractor { pos: at, strength: e.pull, radius: (e.around * 2.0).max(6.0 * k) });
    }
    desc
}

fn columns(m: &Mat4) -> [[f32; 4]; 4] {
    [m.x.to_array(), m.y.to_array(), m.z.to_array(), m.w.to_array()]
}
