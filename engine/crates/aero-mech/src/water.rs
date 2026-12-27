//! Water with a surface: what is under it, what floats on it, and what makes waves.
use crate::components::Water;
use crate::Mechanics;
use aero_math::{exp, Aabb, Quat, Vec3};
use aero_physics::water::{Swell, WaterGrid};
use aero_physics::{BodyId, QueryFilter, Shape, SwimState};
use aero_script::{rows, Component};
use aero_world::{Entity, Event, World};

pub(crate) struct WaterSlot {
    pub entity: Entity,
    pub grid: WaterGrid,
    /// The box that it was made for: middle, half sizes, and detail.
    pub made_for: (Vec3, Vec3, f32),
    /// Of everything that stands in it.
    pub ground_key: u64,
    /// Bodies that were wet in the last tick, by their numbers.
    pub wet: Vec<BodyId>,
}

/// Where a body or walker went into the water, and how hard.
#[derive(Clone, Copy, Debug)]
pub struct Splash {
    pub at: Vec3,
    /// Cubic metres of what went in, and its speed.
    pub size: f32,
    pub speed: f32,
}

/// What a picture needs to know.
pub struct WaterView<'a> {
    pub entity: Entity,
    pub grid: &'a WaterGrid,
    /// Of the swell.
    pub time: f32,
}

/// Cells of a water of usual detail.
const CELLS: f32 = 14_000.0;
/// Cells that one body lifts at most. Larger ones lift fewer than they should.
const FOOTPRINT: usize = 6000;

/// From where to where a vertical line goes through a convex shape.
fn column(shape: &Shape, at: Vec3, turn: Quat, x: f32, z: f32) -> Option<(f32, f32)> {
    let back = turn.conjugate();
    // `t` along the line is the height itself.
    let (from, way) = (back * (Vec3::new(x, 0.0, z) - at), back * Vec3::Y);
    let slabs = |middle: Vec3, half: Vec3| {
        let (mut low, mut high) = (f32::MIN, f32::MAX);
        for (o, d, h) in [(from.x - middle.x, way.x, half.x), (from.y - middle.y, way.y, half.y), (from.z - middle.z, way.z, half.z)] {
            if d.abs() < 1e-6 {
                if o.abs() > h {
                    return None;
                }
                continue;
            }
            let (a, b) = ((-h - o) / d, (h - o) / d);
            low = low.max(a.min(b));
            high = high.min(a.max(b));
        }
        (low < high).then_some((low, high))
    };
    match shape {
        Shape::Box { half } => slabs(Vec3::ZERO, *half),
        Shape::Sphere { radius } => {
            let flat = (x - at.x) * (x - at.x) + (z - at.z) * (z - at.z);
            (flat < radius * radius).then(|| {
                let h = (radius * radius - flat).sqrt();
                (at.y - h, at.y + h)
            })
        }
        Shape::ConvexHull(hull) => {
            let (mut low, mut high) = (f32::MIN, f32::MAX);
            for p in &hull.polygons {
                let (d, o) = (p.normal.dot(way), p.offset - p.normal.dot(from));
                if d.abs() < 1e-6 {
                    if o < 0.0 {
                        return None;
                    }
                } else if d > 0.0 {
                    high = high.min(o / d);
                } else {
                    low = low.max(o / d);
                }
            }
            (low < high).then_some((low, high))
        }
        // As large as a box that has nearly the same area.
        _ => {
            let b = shape.local_bounds();
            slabs(b.center(), Vec3::new(b.half().x * 0.89, b.half().y, b.half().z * 0.89))
        }
    }
}

fn is_inside(shape: &Shape, p: Vec3) -> bool {
    match shape {
        Shape::Sphere { radius } => p.length_squared() < radius * radius,
        Shape::ConvexHull(h) => h.contains_local(p, 0.0),
        Shape::Capsule { half_height, radius } => (p - Vec3::Y * p.y.clamp(-half_height, *half_height)).length_squared() < radius * radius,
        Shape::Cylinder { radius, .. } => p.x * p.x + p.z * p.z < radius * radius,
        _ => true,
    }
}

/// Points spread evenly in a convex shape, with half the height that each stands for.
fn points(shape: &Shape, at: Vec3, turn: Quat, visit: &mut dyn FnMut(Vec3, f32, f32), volume_of: f32) {
    let b = shape.local_bounds();
    let (middle, half) = (b.center(), b.half());
    let least = half.min_element().max(1e-4);
    let count = half.to_array().map(|h| ((h / least).ceil() as usize).clamp(2, 4));
    let step = Vec3::new(half.x / count[0] as f32, half.y / count[1] as f32, half.z / count[2] as f32);
    let tall = (turn * (Vec3::X * step.x)).y.abs() + (turn * (Vec3::Y * step.y)).y.abs() + (turn * (Vec3::Z * step.z)).y.abs();
    let (mut found, mut n) = ([Vec3::ZERO; 64], 0);
    for z in 0..count[2] {
        for y in 0..count[1] {
            for x in 0..count[0] {
                let p = middle - half + Vec3::new((2 * x + 1) as f32 * step.x, (2 * y + 1) as f32 * step.y, (2 * z + 1) as f32 * step.z);
                if is_inside(shape, p) {
                    found[n] = p;
                    n += 1;
                }
            }
        }
    }
    if n == 0 {
        (found[0], n) = (middle, 1);
    }
    found[..n].iter().for_each(|p| visit(at + turn * *p, tall, volume_of / n as f32));
}

fn parts<'a>(shape: &'a Shape, at: Vec3, turn: Quat, visit: &mut dyn FnMut(&'a Shape, Vec3, Quat)) {
    match shape {
        Shape::Compound(all) => all.iter().for_each(|c| parts(&c.shape, at + turn * c.offset, turn * c.rotation, visit)),
        _ => visit(shape, at, turn),
    }
}

/// The surface around a body, as a plane. Right where it is, the water is higher for a moment because of the body
/// itself, and it would bounce on that.
struct Level {
    middle: [f32; 2],
    height: f32,
    slope: [f32; 2],
    speed: Vec3,
}

impl Level {
    fn beside(b: &Aabb, cell: f32, surface: impl Fn(f32, f32) -> Option<(f32, Vec3)>) -> Option<Level> {
        let (c, half) = (b.center(), b.half());
        let far = [half.x + 1.5 * cell, half.z + 1.5 * cell];
        let sides = [surface(c.x - far[0], c.z), surface(c.x + far[0], c.z), surface(c.x, c.z - far[1]), surface(c.x, c.z + far[1])];
        let known = sides.iter().flatten().count() as f32;
        if known == 0.0 {
            let (height, speed) = surface(c.x, c.z)?;
            return Some(Level { middle: [c.x, c.z], height, slope: [0.0; 2], speed });
        }
        let (height, speed) = sides.iter().flatten().fold((0.0, Vec3::ZERO), |s, o| (s.0 + o.0 / known, s.1 + o.1 / known));
        let slope = [0, 1].map(|i| match (sides[2 * i], sides[2 * i + 1]) {
            (Some(a), Some(b)) => ((b.0 - a.0) / (2.0 * far[i])).clamp(-1.0, 1.0),
            _ => 0.0,
        });
        Some(Level { middle: [c.x, c.z], height, slope, speed })
    }

    fn at(&self, x: f32, z: f32) -> (f32, Vec3) {
        (self.height + self.slope[0] * (x - self.middle[0]) + self.slope[1] * (z - self.middle[1]), self.speed)
    }
}

impl Mechanics {
    /// All water as it is after the last tick.
    pub fn waters(&self) -> impl Iterator<Item = WaterView<'_>> {
        self.water_slots.iter().map(|s| WaterView { entity: s.entity, grid: &s.grid, time: self.sim_time })
    }

    pub(crate) fn step_waters(&mut self, world: &mut World, dt: f32, gravity: f32) {
        self.swims.clear();
        self.splashes.clear();
        if world.table(Water::NAME).map_or(true, |t| t.is_empty()) {
            self.water_slots.clear();
            return;
        }
        let (entities, all) = rows::<Water>(world);
        let waters: Vec<(Entity, Water, Vec3)> = entities.iter().zip(all).filter_map(|(i, w)| Some((world.entity(*i)?, *w, aero_script::placed(world, *i)?.position))).collect();
        self.water_slots.retain(|s| waters.iter().any(|w| w.0 == s.entity));
        for (entity, water, place) in &waters {
            let half = water.half.max(Vec3::splat(0.01));
            let made_for = (*place, half, water.detail);
            let old = self.water_slots.iter().position(|s| s.entity == *entity);
            let mut slot = match old {
                Some(i) => self.water_slots.remove(i),
                None => {
                    let cells = (CELLS * water.detail.clamp(0.1, 8.0)).min(130_000.0);
                    let grid = WaterGrid::new([place.x - half.x, place.z - half.z], [half.x * 2.0, half.z * 2.0], cells, place.y - half.y);
                    WaterSlot { entity: *entity, grid, made_for, ground_key: 0, wet: Vec::new() }
                }
            };
            if slot.made_for != made_for {
                slot = WaterSlot { made_for, ground_key: 0, wet: Vec::new(), grid: WaterGrid::new([place.x - half.x, place.z - half.z], [half.x * 2.0, half.z * 2.0], (CELLS * water.detail.clamp(0.1, 8.0)).min(130_000.0), place.y - half.y), entity: *entity };
            }
            slot.grid.is_open = water.open != 0;
            (slot.grid.surf.way, slot.grid.surf.gap) = ([water.surf.x, water.surf.z], water.surf_gap);
            self.step_water(&mut slot, water, *place, dt, gravity.abs());
            if let Some((at, power)) = slot.grid.rush() {
                let kind = world.texts.put("rush");
                world.events.send(Event { kind, source: Entity::NONE, target: Entity::NONE, value: power, at });
            }
            self.water_slots.push(slot);
        }
        // In the same order as before, whatever was added.
        self.water_slots.sort_by_key(|s| s.entity.index);
        if !self.splashes.is_empty() {
            let kind = world.texts.put("splash");
            for s in &self.splashes {
                world.events.send(Event { kind, source: Entity::NONE, target: Entity::NONE, value: s.speed, at: s.at });
            }
        }
    }

    fn step_water(&mut self, slot: &mut WaterSlot, water: &Water, place: Vec3, dt: f32, gravity: f32) {
        let half = slot.made_for.1;
        let (bottom, top) = (place.y - half.y, place.y + half.y);
        let is_new = slot.ground_key == 0;
        self.find_bed(slot, bottom, top + half.y.max(2.0), water.density);
        let grid = &mut slot.grid;
        if is_new {
            let level = if water.full > 0.0 { bottom + water.full } else { top };
            grid.fill([place.x + water.from.x, place.z + water.from.z], level);
        }
        if water.pours != 0.0 {
            grid.pour(place.x + water.from.x, place.z + water.from.z, water.pours * dt);
        }
        for (at, power) in &self.booms {
            let size = aero_math::powf(*power, 1.0 / 3.0);
            let reach = 3.0 * size;
            // Near the surface, above or below it, including right next to a shore or dam wall.
            if let Some((surface, sx, sz)) = grid.nearest_wet(at.x, at.z, reach).filter(|s| (at.y - s.0).abs() < 2.5 * size) {
                let near = 1.0 - (at.y - surface).abs() / (2.5 * size);
                grid.push_away(at.x, at.z, 9.0 * size * near, reach);
                grid.throw_up(sx, sz, 0.4 * reach, 1.2 * size * size * size * near, 6.0 + 7.0 * size.sqrt() * near, 0.82);
                self.splashes.push(Splash { at: Vec3::new(sx, surface, sz), size: size * size * size * near, speed: 12.0 * near });
            }
        }
        let swell = Swell { high: water.wave_amp.max(0.0), fast: water.wave_freq.clamp(0.05, 10.0) };
        let time = self.sim_time;
        // The swell is lower where the ground is near.
        let surface = |grid: &WaterGrid, x: f32, z: f32| {
            let (mut height, mut speed) = grid.surface(x, z)?;
            if swell.high > 0.0 {
                height += swell.height(x, z, time);
                speed.y += swell.rise(x, z, time);
            }
            Some((height, speed + water.flow))
        };
        let lift = |grid: &mut WaterGrid, shape: &Shape, at: Vec3, turn: Quat, wet: f32, level: &Level| {
            let b = shape.world_bounds(at, turn);
            let Some((low, high)) = grid.cells_in([b.min.x, b.min.z], [b.max.x, b.max.z]) else { return };
            let count = (high[0] - low[0] + 1) * (high[1] - low[1] + 1);
            if count > FOOTPRINT {
                return;
            }
            let cell = grid.cell;
            let mut sum = 0.0;
            let mut touched = [(0usize, 0.0f32); 64];
            let mut n = 0;
            for z in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    let [mx, mz] = grid.middle(x, z);
                    let Some((a, b)) = column(shape, at, turn, mx, mz) else { continue };
                    let i = grid.at(x, z);
                    let up = level.at(mx, mz).0;
                    if grid.depth[i] <= aero_physics::water::FILM {
                        continue;
                    }
                    // Things far below move the surface less.
                    let full = (b.min(up) - a.max(grid.ground[i])).max(0.0) * exp(-(up - b).max(0.0) / (2.0 * cell));
                    if count > 64 {
                        grid.lift(i, full);
                    } else {
                        touched[n] = (i, full);
                        n += 1;
                    }
                    sum += full;
                }
            }
            if count <= 64 {
                // Small ones may lie between the middles of cells, or on more of them than they fill.
                let whole = wet / (cell * cell);
                if sum > 1e-6 {
                    touched[..n].iter().for_each(|(i, full)| grid.lift(*i, full * (whole / sum).min(4.0)));
                } else if let Some((c, _)) = grid.cells_in([at.x, at.z], [at.x, at.z]) {
                    let i = grid.at(c[0], c[1]);
                    grid.lift(i, whole.min(cell));
                }
            }
        };

        let mut near = Vec::new();
        let filter = QueryFilter { include_static: false, include_kinematic: false, ..Default::default() };
        let reach = top + swell.high + 3.0;
        self.phys.overlap_aabb(&Aabb { min: place - half, max: Vec3::new(place.x + half.x, reach, place.z + half.z) }, &filter, &mut near);
        let mut wet_now = Vec::new();
        for body in near {
            let i = body.index as usize;
            let (Some(at), Some(turn), Some(mass)) = (self.phys.position(body), self.phys.rotation(body), self.phys.mass(body)) else { continue };
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[i]) else { continue };
            let is_asleep = self.phys.bodies.is_asleep(i);
            let was_wet = slot.wet.binary_search_by_key(&body.index, |b| b.index).is_ok_and(|p| slot.wet[p] == body);
            let (v, w) = (self.phys.bodies.vel(i), self.phys.bodies.ang_vel(i));
            let volume = shape.mass_props(1.0).mass.max(0.0);
            if volume < 1e-9 || mass <= 0.0 {
                continue;
            }
            let Some(level) = Level::beside(&shape.world_bounds(at, turn), slot.grid.cell, |x, z| surface(&slot.grid, x, z)) else { continue };
            // Cars have trapped cabin air so they float briefly before flooding and sinking.
            let car_slot = self.vehicle_slots.iter().position(|vs| vs.vehicle.chassis == body && vs.vehicle.kind == aero_physics::VehicleKind::Car);
            let air_boost = car_slot.map_or(1.0, |ci| {
                let f = self.vehicle_slots[ci].flood;
                1.0 + (1.0 - f) * 2.4
            });
            let (mut push, mut twist, mut wet, mut stirs) = (Vec3::ZERO, Vec3::ZERO, 0.0f32, 0.0f32);
            let mut surface_at = at;
            parts(shape, at, turn, &mut |part, place, turned| {
                let own = if matches!(shape, Shape::Compound(_)) { part.mass_props(1.0).mass } else { volume };
                let mut own_wet = 0.0;
                let half = part.local_bounds().half();
                let long = |way: Vec3| 2.0 * (turned.conjugate() * way).abs().dot(half);
                // What goes up and down makes waves, and has to give them their force: as much as a hump of water weighs
                // that runs away from its sides as fast as waves do here.
                let around = part.world_bounds(place, turned);
                let (wide, area) = (around.half(), own / (2.0 * around.half().y).max(1e-3));
                let deep = (level.height - around.max.y).max(0.0) / area.sqrt().max(1e-3);
                let gives = water.density * gravity * area * area / (slot.grid.wave_speed(at.x, at.z, dt, gravity) * 4.0 * (wide.x + wide.z)) * exp(-2.0 * deep);
                let bobs = gives / (mass * own / volume);
                points(part, place, turned, &mut |p, tall, share| {
                    let (height, speed) = level.at(p.x, p.z);
                    let part = ((height - p.y) / (2.0 * tall) + 0.5).clamp(0.0, 1.0);
                    if part <= 0.0 {
                        return;
                    }
                    let under = share * part;
                    own_wet += under;
                    surface_at.y = height;
                    stirs = stirs.max(speed.length());
                    let r = p - at;
                    let slower = speed - (v + w.cross(r));
                    // What little of a light thing is in the water still moves as much water as is there.
                    let weighs = (mass * share / volume).min(water.density * under);
                    // Water has to go out of the way: the more so, the shorter the thing is on its way through it.
                    let fast = slower.length();
                    let holds = if fast > 1e-4 { water.linear_drag.max(0.0) * 0.4 * (1.0 + 1.5 * fast / long(slower / fast).max(0.05)) } else { 0.0 };
                    let (flat, up) = (weighs * (1.0 - exp(-dt * holds)), mass * share / volume * (1.0 - exp(-dt * bobs)));
                    let one = Vec3::new(slower.x * flat, -(v + w.cross(r)).y * flat.max(up) + under * water.density * air_boost * gravity * dt, slower.z * flat);
                    push += one;
                    twist += r.cross(one);
                }, own);
                wet += own_wet;
                if own_wet > 0.0 {
                    lift(&mut slot.grid, part, place, turned, own_wet, &level);
                }
            });
            if wet <= 0.0 {
                continue;
            }
            wet_now.push(body);
            if let Some(ci) = car_slot {
                self.vehicle_slots[ci].flood = (self.vehicle_slots[ci].flood + dt / 3.5).min(1.0);
            }
            let speed = v.length();
            if !was_wet && speed > 1.5 && self.splashes.len() < 64 {
                self.splashes.push(Splash { at: Vec3::new(at.x, surface_at.y, at.z), size: volume, speed });
                let r = aero_math::powf(volume, 1.0 / 3.0).clamp(0.25, 3.0);
                slot.grid.add_foam(at.x, at.z, r * 1.4, ((speed - 1.2) * 0.2).clamp(0.15, 0.9));
                // A crown of about a quarter of what it pushes away.
                let fast = (-v.y).max(0.0) * 0.85 + speed * 0.15;
                slot.grid.throw_up(at.x, at.z, r * 0.5, 0.25 * volume, fast.min(14.0), 0.55);
            }
            // What floats at rest may sleep.
            if is_asleep && was_wet && stirs < 0.04 {
                continue;
            }
            let slows = exp(-dt * water.angular_drag.max(0.0) * 0.5 * wet / volume);
            let turned = self.phys.bodies.apply_world_inv_inertia(i, twist);
            self.phys.set_velocity(body, v + push / mass, w * slows + turned);
        }
        slot.wet = wet_now;
        // Slowly drain cars that leave the water.
        for vs in &mut self.vehicle_slots {
            if vs.flood > 0.0 && !slot.wet.contains(&vs.vehicle.chassis) {
                vs.flood = (vs.flood - dt * 0.5).max(0.0);
            }
        }

        // Those who walk make waves too, and swim where they can't stand.
        for (index, walker) in self.walker_slots.iter().enumerate().filter(|w| w.1.active) {
            let (at, s) = (walker.ctrl.position, &walker.ctrl.settings);
            let tall = s.standing_half_height + s.radius;
            let shape = Shape::Capsule { half_height: s.standing_half_height, radius: s.radius };
            let Some(level) = Level::beside(&shape.world_bounds(at, Quat::IDENTITY), slot.grid.cell, |x, z| surface(&slot.grid, x, z)) else { continue };
            let (height, speed) = (level.height, level.speed);
            let part = ((height - (at.y - tall)) / (2.0 * tall)).clamp(0.0, 1.0);
            if part <= 0.0 || at.y - tall > height || at.y + tall < bottom {
                continue;
            }
            // Who swims lies in the water, and pushes no more of it away than a body is big: the capsule has room to spare.
            let along = Vec3::new(walker.ctrl.velocity.x, 0.0, walker.ctrl.velocity.z);
            let (turned, share) = if part > 0.66 && !walker.ctrl.grounded { (Quat::from_to(Vec3::Y, (Vec3::Y * 0.3 + along).normalize()), 0.2) } else { (Quat::IDENTITY, 0.6) };
            lift(&mut slot.grid, &shape, at, turned, share * part * std::f32::consts::PI * s.radius * s.radius * 2.0 * tall, &level);
            // The feet of somebody who swims fast beat the water white.
            let fast = along.length();
            if share < 0.5 && fast > 0.9 && height - at.y < 0.8 {
                let feet = at - along / fast * 0.9;
                slot.grid.add_foam(feet.x, feet.z, 0.4, ((fast - 0.9) * 0.6).min(0.55));
            }
            let state = SwimState { in_water: part > 0.5, surface_y: height, buoyancy: gravity * 2.2, drag: 3.5 };
            self.swims.push((index as u32, state, speed * part, part));
        }
        slot.grid.step(dt, gravity);
    }

    /// Looks at what stands or rests heavily in the water, if any of it has changed.
    fn find_bed(&self, slot: &mut WaterSlot, bottom: f32, top: f32, water_density: f32) {
        let grid = &mut slot.grid;
        let [x, z] = grid.corner;
        let far = [x + grid.size[0] as f32 * grid.cell, z + grid.size[1] as f32 * grid.cell];
        let bounds = Aabb { min: Vec3::new(x, bottom - 20.0, z), max: Vec3::new(far[0], top, far[1]) };
        let mut found = Vec::new();
        self.phys.overlap_aabb(&bounds, &QueryFilter { include_dynamic: true, ..Default::default() }, &mut found);
        // Only static geometry and settled sinking rubble/bodies act as a dam.
        found.retain(|&b| {
            let i = b.index as usize;
            if !self.phys.bodies.is_dynamic(i) {
                return true;
            }
            let settled = self.phys.bodies.is_asleep(i)
                || self.phys.bodies.vel(i).length_squared() < 0.04;
            if !settled {
                return false;
            }
            let (Some(mass), Some(shape)) = (
                self.phys.mass(b),
                self.phys.shape(self.phys.bodies.shape[i]),
            ) else {
                return false;
            };
            let vol = shape.mass_props(1.0).mass.max(1e-6);
            mass / vol > water_density * 1.05
        });
        found.sort_unstable_by_key(|b| b.index);
        let mut key = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: u32| key = (key ^ v as u64).wrapping_mul(0x100_0000_01b3);
        for b in &found {
            mix(b.index);
            mix(b.gen);
            let sid = self.phys.bodies.shape[b.index as usize];
            mix(sid.index);
            mix(sid.gen);
            let (at, turn) = (self.phys.position(*b).unwrap_or(Vec3::ZERO), self.phys.rotation(*b).unwrap_or(Quat::IDENTITY));
            // What rolls by less than a centimetre changes nothing.
            [at.x, at.y, at.z, turn.x, turn.y, turn.z, turn.w].iter().for_each(|v| mix((v * 100.0).round() as i32 as u32));
        }
        let key = key | 1;
        if key == slot.ground_key {
            return;
        }
        slot.ground_key = key;
        // Direct heightfield samples (handles valleys, slopes, and dug pits cleanly without triangle allocs).
        let mut hf_floor: Vec<f32> = Vec::new();
        // For each cell, from where to where something is solid.
        let mut spans: Vec<(u32, f32, f32)> = Vec::new();
        for body in found {
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[body.index as usize]) else { continue };
            let (Some(at), Some(turn)) = (self.phys.position(body), self.phys.rotation(body)) else { continue };
            parts(shape, at, turn, &mut |part, at, turn| {
                let surfaces = |spans: &mut Vec<(u32, f32, f32)>, triangles: &[[Vec3; 3]]| {
                    // Where a line up goes into something, and where it comes out.
                    let mut hits: Vec<(u32, f32, bool)> = Vec::new();
                    for [a, b, c] in triangles {
                        let normal = (*b - *a).cross(*c - *a);
                        if normal.y.abs() < 1e-9 {
                            continue;
                        }
                        let t = Aabb::of(&[*a, *b, *c]);
                        let Some((low, high)) = grid.cells_in([t.min.x, t.min.z], [t.max.x, t.max.z]) else { continue };
                        for z in low[1]..=high[1] {
                            for x in low[0]..=high[0] {
                                let [mx, mz] = grid.middle(x, z);
                                let side = |p: Vec3, q: Vec3| ((q.x - p.x) * (mz - p.z) - (q.z - p.z) * (mx - p.x)) * -normal.y.signum();
                                if side(*a, *b) >= 0.0 && side(*b, *c) >= 0.0 && side(*c, *a) >= 0.0 {
                                    let y = a.y - ((mx - a.x) * normal.x + (mz - a.z) * normal.z) / normal.y;
                                    hits.push((grid.at(x, z) as u32, y, normal.y > 0.0));
                                }
                            }
                        }
                    }
                    hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
                    let mut start = f32::MIN;
                    let mut last = u32::MAX;
                    for (cell, y, is_top) in hits {
                        if cell != last {
                            (last, start) = (cell, f32::MIN);
                        }
                        if is_top { spans.push((cell, start, y)); } else { start = y; }
                    }
                };
                match part {
                    Shape::TriMesh(mesh) => {
                        let all: Vec<[Vec3; 3]> = (0..mesh.indices.len() as u32).map(|t| {
                            let (a, b, c) = mesh.triangle(t);
                            [a, b, c].map(|p| at + turn * p)
                        }).collect();
                        surfaces(&mut spans, &all);
                    }
                    Shape::HeightField(field) => {
                        let b = part.world_bounds(at, turn);
                        let Some((low, high)) = grid.cells_in([b.min.x, b.min.z], [b.max.x, b.max.z]) else { return };
                        if hf_floor.is_empty() {
                            hf_floor.resize(grid.ground.len(), f32::NAN);
                        }
                        let inv_turn = turn.conjugate();
                        for z in low[1]..=high[1] {
                            for x in low[0]..=high[0] {
                                let [mx, mz] = grid.middle(x, z);
                                let loc = inv_turn * (Vec3::new(mx, at.y, mz) - at);
                                if let Some((hy, _)) = field.sample(loc.x, loc.z) {
                                    let wy = (at + turn * Vec3::new(loc.x, hy, loc.z)).y;
                                    let ci = grid.at(x, z);
                                    if hf_floor[ci].is_nan() || wy > hf_floor[ci] {
                                        hf_floor[ci] = wy;
                                    }
                                }
                            }
                        }
                    }
                    _ => {
                        let b = part.world_bounds(at, turn);
                        let Some((low, high)) = grid.cells_in([b.min.x, b.min.z], [b.max.x, b.max.z]) else { return };
                        for z in low[1]..=high[1] {
                            for x in low[0]..=high[0] {
                                let [mx, mz] = grid.middle(x, z);
                                if let Some((a, b)) = column(part, at, turn, mx, mz) {
                                    spans.push((grid.at(x, z) as u32, a, b));
                                }
                            }
                        }
                    }
                }
            });
        }
        spans.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut next = 0;
        let min_pit = bottom - 20.0;
        for i in 0..grid.ground.len() {
            let land = hf_floor.get(i).copied().filter(|h| !h.is_nan());
            // Nothing was under it until now.
            let is_found = land.is_some() && grid.ground[i] == bottom;
            let mut height = land.map_or(bottom, |h| h.max(min_pit));
            while next < spans.len() && spans[next].0 as usize == i {
                let (_, low, high) = spans[next];
                // What hangs above the ground lets water through.
                if low <= height + 0.05 {
                    height = height.max(high);
                }
                next += 1;
            }
            if is_found { grid.found_ground(i, height) } else { grid.set_ground(i, height) }
        }
    }
}
