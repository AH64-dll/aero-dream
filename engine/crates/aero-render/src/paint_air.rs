//! Particles for the painter: fire, smoke, sparks, drops. The processor moves them and draws each as a small picture
//! that softly ends where something solid is.
use crate::camera::Eye;
use crate::effects::{aim, ImpactDust};
use crate::library::Library;
use crate::paint::Scenery;
use crate::paint_light::{each_of, Lights};
use crate::paint_pictures::Seen;
use crate::paint_tile::{APRON, STRIDE, TILE};
use crate::plain_turn::View;
use crate::scene::Scene;
use crate::wide::{Plain8, Wide, LANES};
use aero_fx::{classify_hit, generate_flipbook, presets, Burst, CurveColor, EmitShape, EmitterDesc, FlipbookKind, HitKind, ParticlePool, RangeF32};
use aero_jobs::Pool;
use aero_math::{Vec3, Vec4};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Seconds that are caught up at most, and the longest step.
const CATCH_UP: f64 = 2.0;
const STEP: f64 = 1.0 / 30.0;
/// Particles in the world, and bursts that nobody asked for by name.
const MOST: usize = 6000;
const BURSTS: usize = 48;
/// Pixels of one of the sixteen pictures of a kind.
const CELL: u32 = 48;
/// So much brighter than white are things that shine by themselves.
const SHINES: f32 = 3.2;

/// One source of particles.
struct Source {
    pool: ParticlePool,
    generation: u32,
    kind: String,
    burst: u32,
    /// Seconds that it has to catch up.
    behind: f64,
    tint: Vec3,
    /// How it looks: which pictures, whether light falls on it, how much it adds, and how long speed makes it.
    book: FlipbookKind,
    is_lit: bool,
    adds: f32,
    stretch: f32,
}

impl Source {
    fn new(desc: EmitterDesc, seed: u64, kind: &str) -> Source {
        let (is_lit, adds, stretch) = match desc.name.as_str() {
            "fire" => (false, 0.72, 0.0),
            "sparks" => (false, 0.95, 1.45),
            "blood_free_hit" => (false, 0.85, 0.85),
            "rain" => (true, 0.2, 3.6),
            "explosion" => (false, 0.35, 0.0),
            "magic" | "portal" => (false, 0.92, 0.0),
            "water_splash" | "spray" => (true, 0.1, 0.5),
            _ => (true, 0.0, 0.0),
        };
        Source { book: FlipbookKind::for_name(&desc.name), pool: ParticlePool::new(desc, seed), generation: 0, kind: kind.into(), burst: 0, behind: 0.0, tint: Vec3::ONE, is_lit, adds, stretch }
    }

    fn flow(&mut self, long: f64, eye: Vec3) {
        let mut left = long.min(CATCH_UP);
        while left > 1e-6 {
            // Two steps for what is left over are better than a tiny one at the end.
            let step = if left > STEP * 1.5 { STEP } else { left };
            self.pool.step(step as f32, eye, None);
            left -= step;
        }
    }

    fn is_over(&self) -> bool {
        self.pool.count == 0 && self.pool.emitter_time > 0.3
    }
}

/// A particle on the screen.
#[derive(Clone, Copy)]
struct Puff {
    at: [f32; 2],
    /// From pixels to its picture, where it reaches from -1 to 1.
    turn: [f32; 4],
    half: [f32; 2],
    /// Metres from the eye, and how deep it is.
    far: f32,
    thick: f32,
    color: [f32; 3],
    solid: f32,
    adds: f32,
    book: u8,
    frame: u8,
    level: u8,
}

impl Puff {
    /// Soft, and large enough for half as many pixels each way.
    fn is_large(&self) -> bool {
        self.half[0].min(self.half[1]) > 7.0
    }
}

/// All particles of a view's world.
#[derive(Default)]
pub(crate) struct PaintAir {
    /// By the number of the entity.
    live: BTreeMap<u32, Source>,
    bursts: Vec<Source>,
    books: [Option<Arc<Seen>>; FlipbookKind::ALL.len()],
    time: f64,
    last_boom: u64,
    last_splash: u64,
    number: u64,
    impacts: Vec<ImpactDust>,
    hits: Vec<(Vec3, Vec3, f32, u8, u8)>,
    puffs: Vec<Puff>,
    bins: Vec<Vec<u32>>,
}

impl PaintAir {
    pub fn queue_impacts(&mut self, items: &[ImpactDust]) {
        self.impacts.extend(items.iter().filter(|i| i.speed >= 2.2 && i.at.is_finite()).take(12));
        self.impacts.truncate(24);
    }

    pub fn hit(&mut self, at: Vec3, normal: Vec3, impulse: f32, of: u8, on: u8) {
        if self.hits.len() < 32 && at.is_finite() && impulse > 0.2 {
            self.hits.push((at, normal, impulse, of, on));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.puffs.is_empty()
    }

    fn burst(&mut self, desc: EmitterDesc, tint: Vec3, late: f64, eye: Vec3) {
        if self.bursts.len() >= BURSTS {
            self.bursts.remove(0);
        }
        self.number += 1;
        let mut one = Source::new(desc, 0xb00_0001 + self.number, "");
        one.tint = tint;
        one.flow(late.max(1.0 / 240.0), eye);
        self.bursts.push(one);
    }

    /// Moves everything to the time of this picture, and begins what is new.
    pub fn step(&mut self, pool: &Pool, scene: &Scene, library: &Library, eye: &Eye, part: f32) {
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let from = eye.place.position;
        if now < self.time - 0.1 {
            self.live.clear();
            self.bursts.clear();
            (self.last_boom, self.last_splash) = (0, 0);
            self.time = now;
        }
        let passed = (now - self.time).max(0.0);
        self.time = self.time.max(now);
        self.live.retain(|i, _| scene.effects.iter().any(|e| e.entity.index == *i));
        for seen in &scene.effects {
            let Some(place) = scene.place(seen.entity, part) else { continue };
            // Explosions come with those of blasts.
            if seen.kind == "explosion" {
                continue;
            }
            let at = if seen.is_weather() { from + Vec3::Y * 6.0 } else { place.position };
            let index = seen.entity.index;
            if self.live.get(&index).is_some_and(|l| l.generation != seen.entity.generation || l.kind != seen.kind) {
                self.live.remove(&index);
            }
            let is_new = !self.live.contains_key(&index);
            if is_new {
                let Some(mut base) = presets::by_name(&seen.kind) else { continue };
                base.max_particles = ((base.max_particles as f32 * seen.effect.amount.clamp(0.1, 4.0)) as usize).min(MOST / 4);
                let mut one = Source::new(base, index as u64 + 1, &seen.kind);
                (one.generation, one.burst) = (seen.entity.generation, seen.effect.burst);
                self.live.insert(index, one);
            }
            let Some(live) = self.live.get_mut(&index) else { continue };
            let Some(base) = presets::by_name(&seen.kind) else { continue };
            let capacity = live.pool.desc.max_particles;
            live.pool.desc = aim(&base, seen, at, place.rotation, scene);
            live.pool.desc.max_particles = capacity;
            // Fewer and larger flames look the same and cost less.
            if seen.kind == "fire" {
                live.pool.desc.rate *= 0.55;
                live.pool.desc.size = RangeF32::new(live.pool.desc.size.min * 1.2, live.pool.desc.size.max * 1.2);
            }
            live.tint = seen.effect.color;
            if live.burst != seen.effect.burst {
                live.burst = seen.effect.burst;
                if base.looping {
                    live.pool.emit_burst(((base.rate * 0.5).max(16.0) * seen.effect.amount) as u32, None);
                } else if now - seen.since < CATCH_UP {
                    (live.pool.emitter_time, live.pool.count) = (0.0, 0);
                    live.pool.bursts_fired.fill(0);
                }
            }
            // What came since the last picture starts at its own time.
            live.behind = if is_new { now - seen.since + scene.dt as f64 } else { passed };
        }
        self.bursts.iter_mut().for_each(|b| b.behind = passed);
        let mut all: Vec<&mut Source> = self.live.values_mut().chain(&mut self.bursts).collect();
        pool.slices(&mut all, 1, |_, some| some.iter_mut().for_each(|s| {
            let long = std::mem::take(&mut s.behind);
            s.flow(long, from);
        }));
        self.bursts.retain(|b| !b.is_over());
        self.begin(scene, library, now, from);
        for seen in self.live.values().chain(&self.bursts).map(|s| s.book) {
            self.books[seen.index()].get_or_insert_with(|| book(seen));
        }
    }

    /// Explosions, splashes and impacts since the last picture.
    fn begin(&mut self, scene: &Scene, library: &Library, now: f64, eye: Vec3) {
        let last = self.last_boom;
        let booms: Vec<_> = library.air(|a| a.booms.iter().filter(|b| b.number > last).copied().collect());
        for boom in booms {
            self.last_boom = self.last_boom.max(boom.number);
            let late = now - boom.since;
            if late > CATCH_UP || boom.power < 0.02 {
                continue;
            }
            for desc in explosion(boom.at, crate::air_plan::fireball(boom.power), scene.sky.wind) {
                self.burst(desc, Vec3::ONE, late, eye);
            }
        }
        for s in library.water(|w| w.splashes_after(self.last_splash)) {
            self.last_splash = self.last_splash.max(s.id);
            if now - s.time > CATCH_UP {
                continue;
            }
            let r = aero_math::powf(s.size.max(0.005), 1.0 / 3.0).clamp(0.18, 2.5);
            let speed = (s.speed * 0.72).clamp(2.6, 15.0);
            let mut desc = presets::water_splash();
            desc.origin = s.at + Vec3::Y * 0.1;
            desc.shape = EmitShape::Cone { angle_rad: 0.65, radius: (r * 0.48).clamp(0.14, 1.9) };
            desc.size = RangeF32::new((0.18 * r.sqrt()).clamp(0.12, 0.55), (0.38 * r.sqrt()).clamp(0.24, 1.05));
            desc.speed = RangeF32::new(speed * 0.55, speed * 1.28);
            self.burst(desc, Vec3::ONE, now - s.time, eye);
        }
        for d in std::mem::take(&mut self.impacts) {
            let force = (d.speed * 0.18).clamp(0.4, 2.8);
            let desc = EmitterDesc { origin: d.at + Vec3::Y * 0.08, ..puff(force, (6.0 + 8.0 * force) as u32) };
            self.burst(desc, Vec3::from_array(d.color.map(|c| c.clamp(0.15, 1.0))), 0.0, eye);
        }
        for (at, normal, impulse, of, on) in std::mem::take(&mut self.hits) {
            let (kind, count, dust) = classify_hit(of, on, impulse, false);
            let tint = match kind {
                HitKind::StoneChips => Vec3::new(0.55, 0.53, 0.5),
                HitKind::BrickChips => Vec3::new(0.6, 0.32, 0.22),
                HitKind::WoodSplinters => Vec3::new(0.55, 0.38, 0.2),
                _ => Vec3::new(0.5, 0.42, 0.32),
            };
            if matches!(kind, HitKind::MetalSparks | HitKind::GlassGlitter) {
                let mut desc = EmitterDesc { origin: at, direction: normal, rate: 0.0, looping: false, ..presets::sparks() };
                (desc.bursts, desc.max_particles) = (vec![once(count * 2)], 16);
                self.burst(desc, Vec3::ONE, 0.0, eye);
            } else if kind == HitKind::WaterDrops {
                let desc = EmitterDesc { origin: at, bursts: vec![once(count * 3)], ..presets::water_splash() };
                self.burst(desc, Vec3::ONE, 0.0, eye);
            } else if dust > 0 {
                self.burst(EmitterDesc { origin: at, direction: normal, ..puff(0.5, dust * 2) }, tint, 0.0, eye);
            }
        }
    }

    /// Puts all particles onto the screen and sorts them into its tiles.
    pub fn show(&mut self, view: &View, eye: &Eye, lights: &Lights, bright: f32, across: [usize; 2]) {
        self.puffs.clear();
        self.bins.resize_with(across[0] * across[1], Vec::new);
        self.bins.iter_mut().for_each(Vec::clear);
        let m = &view.matrix;
        let row = |k: usize| Vec3::new(m.x.to_array()[k], m.y.to_array()[k], m.z.to_array()[k]);
        // Pixels for a metre that is one metre away.
        let scale = row(1).length() * view.size[1] * 0.5;
        let (right, up) = (eye.place.rotation * Vec3::X, eye.place.rotation * Vec3::Y);
        let is_flat = row(3).length() < 1e-6;
        for s in self.live.values().chain(&self.bursts) {
            let (p, desc) = (&s.pool, &s.pool.desc);
            let frames = 16.0;
            for i in 0..p.count {
                let at = Vec3::new(p.px[i], p.py[i], p.pz[i]);
                let clip = *m * at.extend(1.0);
                let far = clip.w;
                if far < 0.15 {
                    continue;
                }
                let t = (p.age[i] / p.life[i].max(1e-4)).clamp(0.0, 1.0);
                let wide = p.size[i] * desc.size_over_life.sample(t);
                let on = [(clip.x / far * 0.5 + 0.5) * view.size[0], (clip.y / far * 0.5 + 0.5) * view.size[1]];
                let pixels = if is_flat { scale } else { scale / far };
                // What is thinner than a pixel is seen less, and what fills the picture hides less.
                let real = wide * 0.5 * pixels;
                let half = real.clamp(0.7, view.size[1] * 0.45);
                let fades = (real / 0.7).min(1.0) * ((far - 0.15) * 1.5).min(1.0) * if real > view.size[1] * 0.3 { 0.6 } else { 1.0 };
                let v = Vec3::new(p.vx[i], p.vy[i], p.vz[i]);
                let seen = [v.dot(right), -v.dot(up)];
                let speed = (seen[0] * seen[0] + seen[1] * seen[1]).sqrt();
                let (long, thin, c, sn) = if s.stretch > 0.0 && speed > 0.1 {
                    // A spark's picture lies along its first axis, a drop's stands.
                    (half * (1.0 + speed * s.stretch * 0.18), (half * if s.adds > 0.5 { 0.5 } else { 0.6 }).max(0.7), seen[0] / speed, seen[1] / speed)
                } else {
                    (half, half, p.rot[i].cos(), p.rot[i].sin())
                };
                let (ex, ey) = ((c * long).abs() + (sn * thin).abs(), (sn * long).abs() + (c * thin).abs());
                if on[0] + ex < 0.0 || on[1] + ey < 0.0 || on[0] - ex > view.size[0] || on[1] - ey > view.size[1] {
                    continue;
                }
                let color = Vec3::new(p.cr[i], p.cg[i], p.cb[i]) * s.tint;
                let color = if s.is_lit { color * self.light(lights, at) } else { color * (SHINES / bright) };
                let frame = desc.flipbook.as_ref().map_or(t * (frames - 1.0), |f| if f.loop_anim { (p.age[i] * f.fps) % frames } else { t * (frames - 1.0) });
                let frame = if desc.flipbook.is_none() && !matches!(s.book, FlipbookKind::Splash | FlipbookKind::Smoke) { (p.seed[i] % 16) as f32 } else { frame };
                let level = ((CELL as f32 / (2.0 * half)).max(1.0).log2() as u8).min(2);
                self.puffs.push(Puff {
                    at: on,
                    turn: [c / long, sn / long, -sn / thin, c / thin],
                    half: [ex, ey],
                    far,
                    thick: (wide * 0.5).max(0.02),
                    color: color.to_array(),
                    solid: (p.ca[i] * fades).clamp(0.0, 1.0),
                    adds: s.adds,
                    book: s.book.index() as u8,
                    frame: frame as u8,
                    level,
                });
            }
        }
        self.puffs.sort_by(|a, b| b.far.total_cmp(&a.far));
        self.puffs.drain(..self.puffs.len().saturating_sub(MOST));
        for (n, p) in self.puffs.iter().enumerate() {
            let of = |i: usize, off: f32| ((p.at[i] + off).max(0.0) as usize / TILE).min(across[i] - 1);
            for y in of(1, -p.half[1])..=of(1, p.half[1]) {
                for x in of(0, -p.half[0])..=of(0, p.half[0]) {
                    self.bins[y * across[0] + x].push(n as u32);
                }
            }
        }
    }

    /// The light that smoke at a place sends on.
    fn light(&self, lights: &Lights, at: Vec3) -> Vec3 {
        let at = at.to_array().map(Plain8::all);
        let open = lights.still.open(at).less(lights.moving.open(at)).array()[0];
        let v = Vec3::from_array;
        v(lights.up) * 0.55 + v(lights.side) * 0.35 + v(lights.down) * 0.1 + v(lights.sun_color) * (open * 0.6)
    }

    /// Mixes the particles of one tile into its light. Large ones are soft, so that every other pixel is enough.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub fn puffs<W: Wide>(&self, own: usize, s: &Scenery, half: &mut Half, depth: &[f32], color: &mut [Vec<f32>; 3], origin: [i32; 2], size: [usize; 2]) {
        let is_large = |n: &&u32| self.puffs[**n as usize].is_large();
        let mut is_begun = false;
        for n in self.bins[own].iter().filter(is_large) {
            if !is_begun {
                half.begin(depth);
                is_begun = true;
            }
            let from = [origin[0] - 2, origin[1] - 2];
            self.one::<W>(&self.puffs[*n as usize], s, Onto { depth: &half.depth, planes: &mut half.planes, stride: HALF_STRIDE, from, size: [HALF; 2], step: 2.0 });
        }
        if is_begun {
            half.join::<W>(color, size);
        }
        let [red, green, blue] = color;
        let mut planes = [&mut red[..], &mut green[..], &mut blue[..]];
        for n in self.bins[own].iter().filter(|n| !is_large(n)) {
            self.small::<W>(&self.puffs[*n as usize], s, &depth[APRON * STRIDE + APRON..], &mut planes, origin, size);
        }
    }

    /// A small one goes right into the light.
    #[inline(always)]
    fn small<W: Wide>(&self, p: &Puff, s: &Scenery, depth: &[f32], planes: &mut [&mut [f32]; 3], origin: [i32; 2], size: [usize; 2]) {
        self.each::<W>(p, s, depth, STRIDE, origin, size, 1.0, |at, c, stays| {
            for i in 0..3 {
                let to = &mut planes[i][APRON * STRIDE + APRON + at..][..LANES];
                W::load(to).times_plus(stays, c[i]).store(to);
            }
        });
    }

    #[inline(always)]
    fn one<W: Wide>(&self, p: &Puff, s: &Scenery, onto: Onto) {
        let Onto { depth, planes, stride, from, size, step } = onto;
        self.each::<W>(p, s, depth, stride, from, size, step, |at, c, stays| {
            for i in 0..3 {
                let to = &mut planes[i][at..at + LANES];
                W::load(to).times_plus(stays, c[i]).store(to);
            }
            let to = &mut planes[3][at..at + LANES];
            (W::load(to) * stays).store(to);
        });
    }

    /// Works out a particle at pixels that are `step` apart: where, its light, and how much of what is behind stays.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn each<W: Wide>(&self, p: &Puff, s: &Scenery, depth: &[f32], stride: usize, from: [i32; 2], size: [usize; 2], step: f32, mut put: impl FnMut(usize, [W; 3], W)) {
        let Some(book) = &self.books[p.book as usize] else { return };
        let (none, one) = (W::all(0.0), W::all(1.0));
        let part = |i: usize| {
            let (low, high) = ((p.at[i] - p.half[i] - from[i] as f32) / step, (p.at[i] + p.half[i] - from[i] as f32) / step);
            low.max(0.0) as usize..((high.max(0.0) + 1.0) as usize).min(size[i])
        };
        let (rows, columns) = (part(1), part(0));
        // Not up to the border of its cell, where the next one would be mixed in.
        let side = 0.125 - 0.6 / (4.0 * (CELL >> p.level) as f32);
        let cell = [(p.frame % 4) as f32 * 0.25 + 0.125, (p.frame / 4) as f32 * 0.25 + 0.125];
        let over = W::all(1.0 / p.thick);
        for y in rows {
            let dy = from[1] as f32 + (y as f32 + 0.5) * step - p.at[1];
            for x in columns.clone().step_by(LANES) {
                let dx = W::count().times_plus(W::all(step), W::all(from[0] as f32 + (x as f32 + 0.5) * step - p.at[0]));
                let (u, v) = (dx.times_plus(W::all(p.turn[0]), W::all(dy * p.turn[1])), dx.times_plus(W::all(p.turn[2]), W::all(dy * p.turn[3])));
                let at = y * stride + x;
                let solid = W::load(&depth[at..]);
                // It ends softly in front of what is behind it.
                let room = (W::all(s.near) / solid.more(W::all(1e-9)) - W::all(p.far)).times_plus(over, W::all(0.6)).more(none).less(one);
                let is_in = W::both(one.at_least(u.size().more(v.size())), room.above(none));
                if !W::any(is_in) {
                    continue;
                }
                let (c, a) = book.eight_at(u.times_plus(W::all(side), W::all(cell[0])), v.times_plus(W::all(side), W::all(cell[1])), p.level as usize);
                let a = W::pick(is_in, a * room * W::all(p.solid), none);
                put(at, each_of!(i => c[i] * W::all(p.color[i]) * a), one - a * W::all(1.0 - p.adds));
            }
        }
    }
}

/// Where particles are drawn.
struct Onto<'a> {
    depth: &'a [f32],
    planes: &'a mut [Vec<f32>; 4],
    stride: usize,
    /// The first pixel on the screen, and how far they are apart.
    from: [i32; 2],
    size: [usize; 2],
    step: f32,
}

/// Places in a row of a half tile, with one more on each side, and numbers in a row of the list.
const HALF: usize = TILE / 2 + 2;
const HALF_STRIDE: usize = HALF + LANES;

/// Room for the large particles of a tile: their light, and how much of what is behind them stays.
#[derive(Default)]
pub(crate) struct Half {
    planes: [Vec<f32>; 4],
    depth: Vec<f32>,
}

impl Half {
    fn begin(&mut self, depth: &[f32]) {
        for (n, plane) in self.planes.iter_mut().enumerate() {
            plane.clear();
            plane.resize(HALF_STRIDE * (HALF + 1), if n == 3 { 1.0 } else { 0.0 });
        }
        self.depth.resize(HALF_STRIDE * HALF, 0.0);
        for y in 0..HALF {
            let (above, below) = (&depth[y * 2 * STRIDE..], &depth[(y * 2 + 1) * STRIDE..]);
            for (x, to) in self.depth[y * HALF_STRIDE..][..HALF].iter_mut().enumerate() {
                // The farthest: smoke that reaches a pixel too far is seen less than a border without any.
                *to = above[x * 2].min(above[x * 2 + 1]).min(below[x * 2].min(below[x * 2 + 1]));
            }
        }
    }

    /// Puts it over the light of a tile, mixed between its places.
    #[inline(always)]
    fn join<W: Wide>(&self, color: &mut [Vec<f32>; 3], size: [usize; 2]) {
        let right = W::from([0.75, 0.25, 0.75, 0.25, 0.75, 0.25, 0.75, 0.25]);
        let mut rows = [[0.0; HALF_STRIDE]; 4];
        for y in 0..size[1] {
            // Pixels lie a quarter of a step off the places, to the one side or the other.
            let (first, down) = ((y + 1) / 2, if y % 2 == 0 { 0.75 } else { 0.25 });
            for (row, plane) in rows.iter_mut().zip(&self.planes) {
                for x in (0..HALF).step_by(LANES) {
                    let get = |y: usize| W::load(&plane[y * HALF_STRIDE + x..]);
                    get(first).mix(get(first + 1), W::all(down)).store(&mut row[x..]);
                }
            }
            let start = (y + APRON) * STRIDE + APRON;
            for x in (0..size[0]).step_by(LANES) {
                let get = |row: &[f32; HALF_STRIDE]| {
                    let r = &row[x / 2..x / 2 + 6];
                    W::from([r[0], r[1], r[1], r[2], r[2], r[3], r[3], r[4]]).mix(W::from([r[1], r[2], r[2], r[3], r[3], r[4], r[4], r[5]]), right)
                };
                let stays = get(&rows[3]);
                if !W::any(W::all(0.9995).above(stays)) && !W::any(get(&rows[0]).above(W::all(1e-4))) {
                    continue;
                }
                for i in 0..3 {
                    let to = &mut color[i][start + x..start + x + LANES];
                    W::load(to).times_plus(stays, get(&rows[i])).store(to);
                }
            }
        }
    }
}

fn once(count: u32) -> Burst {
    Burst { time: 0.0, count, cycles: 1, interval: 0.0 }
}

/// A small cloud of dust.
fn puff(force: f32, count: u32) -> EmitterDesc {
    EmitterDesc {
        rate: 0.0,
        bursts: vec![once(count)],
        max_particles: count as usize,
        looping: false,
        direction: Vec3::Y,
        shape: EmitShape::Cone { angle_rad: 1.05, radius: 0.25 },
        life: RangeF32::new(0.65, 1.5),
        speed: RangeF32::new(0.8 * force, 2.4 * force),
        size: RangeF32::new(0.32 * force.sqrt(), 0.72 * force.sqrt()),
        gravity: Vec3::new(0.0, 0.25, 0.0),
        drag: 1.65,
        ..presets::dust()
    }
}

/// Fire that flies apart and goes out, dark smoke that stays, and sparks.
fn explosion(at: Vec3, reach: f32, wind: Vec3) -> [EmitterDesc; 3] {
    let k = reach / 3.2;
    let quick = k.sqrt();
    let fire = EmitterDesc {
        origin: at,
        bursts: vec![once(34)],
        max_particles: 34,
        life: RangeF32::new(0.35, 0.85),
        speed: RangeF32::new(3.0 * quick, 9.0 * quick),
        size: RangeF32::new(1.3 * k, 2.4 * k),
        drag: 4.0,
        turbulence_strength: 0.0,
        ..presets::explosion()
    };
    let smoke = EmitterDesc {
        origin: at,
        rate: 0.0,
        bursts: vec![once(22)],
        max_particles: 22,
        looping: false,
        life: RangeF32::new(1.4, 3.2),
        speed: RangeF32::new(1.5 * quick, 5.0 * quick),
        size: RangeF32::new(1.1 * k, 2.0 * k),
        shape: EmitShape::Sphere { radius: 0.5 * k, shell: false },
        gravity: Vec3::Y * 1.1,
        wind: wind * 0.4,
        drag: 2.2,
        color_over_life: CurveColor {
            keys: vec![(0.0, Vec4::new(0.10, 0.09, 0.08, 0.0)), (0.15, Vec4::new(0.13, 0.12, 0.11, 0.8)), (0.6, Vec4::new(0.24, 0.23, 0.22, 0.5)), (1.0, Vec4::new(0.3, 0.3, 0.3, 0.0))],
        },
        ..presets::smoke()
    };
    let sparks = EmitterDesc {
        origin: at,
        rate: 0.0,
        bursts: vec![once(46)],
        max_particles: 46,
        looping: false,
        shape: EmitShape::Sphere { radius: 0.3 * k, shell: true },
        life: RangeF32::new(0.4, 1.3),
        speed: RangeF32::new(7.0 * quick, 19.0 * quick),
        ..presets::sparks()
    };
    [smoke, fire, sparks]
}

fn book(kind: FlipbookKind) -> Arc<Seen> {
    let made = generate_flipbook(kind, CELL);
    let pixels = made.pixels.chunks_exact(4).map(|p| {
        let [r, g, b, a] = [p[0], p[1], p[2], p[3]].map(|v| v as f32 / 255.0);
        match kind {
            // The first two tell how hot it is; what isn't is soot.
            FlipbookKind::Fire => [0.35 + 1.3 * r, 0.25 + 1.2 * r * r, 0.15 + 1.0 * r * r * r, a],
            FlipbookKind::Explosion => [0.05 + 1.6 * r * g, 0.04 + 1.3 * r * r * g, 0.03 + 1.1 * r * r * r * g, a],
            _ => [r, g, b, a],
        }
    });
    Arc::new(Seen::made([made.width as usize, made.height as usize], pixels.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_flies_apart_and_is_over_at_some_time() {
        for desc in explosion(Vec3::ZERO, 3.0, Vec3::ZERO) {
            let name = desc.name.clone();
            let mut one = Source::new(desc, 7, "");
            one.flow(0.05, Vec3::ZERO);
            assert!(one.pool.count > 10, "{name} has {}", one.pool.count);
            one.flow(2.0, Vec3::ZERO);
            one.flow(2.0, Vec3::ZERO);
            assert!(one.is_over(), "{name} still has {}", one.pool.count);
        }
    }
}
