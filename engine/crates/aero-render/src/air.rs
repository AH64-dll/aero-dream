//! Smoke, dust and mist that flow. Each box of air is a grid on the GPU, twice as fine for smoke as for its speed.
//! `smoke` components have one each, and explosions bring their own. Only pictures know about them, as for particles.
use crate::book::Book;
use crate::air_plan::{fireball, AirBox, AirPlan, Solid, MOST};
use crate::library::Library;
use crate::scene::Scene;
use crate::Result;
use aero_gpu::{Buffer, Commands, Memory, Format, Gpu, Image, ImageDesc};
use aero_math::{Aabb, Vec3, Vec4};

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Source {
    at: Vec3,
    radius: f32,
    velocity: Vec3,
    push: f32,
    /// Smoke, dust, soot and heat in a second.
    gives: Vec4,
    grows: f32,
    blows: f32,
    pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct AirData {
    corner: Vec3,
    cell: f32,
    size: [i32; 3],
    number: u32,
    wind: Vec3,
    dt: f32,
    color: Vec3,
    mist: f32,
    mist_top: f32,
    mist_back: f32,
    dusty: f32,
    lasts: f32,
    still: [u64; 3],
    solids: [u64; 3],
    sources: [u64; 3],
    seen: [u32; 9],
    to: [u32; 9],
    to_still: u32,
    still_wall: u32,
    is_new: u32,
    gravity: f32,
    press_too: [u32; 3],
    to_press_too: [u32; 3],
    busy: u64,
    busy_from: u32,
    busy_to: u32,
    busy_three: u32,
    /// How often a ray looks at most.
    looks: u32,
}

// The particles of aero-fx read `size` and `seen[SMOKE]` too: `PAir` in gpu_pool_shaders.rs.
const _: () = assert!(std::mem::offset_of!(AirData, seen) + SMOKE * 4 == 172);

// Places in `Live::images`: speed twice, pressure, turns, walls, smoke three times, light, and walls that stay.
const PRESS: usize = 2;
const SMOKE: usize = 5;
const SMOKE_THREE: usize = 7;

/// After the walls that stay: pressure of the first round, then pressure and openings of large cells.
const PRESS_TOO: usize = 10;
/// So many cells are one large one.
const WIDE: u32 = 4;

/// One box on the GPU.
struct Live {
    id: u32,
    corner: Vec3,
    cell: f32,
    size: [u32; 3],
    /// In the order of `AirData::seen`, and then the still walls.
    images: Vec<Image>,
    /// Which groups of the three smoke images hold any, and a list of those that a step visits.
    busy: Buffer,
    /// Nobody has seen it yet.
    is_fresh: bool,
    /// Which of the two smoke images is newer.
    turn: usize,
    steps: u32,
    /// Until when it has gone.
    time: f64,
    /// The changes of the `AirBox` that the still walls are from.
    walls: u32,
}

/// What a picture needs to know.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ready {
    /// Where the addresses in `places` are.
    pub list: u64,
    pub places: [u64; MOST],
    pub count: u32,
    pub noise: u32,
    /// Cells of each, and whether it is new.
    sizes: [([u32; 3], bool); MOST],
}

#[derive(Default)]
pub(crate) struct Airs {
    live: Vec<Live>,
    noise: Option<Image>,
    /// Pictures so far.
    number: usize,
    /// The list of this picture and how many are in it.
    pub now: (u64, u32),
}

const STEP: f64 = 1.0 / 60.0;
/// Steps in one picture while people play, and for pictures that may take a while.
const HURRY: u32 = 4;
const PATIENT: u32 = 150;
/// So many ticks may be one step while people play.
const LONG: u32 = 3;
/// And when the GPU can't keep up. Then half of the boxes flow in each picture.
const LONGER: u32 = 5;
/// Rounds for the pressure of large cells, each with both halves of them.
const ROUNDS: u32 = 8;
const ROUNDS_SPARE: u32 = 4;

/// For each block of cells the numbers of the boxes that touch it: where its list starts, and all lists.
fn sort(corner: Vec3, block: f32, size: [u32; 3], room: f32, boxes: impl Iterator<Item = Aabb>) -> (Vec<u32>, Vec<u32>) {
    let n = size.map(|s| (s / 8) as i32);
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for (i, b) in boxes.enumerate() {
        let low = ((b.min - corner - Vec3::splat(room)) / block).to_array().map(|v| v.floor().max(0.0) as i32);
        let high = ((b.max - corner + Vec3::splat(room)) / block).to_array().map(|v| v.floor().min(1e6) as i32);
        for z in low[2]..=high[2].min(n[2] - 1) {
            for y in low[1]..=high[1].min(n[1] - 1) {
                for x in low[0]..=high[0].min(n[0] - 1) {
                    pairs.push(((x + n[0] * (y + n[1] * z)) as u32, i as u32));
                }
            }
        }
    }
    let count = (n[0] * n[1] * n[2]) as usize;
    let mut starts = vec![0u32; count + 1];
    pairs.iter().for_each(|p| starts[p.0 as usize + 1] += 1);
    for i in 0..count {
        starts[i + 1] += starts[i];
    }
    let (mut at, mut list) = (starts.clone(), vec![0u32; pairs.len()]);
    for (block, i) in pairs {
        list[at[block as usize] as usize] = i;
        at[block as usize] += 1;
    }
    (starts, list)
}

impl Live {
    fn new(c: &mut Commands, plan: &AirBox) -> Result<Live> {
        let size = plan.size;
        let mut images = Vec::new();
        for i in 0..13 {
            let format = if matches!(i, PRESS | 10 | 11) { Format::Rg16f } else { Format::Rgba16f };
            let [width, height, depth] = match i {
                SMOKE..=SMOKE_THREE => size.map(|n| n * 2),
                11.. => size.map(|n| n / WIDE),
                _ => size,
            };
            let desc = ImageDesc { width, height, depth, format, ..Default::default() };
            match c.gpu.image(&desc) {
                Ok(image) => images.push(image),
                Err(why) => {
                    images.iter().for_each(|i| c.gpu.destroy_image(i));
                    return Err(why);
                }
            }
        }
        let busy = match c.gpu.buffer(size.iter().map(|n| (n / 4) as u64).product::<u64>() * 16 + 16, Memory::Gpu) {
            Ok(busy) => busy,
            Err(why) => {
                images.iter().for_each(|i| c.gpu.destroy_image(i));
                return Err(why);
            }
        };
        images.iter().for_each(|i| c.clear_image(i, [0.0; 4]));
        c.fill(&busy, 0);
        Ok(Live { busy, is_fresh: true, id: plan.id, corner: plan.corner, cell: plan.cell, size, images, turn: 0, steps: 0, time: plan.since, walls: 0 })
    }

    fn destroy(self, gpu: &mut Gpu) {
        self.images.iter().for_each(|i| gpu.destroy_image(i));
        gpu.destroy_buffer(&self.busy);
    }

    fn far(&self) -> Vec3 {
        self.corner + Vec3::new(self.size[0] as f32, self.size[1] as f32, self.size[2] as f32) * self.cell
    }

    fn bounds(&self) -> Aabb {
        Aabb { min: self.corner, max: self.far() }
    }

    fn data(&self, plan: &AirBox, scene: &Scene, dt: f64) -> AirData {
        let l = &plan.look;
        let mut order: [usize; 9] = std::array::from_fn(|i| i);
        if self.turn == 1 {
            order.swap(SMOKE, SMOKE + 1);
        }
        let more = [PRESS_TOO, PRESS_TOO + 1, PRESS_TOO + 2];
        let groups: u32 = self.size.iter().map(|n| n / 4).product();
        // What is left of an explosion goes away for good before its box does.
        let left = (plan.until - self.time) as f32;
        AirData {
            corner: self.corner,
            cell: self.cell,
            size: self.size.map(|n| n as i32),
            number: self.steps,
            wind: scene.sky.wind,
            dt: dt as f32,
            color: l.color,
            mist: l.mist,
            mist_top: if l.height > 0.0 { self.corner.y + self.cell + l.height } else { self.far().y * 2.0 - self.corner.y },
            mist_back: l.back.max(0.1),
            dusty: l.dusty,
            lasts: if left < 4.0 { left.max(0.05) * 0.25 } else { l.lasts.max(0.1) },
            still: [0; 3],
            solids: [0; 3],
            sources: [0; 3],
            seen: order.map(|i| self.images[i].texture),
            to: order.map(|i| self.images[i].storage),
            to_still: self.images[9].storage,
            still_wall: self.images[9].texture,
            is_new: (self.steps == 0) as u32,
            gravity: scene.sky.gravity.abs(),
            press_too: more.map(|i| self.images[i].texture),
            to_press_too: more.map(|i| self.images[i].storage),
            busy: self.busy.address,
            busy_from: 4 + groups * (1 + self.turn as u32),
            busy_to: 4 + groups * (2 - self.turn as u32),
            busy_three: 4 + groups * 3,
            looks: 72,
        }
    }
}

/// Cells along each side of the noise, which goes on at its other side.
const NOISE: u32 = 48;

/// Three sizes of lumps, 0 to 255.
fn noise() -> Vec<u8> {
    let bits = |x: u32, y: u32, z: u32, n: u32| {
        let mut h = x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ z.wrapping_mul(83_492_791) ^ n.wrapping_mul(2_654_435_761);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        ((h ^ (h >> 12)) & 0xffff) as f32 / 65535.0
    };
    let lumps = |p: [u32; 3], count: u32| {
        // `count` lumps along each side.
        let at = p.map(|v| (v * count) as f32 / NOISE as f32);
        let base = at.map(|v| v as u32);
        let t = [0, 1, 2].map(|i| at[i] - base[i] as f32).map(|t| t * t * (3.0 - 2.0 * t));
        (0..8u32).map(|j| {
            let e = [j & 1, j >> 1 & 1, j >> 2];
            let w: f32 = (0..3).map(|i| if e[i] == 1 { t[i] } else { 1.0 - t[i] }).product();
            bits((base[0] + e[0]) % count, (base[1] + e[1]) % count, (base[2] + e[2]) % count, count) * w
        }).sum::<f32>()
    };
    let mut all = Vec::with_capacity((NOISE * NOISE * NOISE) as usize);
    for z in 0..NOISE {
        for y in 0..NOISE {
            for x in 0..NOISE {
                let n = lumps([x, y, z], 6) * 0.5 + lumps([x, y, z], 12) * 0.3 + lumps([x, y, z], 24) * 0.2;
                // Spread wider, since sums crowd around the middle.
                all.push((((n - 0.5) * 1.7 + 0.5).clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
    }
    all
}

impl Airs {
    pub fn destroy(self, gpu: &mut Gpu) {
        self.live.into_iter().for_each(|l| l.destroy(gpu));
        self.noise.iter().for_each(|i| gpu.destroy_image(i));
    }

    /// Whether an effect at this place feeds a box instead of sending out flat pictures.
    pub fn takes(&self, kind: &str, at: Vec3) -> bool {
        matches!(kind, "smoke" | "dust") && self.live.iter().any(|l| l.bounds().closest(at) == at)
    }

    /// Makes room for smoke where there is some, and lets it flow up to the time of the picture.
    pub fn step(&mut self, c: &mut Commands, book: &Book, library: &Library, scene: &Scene, part: f32, (waits, spares): (bool, bool)) -> Result<Ready> {
        self.number += 1;
        self.now = (0, 0);
        let number = self.number;
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let smokes: Vec<_> = scene.smokes.iter().filter_map(|(e, s)| Some((*e, *s, scene.place(*e, 1.0)?.position))).collect();
        library.air(|plan| {
            plan.sync(&smokes, scene.seconds);
            plan.power = if c.gpu.is_fast && !spares { 1.0 } else { 0.0 };
            plan.eye = scene.eye(None, part).place.position;
            let old = std::mem::take(&mut self.live);
            for live in old {
                if plan.boxes.iter().any(|b| b.id == live.id) {
                    self.live.push(live);
                } else {
                    live.destroy(c.gpu);
                }
            }
            let mut all = Vec::new();
            for i in 0..plan.boxes.len() {
                let at = match self.live.iter().position(|l| l.id == plan.boxes[i].id) {
                    Some(at) => at,
                    None => {
                        self.live.push(Live::new(c, &plan.boxes[i])?);
                        self.live.len() - 1
                    }
                };
                let live = &mut self.live[at];
                let mut steps = ((now - live.time) / STEP + 1e-3).floor().max(0.0) as u32;
                // After a long break, the beginning of it is left out.
                let most = if waits { PATIENT } else { HURRY };
                if steps > most {
                    live.time += (steps - most) as f64 * STEP;
                    steps = most;
                }
                if spares && live.steps > 0 && steps < LONGER && (i + number) % 2 == 0 {
                    steps = 0;
                }
                if live.steps == 0 && steps == 0 {
                    // It is filled even while time stands still.
                    live.time -= STEP;
                    steps = 1;
                }
                if steps > 0 {
                    let rounds = if spares || !c.gpu.is_fast { ROUNDS_SPARE } else { ROUNDS };
                    live.run(c, book, scene, plan, i, steps, if spares || !c.gpu.is_fast { LONGER } else if waits { 1 } else { LONG }, rounds)?;
                }
                // The last one may be needed again.
                let (time, moments) = (live.time, &mut plan.boxes[i].moments);
                while moments.len() > 1 && moments[1].time <= time + 1e-4 {
                    moments.pop_front();
                }
                let mut data = live.data(&plan.boxes[i], scene, STEP);
                data.looks = if plan.power > 0.0 { 140 } else { 72 };
                data.is_new = std::mem::take(&mut live.is_fresh) as u32;
                all.push(data);
            }
            if all.is_empty() {
                return Ok(Ready::default());
            }
            if self.noise.is_none() {
                let image = c.gpu.image(&ImageDesc { width: NOISE, height: NOISE, depth: NOISE, format: Format::R8, ..Default::default() })?;
                c.write_image(&image, 0, 0, &noise())?;
                c.barrier(Commands::COPY, Commands::COMPUTE);
                self.noise = Some(image);
            }
            // Those that are nearer come first, as far as boxes can be sorted.
            let eye = scene.eye(None, part).place.position;
            let near = |a: &AirData| {
                let far = a.corner + Vec3::new(a.size[0] as f32, a.size[1] as f32, a.size[2] as f32) * a.cell;
                eye.distance(Aabb { min: a.corner, max: far }.closest(eye))
            };
            all.sort_by(|a, b| near(a).total_cmp(&near(b)));
            let (mut places, mut sizes) = ([0u64; MOST], [([0; 3], false); MOST]);
            for (i, data) in all.iter().enumerate().take(MOST) {
                places[i] = c.data(&[*data])?;
                sizes[i] = (data.size.map(|n| n as u32), data.is_new != 0);
            }
            // Some look one further than they need before they stop, so there is an air to look at all the way.
            let count = all.len().min(MOST);
            let mut list = [places[0]; MOST + 1];
            list[..count].copy_from_slice(&places[..count]);
            self.now = (c.data(&list)?, count as u32);
            Ok(Ready { list: self.now.0, places, count: count as u32, noise: self.noise.map_or(0, |i| i.texture), sizes })
        })
    }
}

/// Seconds in which an explosion's fire comes out.
const BURNS: f64 = 0.12;

impl Live {
    /// What comes into the air at some time.
    fn sources(&self, plan: &AirPlan, own: &AirBox, scene: &Scene, at_time: f64) -> Vec<Source> {
        let mut all = Vec::new();
        let l = &own.look;
        if l.flow > 0.0 {
            let middle = (self.corner + self.far()) * 0.5;
            let at = Vec3::new(middle.x, self.corner.y + self.cell + l.half.y, middle.z) + l.from;
            all.push(Source {
                at,
                // Less than a cell or two can't be seen by the grid.
                radius: l.width.max(self.cell * 1.2),
                velocity: l.speed,
                push: 12.0,
                gives: Vec4::new(l.flow * 6.0, 0.0, 0.0, l.heat * 6.0),
                grows: 0.0,
                blows: 0.0,
                pad: [0.0; 2],
            });
        }
        for boom in &plan.booms {
            let age = at_time - boom.since;
            if !(-1e-3..BURNS).contains(&age) {
                continue;
            }
            let fire = fireball(boom.power);
            if !own.holds(boom.at, -fire) {
                continue;
            }
            let start = (fire * 0.62).max(self.cell * 1.5);
            // It grows to the size of its fire while it burns.
            let more = (fire / start) * (fire / start) * (fire / start) - 1.0;
            all.push(Source {
                at: boom.at + Vec3::Y * (start * 0.35),
                radius: start,
                velocity: Vec3::Y * (fire * 1.5),
                push: 4.0,
                gives: Vec4::new(10.0, 14.0, 45.0, 26.0),
                grows: more.max(0.5) / BURNS as f32,
                blows: 28.0 * fire,
                pad: [0.0; 2],
            });
        }
        for seen in &scene.effects {
            let e = &seen.effect;
            let Some(place) = scene.place(seen.entity, 1.0) else { continue };
            if e.on == 0 || !own.holds(place.position, 0.0) {
                continue;
            }
            // Smoke, dust and heat, and how fast they rise.
            let (gives, up) = match seen.kind.as_str() {
                "smoke" => (Vec4::new(9.0, 0.0, 0.0, 0.9), 1.0),
                "dust" => (Vec4::new(0.0, 6.0, 0.0, 0.0), 0.3),
                "fire" => (Vec4::new(2.0, 0.0, 3.0, 1.6), 1.2),
                _ => continue,
            };
            all.push(Source {
                at: place.position + Vec3::Y * (0.4 * e.size),
                radius: (0.35 * e.size).max(self.cell * 1.2),
                velocity: place.rotation * (Vec3::Y * up),
                push: 6.0,
                gives: gives * e.amount,
                grows: 0.0,
                blows: 0.0,
                pad: [0.0; 2],
            });
        }
        all
    }

    fn run(&mut self, c: &mut Commands, book: &Book, scene: &Scene, plan: &AirPlan, which: usize, steps: u32, long: u32, rounds: u32) -> Result<()> {
        let get = |name: &str| book.get(name);
        let (wall, turns, move_on) = (get("render/air_wall.comp")?, get("render/air_turns.comp")?, get("render/air_move.comp")?);
        let (press, wide, join, carry) = (get("render/air_press.comp")?, get("render/air_wide.comp")?, get("render/air_join.comp")?, get("render/air_carry.comp")?);
        let busy = get("render/air_busy.comp")?;
        let solids = &plan.boxes[which];
        let groups = self.size.map(|n| n / 8);
        let fine = groups.map(|n| n * 2);
        let (block, room) = (self.cell * 8.0, self.cell * 1.5);
        let wait = |c: &mut Commands| c.barrier(Commands::COMPUTE | Commands::COPY, Commands::COMPUTE);
        fn list<T: Copy>(c: &mut Commands, things: &[T], sorted: (Vec<u32>, Vec<u32>)) -> Result<[u64; 3]> {
            Ok([c.data(things)?, c.data(&sorted.0)?, c.data(&sorted.1)?])
        }
        wait(c);
        if self.walls != solids.changes {
            self.walls = solids.changes;
            let by_block = sort(self.corner, block, self.size, room, solids.still.iter().map(Solid::bounds));
            let mut data = self.data(solids, scene, STEP);
            data.still = list(c, &solids.still, by_block)?;
            let data = c.data(&[data])?;
            c.dispatch(&wall, &[data, 1], groups);
            wait(c);
        }
        let (mut known, mut moving, mut is_moved) = (None, [0u64; 3], true);
        // Where pictures come slowly, short steps would make them slower still. Long ones are hardly seen to be coarser.
        let mut left = steps;
        while left > 0 {
            let ticks = left.div_ceil(left.div_ceil(long));
            left -= ticks;
            self.time += STEP * ticks as f64;
            // What moved at that time.
            let moment = solids.moments.iter().rposition(|m| m.time <= self.time + 1e-4).or((!solids.moments.is_empty()).then_some(0));
            if moment != known || is_moved {
                known = moment;
                let all: &[Solid] = moment.map_or(&[], |m| &solids.moments[m].moving);
                moving = list(c, all, sort(self.corner, block, self.size, room, all.iter().map(Solid::bounds)))?;
                is_moved = true;
            }
            let sources = self.sources(plan, solids, scene, self.time);
            let boxes = sources.iter().map(|s| Aabb::around(s.at, Vec3::splat(s.radius)));
            let by_block = sort(self.corner, block, self.size, room, boxes);
            let mut data = self.data(solids, scene, STEP * ticks as f64);
            data.solids = moving;
            data.sources = list(c, &sources, by_block)?;
            let data = c.data(&[data])?;
            c.zone("air flows", |c| {
                if is_moved {
                    is_moved = false;
                    c.dispatch(&wall, &[data, 0], groups);
                }
                c.dispatch(&turns, &data, groups);
                wait(c);
                c.dispatch(&move_on, &data, groups);
                wait(c);
                c.dispatch(&press, &[data, 0], groups);
                wait(c);
                c.dispatch(&press, &[data, 1], groups);
                for round in 0..rounds * 2 {
                    wait(c);
                    c.dispatch(&wide, &[data, (round & 1) as u64], self.size.map(|n| (n / WIDE).div_ceil(4)));
                }
                wait(c);
                c.dispatch(&press, &[data, 2], groups.map(|n| n + 1));
                wait(c);
                c.dispatch(&join, &data, groups);
                wait(c);
            });
            c.zone("air carries", |c| {
                c.dispatch(&busy, &[data, 0], [1; 3]);
                wait(c);
                c.dispatch(&busy, &[data, 1], fine);
                c.barrier(Commands::COMPUTE, Commands::COMPUTE | Commands::INDIRECT);
                c.dispatch_indirect(&carry, &[data, 0], &self.busy, 0);
                wait(c);
                c.dispatch_indirect(&carry, &[data, 1], &self.busy, 0);
                wait(c);
            });
            self.turn = 1 - self.turn;
            self.steps += ticks;
        }
        Ok(())
    }
}

impl Airs {
    /// Light that reaches the smoke. `frame` has to have its rays and probes.
    pub fn light(&self, c: &mut Commands, book: &Book, frame: u64, ready: Ready) -> Result<()> {
        let lit = book.get("render/air_lit.comp")?;
        c.zone("air light", |c| {
            for (at, ([x, y, z], is_new)) in ready.places.iter().zip(ready.sizes).take(ready.count as usize) {
                // A quarter of the cells gets its turn, and all of them the first time.
                c.dispatch(&lit, &[frame, *at], [if is_new { x / 8 } else { x.div_ceil(32) }, y / 8, z / 8]);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_know_what_touches_them() {
        let boxes = [Aabb::around(Vec3::splat(0.5), Vec3::splat(0.1)), Aabb::around(Vec3::new(1.0, 0.5, 0.5), Vec3::splat(0.2)), Aabb::around(Vec3::splat(-9.0), Vec3::ONE)];
        let (starts, list) = sort(Vec3::ZERO, 1.0, [16, 8, 8], 0.0, boxes.into_iter());
        assert_eq!((starts, list), (vec![0, 2, 3], vec![0, 1, 1]));
    }
}
