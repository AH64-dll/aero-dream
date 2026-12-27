//! Shock-wave propagation and blast impulses split out of `rubble.rs` for fast big scenes.
use crate::components::{Blast, Breakable};
use crate::rubble::{BlastSlot, Rubble};
use crate::Mechanics;
use aero_jobs::Pool;
use aero_math::{Aabb, Ray, Vec3};
use aero_physics::{BodyId, QueryFilter};
use aero_script::{row_of, rows, Component, Place};
use aero_world::{Entity, Event, Text, Value, World};

const THROWS: f32 = 2.0;
const LASTS: f32 = 0.004;
const SHARES: f32 = 1.5;
const PUSHES: f32 = 300.0;
const FAINT: f32 = 8.0;
const SHOCK: f32 = 340.0 / 60.0;
const BREAKS: usize = 600;
const TOGETHER: usize = 4;

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
fn hash_01(x: u32) -> f32 {
    (hash_u32(x) & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// A single detonation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Boom {
    pub entity: Entity,
    pub at: Vec3,
    pub power: f32,
    pub throws: f32,
    pub push: f32,
}

impl Boom {
    #[inline]
    pub(crate) fn push_at(&self, distance: f32) -> f32 {
        // Hopkinson-Cranz scaled decay: close bricks crush and fly fast while distant ones slow
        // down rapidly for normal charges, without starving very large shock waves at long range.
        let s = aero_math::powf((self.power / 30.0).max(0.05), 0.3333);
        let d = distance.max(0.45);
        // Right beside the charge its own hot gas hits as well.
        let close = 0.8 * s / d;
        self.push * 1.35 * (1.0 + close * close) / (d * (0.75 + 0.25 * (d / s)))
    }

    #[inline]
    pub(crate) fn reach(&self) -> f32 {
        let s = aero_math::powf((self.power / 30.0).max(0.05), 0.3333);
        let ratio = (self.push * 1.35 / FAINT).max(1.0);
        // Solve d * (0.75 + 0.25 * d / s) = ratio.
        ((9.0 * s * s + 16.0 * s * ratio).sqrt() - 3.0 * s) * 0.5
    }
}

/// Active shock wave propagating outward across ticks.
#[derive(Clone, Debug)]
pub(crate) struct Wave {
    pub boom: Boom,
    pub age: u32,
    pub reach_box: Aabb,
    pub reach_sq: f32,
    pub left: Vec<u32>,
    pub hits: Vec<u32>,
}

impl Wave {
    pub(crate) fn new(boom: Boom, age: u32, left: Vec<u32>) -> Self {
        let r = boom.reach();
        Self {
            boom, age,
            reach_box: Aabb::around(boom.at, Vec3::splat(r)),
            reach_sq: r * r,
            left, hits: Vec::new(),
        }
    }

    #[inline]
    fn throws(&self, owner: u32) -> bool {
        self.hits.binary_search(&owner).is_ok()
            || (self.age == 0 && self.left.binary_search(&owner).is_err())
    }
}

impl Mechanics {
    /// Before bodies move: shatter requests, blast triggers, shock waves, and throw impulses.
    pub(crate) fn step_blasts(&mut self, world: &mut World, pool: &Pool) {
        self.sync_rubble(world, pool);
        let mut told: Vec<(Entity, Vec3)> = Vec::new();
        if world.table(Breakable::NAME).is_ok_and(|t| !t.is_empty()) {
            let (entities, list) = rows::<Breakable>(world);
            for (entity, _) in entities.iter().zip(list).filter(|b| b.1.shatter != 0) {
                if let Some(r) = self.rubble.get(entity).filter(|r| r.health.iter().any(|h| *h > 0.0)) {
                    told.push((r.entity, r.place));
                }
            }
        }
        let mut broke = Vec::new();
        for (entity, at) in told {
            if let Some(r) = self.rubble.get_mut(&entity.index) {
                r.health.iter_mut().for_each(|h| *h = 0.0);
                r.grounded.iter_mut().for_each(|g| *g = false);
                r.links.clear();
                r.is_weighed = false;
            }
            broke.push((entity, entity, at));
            let _ = world.set(entity, Breakable::NAME, "shatter", &Value::U32(0));
        }
        let mut fired: Vec<Boom> = Vec::new();
        if world.table(Blast::NAME).is_ok_and(|t| !t.is_empty()) {
            let (entities, list) = rows::<Blast>(world);
            for (index, blast) in entities.iter().zip(list) {
                let (Some(entity), Some(place)) =
                    (world.entity(*index), aero_script::placed(world, *index)) else { continue };
                let slot = match self.blast_slots.iter_mut().find(|s| s.entity == entity) {
                    Some(slot) => slot,
                    None => {
                        self.blast_slots.push(BlastSlot { entity, fired: 0 });
                        let last = self.blast_slots.len() - 1;
                        &mut self.blast_slots[last]
                    }
                };
                if slot.fired != blast.go {
                    slot.fired = blast.go;
                    if blast.go != 0 {
                        let pw = if blast.power.is_finite() { blast.power.clamp(1e-6, 1.0e5) } else { 1.0 };
                        let throws = if blast.push.is_finite() { blast.push.clamp(0.0, 100.0) } else { 1.0 } * THROWS;
                        let push = PUSHES * aero_math::exp(aero_math::ln(pw) * (2.0 / 3.0));
                        fired.push(Boom {
                            entity, at: crate::sync::clean_pos(place.position, Vec3::ZERO),
                            power: pw, throws, push,
                        });
                    }
                }
            }
            self.blast_slots.retain(|s| world.entity(s.entity.index) == Some(s.entity));
        } else {
            self.blast_slots.clear();
        }
        let blast_event = if fired.is_empty() { Text(0) } else { world.texts.put("blast") };
        self.booms = fired.iter().map(|b| (b.at, b.power)).collect();
        if !fired.is_empty() {
            let alive_rubble: Vec<u32> = self.rubble.iter()
                .filter(|(_, r)| r.health.iter().any(|h| *h > 0.0))
                .map(|(i, _)| *i).collect();
            for boom in &fired {
                self.waves.push(Wave::new(*boom, 0, alive_rubble.clone()));
            }
        }
        if !self.waves.is_empty() {
            self.spread(pool, &mut broke);
        }
        for b in &fired {
            world.events.send(Event {
                kind: blast_event, source: b.entity, target: b.entity, value: b.power, at: b.at,
            });
        }
        self.come_off(world, &broke);
        if !self.waves.is_empty() {
            self.fell_trees_from_blasts();
            self.blast_bodies(world, pool);
            self.waves.iter_mut().for_each(|w| w.age += 1);
            self.waves.retain(|w| !w.left.is_empty());
        }
    }

    fn spread(&mut self, pool: &Pool, broke: &mut Vec<(Entity, Entity, Vec3)>) {
        self.waves.iter_mut().for_each(|w| w.hits.clear());
        let mut order: Vec<(f32, u32)> = Vec::new();
        let mut waiting = vec![Vec::new(); self.waves.len()];
        for (&index, r) in &self.rubble {
            let bounds = r.world_bounds;
            let is_loose = !r.is_fixed || !r.pieces.is_empty();
            let mut nearest = f32::MAX;
            for (w, waits) in self.waves.iter().zip(&mut waiting) {
                if !is_loose && !bounds.overlaps(&w.reach_box) { continue; }
                if w.left.binary_search(&index).is_err() { continue; }
                let far = if is_loose { 0.0 } else { bounds.closest(w.boom.at).distance(w.boom.at) };
                if far > w.boom.reach() { continue; }
                waits.push(index);
                if far <= (w.age + 1) as f32 * SHOCK {
                    nearest = nearest.min(far);
                }
            }
            if nearest < f32::MAX {
                order.push((nearest, index));
            }
        }
        self.waves.iter_mut().zip(waiting).for_each(|(w, waits)| w.left = waits);
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut count = 0;
        for some in order.chunks(TOGETHER) {
            let mut some: Vec<u32> = some.iter().map(|o| o.1).collect();
            some.sort_unstable();
            for w in &mut self.waves {
                let rad = (w.age + 1) as f32 * SHOCK;
                let (hits, left) = std::mem::take(&mut w.left).into_iter().partition::<Vec<u32>, _>(|i| {
                    some.binary_search(i).is_ok() && self.rubble.get(i).is_some_and(|r| {
                        !r.is_fixed || !r.pieces.is_empty()
                            || r.world_bounds.closest(w.boom.at).distance(w.boom.at) <= rad
                    })
                });
                w.left = left;
                w.hits.extend(hits);
                w.hits.sort_unstable();
            }
            count += self.blast_rubble(&some, pool, broke);
            if count >= BREAKS { break; }
        }
    }

    fn blast_rubble(&mut self, some: &[u32], pool: &Pool, broke: &mut Vec<(Entity, Entity, Vec3)>) -> usize {
        let (phys, slots, waves) = (&self.phys, &self.body_slots, &self.waves);
        let mut all: Vec<(&mut Rubble, Option<(Entity, Vec3)>, usize)> = self.rubble.iter_mut()
            .filter(|(i, _)| some.binary_search(i).is_ok()).map(|(_, r)| (r, None, 0)).collect();
        pool.slices(&mut all, 1, |_, some| {
            for (r, hit, count) in some {
                let near: Vec<&Boom> = waves.iter()
                    .filter(|w| w.hits.binary_search(&r.entity.index).is_ok())
                    .map(|w| &w.boom).collect();
                if near.is_empty() || r.health.iter().all(|h| *h <= 0.0) { continue; }
                let (holds, costs) = (r.stuff.holds * r.strength, r.stuff.costs * r.strength);
                let mut middles: Vec<Vec3> = r.pattern.cells.iter().map(|c| r.to_world(c.at)).collect();
                if let Some(body) = slots.get(r.entity.index as usize)
                    .filter(|s| !r.is_open && s.active).map(|s| s.body_id)
                {
                    if let (Some(place), Some(turn)) = (phys.position(body), phys.rotation(body)) {
                        middles.iter_mut().zip(&r.pattern.cells).for_each(|(m, c)| *m = place + turn * c.at);
                    }
                }
                for piece in &r.pieces {
                    if let (Some(place), Some(turn)) =
                        (phys.position(piece.body), phys.rotation(piece.body))
                    {
                        piece.cells.iter().for_each(|c| {
                            middles[*c as usize] =
                                place + turn * (r.pattern.cells[*c as usize].at - piece.origin);
                        });
                    }
                }
                let mut most = 0.0;
                let is_brick = r.stuff.kind == aero_physics::PatternKind::Brick;
                let is_stone = matches!(r.stuff.kind, aero_physics::PatternKind::Stone | aero_physics::PatternKind::Concrete);
                let wall_half = r.pattern.cut.half;
                let min_half = wall_half.x.min(wall_half.y).min(wall_half.z);
                let is_roof = is_stone && wall_half.y <= min_half * 1.1 && wall_half.x.max(wall_half.z) > 1.0;
                let is_thin_stone = is_stone && min_half <= 0.35;
                let ent_seed = r.entity.index.wrapping_mul(0x9e37_79b9);
                for (bi, (health, b)) in r.health.iter_mut().zip(&r.pattern.bonds).enumerate() {
                    if *health <= 0.0 { continue; }
                    let (a, other) = (b.a as usize, b.b as usize);
                    let pushed = if r.pattern.cells[a].face >= r.pattern.cells[other].face {
                        a
                    } else {
                        other
                    };
                    let weighs = (r.pattern.cells[pushed].volume * r.density).max(1e-3);
                    // Spatial mortar/crack-line resistance: brick walls break along stair-stepped
                    // mortar lines into 2-12 brick lumps, while corners stay stronger.
                    let ix = (b.at.x * 1.05 + 64.0).floor() as i32;
                    let iy = (b.at.y * 1.25 + 64.0).floor() as i32;
                    let iz = (b.at.z * 1.05 + 64.0).floor() as i32;
                    let line_h = hash_01(ent_seed ^ (bi as u32).wrapping_mul(0x2c1b_3c6d));
                    let edge_x = wall_half.x - b.at.x.abs();
                    let edge_z = wall_half.z - b.at.z.abs();
                    let near_corner = wall_half.x > 0.6 && edge_x < 0.55
                        || wall_half.z > 0.6 && edge_z < 0.55;
                    let mortar_k = if is_brick {
                        let on_stair = ((ix + iy).rem_euclid(3) == 0 && b.normal.y.abs() < 0.5)
                            || ((iz + iy).rem_euclid(3) == 0 && b.normal.y.abs() < 0.5)
                            || (iy.rem_euclid(2) == 0 && b.normal.y.abs() >= 0.5 && line_h < 0.52);
                        let base = if on_stair { 0.52 } else { 1.08 + line_h * 0.72 };
                        if near_corner { base * 1.45 } else { base }
                    } else if is_roof {
                        // Roof slabs crack straight through their unsupported mid-span first.
                        let mid = if wall_half.x >= wall_half.z { b.at.x.abs() } else { b.at.z.abs() };
                        let span = wall_half.x.max(wall_half.z).max(0.5);
                        if mid < span * 0.35 || (ix + iz).rem_euclid(4) == 0 {
                            0.48
                        } else {
                            1.15 + line_h * 0.8
                        }
                    } else if is_thin_stone {
                        // Running cracks through thin concrete/stone walls under interior blasts.
                        let on_crack = (ix + iy).rem_euclid(4) == 0
                            || (iz - iy).rem_euclid(4) == 0
                            || line_h < 0.22;
                        if on_crack { 0.48 } else { 1.35 + line_h * 1.1 }
                    } else {
                        1.0
                    };
                    for blast in &near {
                        let dist = middles[a].distance(blast.at).min(middles[other].distance(blast.at));
                        let push = blast.push_at(dist);
                        if push < FAINT { continue; }
                        // Inside the crush core right beside the bomb, brick mortar always fails.
                        let crush_r = 1.75 * aero_math::powf((blast.power / 30.0).max(0.05), 0.333);
                        let local_k = if is_brick && dist < crush_r {
                            0.40
                        } else {
                            mortar_k
                        };
                        let given = push * r.pattern.cells[pushed].face;
                        let conf_gain = if is_stone { 1.0 + 1.1 * ((blast.power - 2.0) / 10.0).clamp(0.0, 1.0) } else { 1.0 };
                        let torn = (given * conf_gain) / (holds * b.area * LASTS * local_k);
                        let bent = (given * conf_gain) * (given * conf_gain)
                            / (2.0 * weighs * costs * b.area * SHARES * local_k);
                        let damage = torn.max(bent);
                        if damage > 0.14 {
                            *health = (*health - damage).max(0.0);
                            if damage > most {
                                most = damage;
                                *hit = Some((blast.entity, blast.at));
                            }
                        }
                    }
                    *count += (*health <= 0.0) as usize;
                }
                if *count > 0 {
                    r.stir();
                }
            }
        });
        let mut sum = 0;
        for (r, hit, count) in all {
            sum += count;
            broke.extend(hit.map(|(source, at)| (r.entity, source, at)));
        }
        sum
    }

    fn blast_bodies(&mut self, world: &mut World, pool: &Pool) {
        let waves: Vec<Wave> = self.waves.iter()
            .filter(|w| w.age == 0 || !w.hits.is_empty()).cloned().collect();
        if waves.is_empty() { return; }
        let mut filter = QueryFilter::default();
        (filter.include_static, filter.include_kinematic) = (false, false);
        let mut all = Aabb::EMPTY;
        for w in &waves {
            all = all.join(w.reach_box);
        }
        let mut near = Vec::new();
        // Query each wave's box separately when waves are sparse, avoiding huge dead gaps.
        if waves.len() <= 4 {
            for w in &waves {
                self.phys.overlap_aabb(&w.reach_box, &filter, &mut near);
            }
            near.sort_unstable();
            near.dedup();
        } else {
            self.phys.overlap_aabb(&all, &filter, &mut near);
        }
        if !near.is_empty() {
            (filter.include_static, filter.include_dynamic) = (true, false);
            let own: Vec<Option<BodyId>> = waves.iter().map(|w| self.body_of(w.boom.entity)).collect();
            let mut pushed: Vec<(BodyId, Vec3, Vec3)> = near.into_iter()
                .map(|b| (b, Vec3::ZERO, Vec3::ZERO)).collect();
            let (phys, own, filter, waves, owners) = (&self.phys, &own, &filter, &waves, &self.body_to_entity);
            pool.slices(&mut pushed, 64, |_, some| {
                let mut local_waves: Vec<(usize, f32)> = Vec::with_capacity(8);
                for (body, impulse, spot) in some {
                    let i = body.index as usize;
                    let Some(shape) = phys.shape(phys.bodies.shape[i]) else { continue };
                    let bounds = shape.world_bounds(phys.bodies.pos(i), phys.bodies.rot(i));
                    let (middle, half) = (bounds.center(), bounds.half());
                    let small = half.min_element();
                    let area = 2.0 * (half.x * half.y + half.y * half.z + half.z * half.x);
                    let mass = 1.0 / phys.bodies.inv_mass[i].max(1e-9);
                    let owner = owners.get(i)
                        .map_or(u32::MAX, |e| if e.is_none() { u32::MAX } else { e.index });
                    local_waves.clear();
                    let (mut strongest, mut second) = (0.0f32, 0.0f32);
                    for (wi, (w, own_b)) in waves.iter().zip(own).enumerate() {
                        if !w.reach_box.overlaps(&bounds) || Some(*body) == *own_b { continue; }
                        let dist2 = (middle - w.boom.at).length_squared();
                        if dist2 > w.reach_sq && dist2 > (w.boom.reach() + small).powi(2) { continue; }
                        if !w.throws(owner) { continue; }
                        let push = w.boom.push_at(dist2.sqrt() - small);
                        if push < FAINT { continue; }
                        let g = push * area * w.boom.throws / mass;
                        local_waves.push((wi, g));
                        if g > strongest {
                            (strongest, second) = (g, strongest);
                        } else {
                            second = second.max(g);
                        }
                    }
                    if strongest < 0.3 { continue; }
                    let mut speed = Vec3::ZERO;
                    for &(wi, gets) in &local_waves {
                        if gets < 0.05 { continue; }
                        let f = &waves[wi].boom;
                        let way = middle - f.at;
                        let distance = way.length();
                        let way = if distance > 1e-3 { way / distance } else { Vec3::Y };
                        let shade = if gets < second || gets < strongest * 0.25 {
                            0.5
                        } else if distance > 1.0 && phys.is_blocked(
                            &Ray { origin: f.at, direction: way }, distance - small, filter,
                        ) {
                            0.15
                        } else {
                            1.0
                        };
                        speed += (way + Vec3::Y * 0.25).normalize() * (gets * shade);
                    }
                    let raw = speed.length();
                    if raw < 1e-4 { continue; }
                    // Deterministic per-piece speed/direction spread so debris never forms a hollow shell.
                    let h1 = hash_01(i.wrapping_mul(0x27d4_eb2d) as u32 ^ 0x517c_c1b7);
                    let h2 = hash_01(i.wrapping_mul(0x1656_67b1) as u32 ^ 0x9e37_79b9);
                    let h3 = hash_01(i.wrapping_mul(0x85eb_ca6b) as u32 ^ 0xc2b2_ae35);
                    let spread_k = 0.65 + 0.65 * h1;
                    // Smooth saturation (v * max / (v + k)) preserves distance/mass speed differences
                    // instead of clamping every brick to an identical 22 m/s shell.
                    let soft_max = 22.0f32;
                    let target_spd = (soft_max * (raw * spread_k) / (raw * spread_k + 11.0)).min(soft_max);
                    let dir_j = (speed / raw
                        + Vec3::new((h2 - 0.5) * 0.34, (h3 - 0.35) * 0.22, (h1 - 0.5) * 0.34))
                        .normalize_or(Vec3::Y);
                    let cur_along = phys.bodies.vel(i).dot(dir_j);
                    if cur_along >= target_spd { continue; }
                    let add_spd = (target_spd - cur_along.max(0.0)).max(0.0);
                    *impulse = dir_j * (mass * add_spd);
                    *spot = middle + Vec3::new(
                        h1 - 0.5, h2 - 0.5, h3 - 0.5,
                    ) * (small * 0.45);
                }
            });
            for (body, impulse, spot) in pushed {
                if impulse != Vec3::ZERO {
                    self.phys.apply_impulse_at(body, impulse, spot);
                }
            }
        }
        let mut woke_ragdoll = false;
        for w in waves.iter().filter(|w| w.age == 0) {
            woke_ragdoll |= self.blast_walkers(world, &w.boom);
        }
        if woke_ragdoll {
            self.spawn_new_ragdolls(world, self.scan_stamp);
        }
    }

    fn blast_walkers(&mut self, world: &mut World, blast: &Boom) -> bool {
        let at = blast.at;
        let mut filter = QueryFilter::default();
        filter.include_dynamic = false;
        let mut triggered: Vec<(Entity, Vec3, Vec3, Vec<(Vec3, Vec3)>)> = Vec::new();
        let has_ragdolls = world.table(crate::components::RagdollRig::NAME)
            .is_ok_and(|t| !t.is_empty());
        // Core-heavy multipliers so arms, forearms, head, and lower legs visibly trail on tick 1.
        const BONE_GAIN: [f32; 11] = [1.12, 1.08, 0.85, 0.56, 0.34, 0.59, 0.37, 0.78, 0.44, 0.81, 0.46];
        const BONE_WHIP: [f32; 11] = [0.25, 0.35, 1.4, -1.6, -2.5, 1.5, 2.3, 1.0, 1.8, -0.9, -1.6];
        for (ei, walker) in self.walker_slots.iter_mut().enumerate().filter(|(_, w)| w.active) {
            let way = walker.ctrl.position - at;
            let distance = way.length();
            let push = blast.push_at(distance);
            if push < FAINT * 4.0 { continue; }
            let dir = way / distance.max(1e-3);
            let shade = if self.phys.raycast(&Ray { origin: at, direction: dir }, distance, &filter)
                .is_some()
            { 0.15 } else { 1.0 };
            // Whoever is small is light, but also catches less of the blast.
            let size = &walker.ctrl.settings;
            let mass = size.mass * 0.35 * 0.9 / (size.radius * (size.standing_half_height + size.radius)).max(1e-3);
            let speed = (push * 0.7 * blast.throws * shade / mass).min(20.0);
            walker.shove += (dir + Vec3::Y * 0.4).normalize() * speed;
            if has_ragdolls && speed >= 4.0 {
                if let Some(ent) = world.entity(ei as u32) {
                    if ent.generation == walker.entity_gen
                        && !self.ragdoll_slots.iter().any(|r| r.entity == ent)
                        && !self.standup_slots.iter().any(|s| s.entity == ent)
                        && matches!(world.get(ent, crate::components::RagdollRig::NAME, "active"), Ok(Value::U32(0)))
                    {
                        let scale = match world.get(ent, crate::components::RagdollRig::NAME, "scale") {
                            Ok(Value::F32(s)) if s.is_finite() => s.max(0.1),
                            _ => 1.0,
                        };
                        let root_rot = row_of::<Place>(world, ent.index)
                            .map_or(aero_math::Quat::IDENTITY, |p| p.rotation);
                        let foot_off = walker.ctrl.settings.standing_half_height + walker.ctrl.settings.radius;
                        let feet = walker.ctrl.position - Vec3::Y * foot_off;
                        let tmpl = crate::deform::limbs_of(self.build_of, world, ent.index, scale);
                        let tumble_axis = Vec3::Y.cross(dir).normalize_or(Vec3::X);
                        let base_tumble = tumble_axis * (speed * 0.45).min(7.0);
                        let mut bone_vels = Vec::with_capacity(tmpl.len());
                        for (bi, bone) in tmpl.iter().enumerate() {
                            let bp = feet + root_rot * bone.position;
                            let bway = bp - at;
                            let bdist = bway.length();
                            let bdir = bway / bdist.max(1e-3);
                            let bpush = blast.push_at(bdist);
                            let (gain, whip) = if tmpl.len() == BONE_GAIN.len() {
                                (BONE_GAIN[bi], BONE_WHIP[bi])
                            } else if bi < 4 {
                                (1.1 - bi as f32 * 0.08, 0.3)
                            } else {
                                // Legs trail behind the trunk.
                                ([0.8, 0.55, 0.4][(bi - 4) % 3], [0.9, -1.4, 1.8, -1.1][bi % 4])
                            };
                            let bspd = (bpush * 0.7 * blast.throws * shade * gain / mass).min(22.0);
                            let bv = walker.ctrl.velocity + (bdir + Vec3::Y * 0.42).normalize() * bspd;
                            let bw = base_tumble + Vec3::Y * (whip * 0.45) + bdir.cross(Vec3::Y) * whip * 0.5;
                            bone_vels.push((bv, bw));
                        }
                        triggered.push((ent, walker.ctrl.velocity + walker.shove, base_tumble, bone_vels));
                    }
                }
            }
        }
        let mut any = false;
        for (ent, vel, spin, bone_vels) in triggered {
            self.set_ragdoll_pose(ent, Vec::new(), Some(bone_vels));
            let _ = world.set(ent, crate::components::RagdollRig::NAME, "active", &Value::U32(1));
            let _ = world.set(ent, crate::components::RagdollRig::NAME, "velocity", &Value::Vec3(vel));
            let _ = world.set(ent, crate::components::RagdollRig::NAME, "spin", &Value::Vec3(spin));
            any = true;
        }
        any
    }
}
