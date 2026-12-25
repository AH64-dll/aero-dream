//! Things that break: `breakable` bodies that lose pieces where something hits them, fall when nothing carries them any more,
//! and `blast`s, which do the same to everything around them.
//!
//! A whole thing is one body. When the first piece comes off, every piece that still stands becomes a fixed body of its own, and
//! what comes off together stays together as one body of many parts.
use crate::components::{Blast, Breakable};
use crate::Mechanics;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Ray, Vec3};
use aero_physics::{
    BodyDesc, BodyId, BodyKind, CompoundChild, ContactEventKind, Cut, Pattern, PatternKind, QueryFilter, Shape, ShapeId, Stress,
};
use aero_script::{row_of, rows, Body, Component, Place};
use aero_world::{Entity, Event, Text, Value, World};
use std::collections::BTreeMap;
use std::sync::Arc;

/// What a material of `breakable` is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stuff {
    pub kind: PatternKind,
    /// Pascals that a bond holds.
    pub holds: f32,
    /// Joules to break one square metre of bond.
    pub costs: f32,
    pub friction: f32,
}

pub(crate) fn stuff(name: &str) -> Stuff {
    match name {
        "brick" => Stuff { kind: PatternKind::Brick, holds: 0.3e6, costs: 700.0, friction: 0.7 },
        "wood" => Stuff { kind: PatternKind::Wood, holds: 6.0e6, costs: 5000.0, friction: 0.5 },
        "glass" => Stuff { kind: PatternKind::Glass, holds: 3.0e6, costs: 40.0, friction: 0.35 },
        _ => Stuff { kind: PatternKind::Stone, holds: 0.8e6, costs: 2000.0, friction: 0.75 },
    }
}

/// Pieces that came off together.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub body: BodyId,
    pub shape: ShapeId,
    /// The body's middle, from the thing's own middle.
    pub origin: Vec3,
    pub cells: Vec<u32>,
}

/// A cell that rests on a cell of another breakable thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Link {
    pub cell: u32,
    pub below: Entity,
    pub below_cell: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Rubble {
    pub entity: Entity,
    pub stuff: Stuff,
    pub pattern: Arc<Pattern>,
    pub strength: f32,
    pub density: f32,
    /// Where it stood when it was whole.
    pub place: Vec3,
    pub turn: Quat,
    pub is_fixed: bool,
    /// It is no longer one body.
    pub is_open: bool,
    /// For each bond, from 1 down to 0, where it is broken.
    pub health: Vec<f32>,
    /// Cells that still stand, and the body of each once it is open.
    pub stands: Vec<bool>,
    pub posts: Vec<(BodyId, ShapeId)>,
    /// Cells on something that never moves.
    pub grounded: Vec<bool>,
    pub links: Vec<Link>,
    /// Newtons that others put on each cell.
    pub burden: Vec<f32>,
    pub pieces: Vec<Piece>,
    pub stress: Stress,
}

/// How a broken thing is drawn now.
pub struct RubbleView<'a> {
    pub entity: Entity,
    pub pattern: &'a Arc<Pattern>,
    /// For each cell, the turn and then the shift that take it from the whole thing to the world.
    pub cells: Vec<(Quat, Vec3)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlastSlot {
    pub entity: Entity,
    pub fired: u32,
}

/// What came off in this tick, for the event.
struct Broke {
    entity: Entity,
    other: Entity,
    at: Vec3,
    count: usize,
}

/// Blasts throw loose things further than they do in reality, as people expect from films.
const THROWS: f32 = 2.0;
/// Seconds that a blast pushes for, which decides what holds against it.
const LASTS: f32 = 0.004;
/// Bonds between which a piece divides what a blast gives it.
const SHARES: f32 = 1.5;
/// Pascal seconds for one kilogram of explosive at one metre.
const PUSHES: f32 = 300.0;
/// Below this push nothing notices.
const FAINT: f32 = 8.0;
/// Rounds of the stress solver times bonds, for all things together in one tick.
const STRESS_WORK: usize = 60_000;

/// Metres that a shock wave goes in one tick.
const SHOCK: f32 = 340.0 / 60.0;
/// Bonds that blasts break in one tick, more or less. What is further away waits for the next: nobody sees that it came
/// a moment later, but everybody would see the picture stop.
const BREAKS: usize = 1000;
/// Things that are looked at together until that many are broken.
const TOGETHER: usize = 8;

/// A blast.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Boom {
    pub entity: Entity,
    pub at: Vec3,
    pub power: f32,
    pub throws: f32,
    /// How hard it pushes on one square metre at one metre, in pascal seconds.
    pub push: f32,
}

/// What a blast has still to do.
#[derive(Clone, Debug)]
pub(crate) struct Wave {
    pub boom: Boom,
    /// Ticks since it went off.
    pub age: u32,
    /// Breakable things that it hasn't reached, sorted.
    pub left: Vec<u32>,
    /// Those that it reached in this tick, sorted.
    pub hits: Vec<u32>,
}

impl Wave {
    /// Whether it throws a body of this owner now.
    fn throws(&self, owner: u32) -> bool {
        self.hits.binary_search(&owner).is_ok() || self.age == 0 && self.left.binary_search(&owner).is_err()
    }
}

impl Boom {
    fn push_at(&self, distance: f32) -> f32 {
        self.push / distance.max(0.4)
    }

    fn reach(&self) -> f32 {
        self.push / FAINT
    }
}

impl Rubble {
    fn to_world(&self, local: Vec3) -> Vec3 {
        self.place + self.turn * local
    }

    fn to_local(&self, world: Vec3) -> Vec3 {
        self.turn.conjugate() * (world - self.place)
    }

    fn held(&self) -> Vec<bool> {
        let mut out = self.grounded.clone();
        self.links.iter().for_each(|l| out[l.cell as usize] = true);
        out
    }

    /// Breaks the nearest bonds among `cells` until the energy is used up. Gives what is left of it.
    /// Further away than `reach` ever less of it arrives, so that a ball makes a hole and no heap.
    fn crack(&mut self, at: Vec3, energy: f32, reach: f32, cells: &[u32]) -> f32 {
        let p = &self.pattern;
        let mut near: Vec<(f32, u32)> = Vec::new();
        for cell in cells {
            for bond in p.bonds_of(*cell) {
                let b = &p.bonds[*bond as usize];
                if b.a.min(b.b) == *cell || !cells.contains(&b.a.min(b.b)) {
                    if self.health[*bond as usize] > 0.0 {
                        near.push(((b.at - at).length(), *bond));
                    }
                }
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let cost = self.stuff.costs * self.strength;
        // A knock that can't even start a crack does nothing, however often it comes.
        let Some(first) = near.first() else { return energy };
        if energy < cost * p.bonds[first.1 as usize].area * 0.25 {
            return 0.0;
        }
        let mut left = energy;
        for (distance, bond) in near {
            let far = (distance / reach).max(1.0);
            if far > 2.0 {
                break;
            }
            let cost = cost * (far * far) * (far * far);
            let (health, area) = (&mut self.health[bond as usize], p.bonds[bond as usize].area);
            let all = cost * area * *health;
            if left < all {
                *health -= *health * left / all;
                return 0.0;
            }
            left -= all;
            *health = 0.0;
        }
        left
    }

    fn weight(&self, cell: usize, gravity: f32) -> f32 {
        self.pattern.cells[cell].volume * self.density * gravity
    }
}

impl Mechanics {
    /// Everything that has lost a piece.
    pub fn rubble(&self) -> Vec<RubbleView<'_>> {
        self.rubble.values().filter(|r| r.is_open).map(|r| {
            let mut cells = vec![(r.turn, r.place); r.pattern.cells.len()];
            for piece in &r.pieces {
                if let (Some(at), Some(turn)) = (self.phys.position(piece.body), self.phys.rotation(piece.body)) {
                    piece.cells.iter().for_each(|c| cells[*c as usize] = (turn, at - turn * piece.origin));
                }
            }
            RubbleView { entity: r.entity, pattern: &r.pattern, cells }
        }).collect()
    }

    /// How everything breakable would fall apart, whether it has or not.
    pub fn patterns(&self) -> &[Arc<Pattern>] {
        &self.patterns
    }

    fn pattern(&mut self, cut: Cut) -> Arc<Pattern> {
        if let Some(old) = self.patterns.iter().find(|p| p.cut == cut) {
            return old.clone();
        }
        self.patterns.retain(|p| Arc::strong_count(p) > 1);
        let new = Arc::new(Pattern::new(cut));
        self.patterns.push(new.clone());
        new
    }

    /// Takes in what was added, changed or removed.
    fn sync_rubble(&mut self, world: &World) {
        let Ok(table) = world.table(Breakable::NAME) else { return };
        let version = table.version;
        let is_new = version != self.last_breakable_ver;
        if !is_new && !self.rubble_waits {
            return;
        }
        self.last_breakable_ver = version;
        self.rubble_waits = false;
        let (entities, list) = rows::<Breakable>(world);
        let gone: Vec<u32> = self.rubble.iter().filter(|(i, r)| world.entity(**i) != Some(r.entity) || !entities.contains(i)).map(|(i, _)| *i).collect();
        for index in gone {
            let Some(old) = self.rubble.remove(&index) else { continue };
            self.clear_rubble(&old);
            // Without `breakable` it is whole again.
            if old.is_open {
                if let Some(slot) = self.body_slots.get_mut(index as usize).filter(|s| s.entity_gen == old.entity.generation) {
                    slot.active = false;
                    self.last_body_ver = u64::MAX;
                }
            }
        }
        let mut fresh = Vec::new();
        for (row, b) in list.iter().enumerate() {
            let Some(entity) = world.entity(entities[row]) else { continue };
            let made_of = stuff(world.texts.get(b.kind));
            let old = self.rubble.get(&entity.index);
            if let Some(old) = old.filter(|r| r.is_open || r.stuff == made_of && r.strength == b.strength && r.pattern.cut.size == b.piece && r.pattern.cut.seed == b.seed) {
                if !old.is_open || old.strength == b.strength {
                    continue;
                }
            }
            if old.is_some_and(|r| r.is_open) {
                continue;
            }
            let Some(body) = self.body_of(entity).filter(|b| self.phys.is_valid(*b)) else {
                // Its body comes with the next tick.
                self.rubble_waits = true;
                continue;
            };
            let i = body.index as usize;
            let half = match self.phys.shape(self.phys.bodies.shape[i]) {
                Some(shape) => shape.local_bounds().half(),
                None => continue,
            };
            let pattern = self.pattern(Cut { kind: made_of.kind, half, size: b.piece, seed: b.seed });
            let count = pattern.cells.len();
            self.rubble.insert(entity.index, Rubble {
                entity,
                stuff: made_of,
                strength: b.strength.max(1e-4),
                density: row_of::<Body>(world, entity.index).map_or(400.0, |b| b.density.clamp(0.1, 30_000.0)),
                place: self.phys.bodies.pos(i),
                turn: self.phys.bodies.rot(i),
                is_fixed: self.phys.bodies.kind[i] != BodyKind::Dynamic as u8,
                is_open: false,
                health: vec![1.0; pattern.bonds.len()],
                stands: vec![true; count],
                posts: Vec::new(),
                grounded: vec![false; count],
                links: Vec::new(),
                burden: vec![0.0; count],
                pieces: Vec::new(),
                stress: Stress { is_calm: true, ..Stress::default() },
                pattern,
            });
            fresh.push(entity.index);
        }
        for index in &fresh {
            self.find_ground(*index);
        }
        if !fresh.is_empty() {
            self.share_burdens();
        }
    }

    fn clear_rubble(&mut self, old: &Rubble) {
        let bodies: Vec<BodyId> = old.posts.iter().map(|p| p.0).chain(old.pieces.iter().map(|p| p.body)).collect();
        self.drop_bodies(&bodies);
        old.posts.iter().map(|p| p.1).chain(old.pieces.iter().map(|p| p.shape)).for_each(|s| self.phys.remove_shape(s));
    }

    fn drop_bodies(&mut self, bodies: &[BodyId]) {
        self.phys.remove_bodies(bodies);
        for b in bodies {
            if let Some(e) = self.body_to_entity.get_mut(b.index as usize) {
                *e = Entity::NONE;
            }
        }
    }

    /// Which cells touch something that carries them.
    fn find_ground(&mut self, index: u32) {
        let Some(r) = self.rubble.get(&index).filter(|r| r.is_fixed) else { return };
        let own = self.body_of(r.entity);
        let mut filter = QueryFilter::default();
        filter.include_dynamic = false;
        let bounds = Shape::Box { half: r.pattern.cut.half }.world_bounds(r.place, r.turn).grow(0.03);
        let mut touching = Vec::new();
        self.phys.overlap_aabb(&bounds, &filter, &mut touching);
        let (mut grounded, mut links) = (vec![false; r.stands.len()], Vec::new());
        for body in touching {
            if Some(body) == own || self.phys.bodies.is_sensor(body.index as usize) {
                continue;
            }
            let i = body.index as usize;
            let (place, turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[i]) else { continue };
            let other_bounds = shape.world_bounds(place, turn);
            let other = self.body_to_entity.get(i).and_then(|e| self.rubble.get(&e.index));
            for (c, cell) in r.pattern.cells.iter().enumerate() {
                let at = r.to_world(cell.at);
                let around = cell.shape.world_bounds(at, r.turn).grow(0.03 + cell.half.min_element() * 0.05);
                if !around.overlaps(&other_bounds) {
                    continue;
                }
                match other {
                    Some(other) => {
                        let local = other.to_local(at);
                        let near = other.pattern.cells.iter().enumerate().filter(|(i, _)| other.stands[*i]);
                        let near = near.map(|(i, c)| ((c.at - local).length(), i)).min_by(|a, b| a.0.total_cmp(&b.0));
                        // Only what lies lower carries anything, or two things could hold each other up in the air.
                        if let Some((_, k)) = near.filter(|n| other.to_world(other.pattern.cells[n.1].at).y < at.y - 0.01) {
                            links.push(Link { cell: c as u32, below: other.entity, below_cell: k as u32 });
                        }
                    }
                    None => grounded[c] |= touches(&cell.shape, at, r.turn, shape, place, turn),
                }
            }
        }
        if links.is_empty() && !grounded.contains(&true) {
            // Somebody hung it in the air, and there it stays.
            let lowest = r.pattern.cells.iter().map(|c| (r.turn * c.at).y).fold(f32::MAX, f32::min);
            grounded = r.pattern.cells.iter().map(|c| (r.turn * c.at).y < lowest + r.pattern.cut.size * 0.5).collect();
        }
        if let Some(r) = self.rubble.get_mut(&index) {
            (r.grounded, r.links) = (grounded, links);
        }
    }

    /// Weighs things on what carries them, from the top down.
    fn share_burdens(&mut self) {
        let gravity = self.last_gravity.abs();
        let mut order: Vec<(f32, u32)> = self.rubble.values().filter(|r| r.is_fixed).map(|r| (r.place.y, r.entity.index)).collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut new: BTreeMap<u32, Vec<f32>> = order.iter().map(|(_, i)| (*i, vec![0.0; self.rubble[i].stands.len()])).collect();
        for (_, index) in &order {
            let r = &self.rubble[index];
            let supports = r.links.len() + r.grounded.iter().filter(|g| **g).count();
            if r.links.is_empty() || supports == 0 {
                continue;
            }
            let all: f32 = (0..r.stands.len()).filter(|c| r.stands[*c]).map(|c| r.weight(c, gravity) + new[index][c]).sum();
            for link in &r.links {
                if let Some(cell) = new.get_mut(&link.below.index).and_then(|b| b.get_mut(link.below_cell as usize)) {
                    *cell += all / supports as f32;
                }
            }
        }
        for (index, burden) in new {
            if let Some(r) = self.rubble.get_mut(&index).filter(|r| r.burden != burden) {
                r.burden = burden;
                // What never lost anything stands as it was built.
                if r.health.iter().any(|h| *h < 1.0) {
                    r.stress.wake();
                }
            }
        }
    }

    /// Before the bodies move: blasts, and whatever was told to break.
    pub(crate) fn step_blasts(&mut self, world: &mut World, pool: &Pool) {
        self.sync_rubble(world);
        let mut told: Vec<(Entity, Vec3)> = Vec::new();
        if let Ok(table) = world.table(Breakable::NAME) {
            if !table.is_empty() {
                let (entities, list) = rows::<Breakable>(world);
                for (entity, _) in entities.iter().zip(list).filter(|b| b.1.shatter != 0) {
                    if let Some(r) = self.rubble.get(entity).filter(|r| r.health.iter().any(|h| *h > 0.0)) {
                        told.push((r.entity, r.place));
                    }
                }
            }
        }
        let mut broke = Vec::new();
        for (entity, at) in told {
            if let Some(r) = self.rubble.get_mut(&entity.index) {
                r.health.iter_mut().for_each(|h| *h = 0.0);
                r.grounded.iter_mut().for_each(|g| *g = false);
                r.links.clear();
            }
            broke.push((entity, entity, at));
            let _ = world.set(entity, Breakable::NAME, "shatter", &Value::U32(0));
        }
        let mut fired: Vec<Boom> = Vec::new();
        if world.table(Blast::NAME).is_ok_and(|t| !t.is_empty()) {
            let (entities, list) = rows::<Blast>(world);
            for (index, blast) in entities.iter().zip(list) {
                let (Some(entity), Some(place)) = (world.entity(*index), row_of::<Place>(world, *index)) else { continue };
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
                        let push = PUSHES * aero_math::exp(aero_math::ln(blast.power.max(1e-6)) * (2.0 / 3.0));
                        fired.push(Boom { entity, at: place.position, power: blast.power, throws: blast.push * THROWS, push });
                    }
                }
            }
            self.blast_slots.retain(|s| world.entity(s.entity.index) == Some(s.entity));
        } else {
            self.blast_slots.clear();
        }
        let blast_event = if fired.is_empty() { Text(0) } else { world.texts.put("blast") };
        self.booms = fired.iter().map(|b| (b.at, b.power)).collect();
        for boom in &fired {
            let left = self.rubble.iter().filter(|(_, r)| r.health.iter().any(|h| *h > 0.0)).map(|(i, _)| *i).collect();
            self.waves.push(Wave { boom: *boom, age: 0, left, hits: Vec::new() });
        }
        if !self.waves.is_empty() {
            self.spread(pool, &mut broke);
        }
        for b in &fired {
            world.events.send(Event { kind: blast_event, source: b.entity, target: b.entity, value: b.power, at: b.at });
        }
        self.come_off(world, &broke);
        if !self.waves.is_empty() {
            self.blast_bodies(pool);
            self.waves.iter_mut().for_each(|w| w.age += 1);
            self.waves.retain(|w| !w.left.is_empty());
        }
    }

    /// Lets the shock waves go on: near things break first, until it is enough for one tick.
    fn spread(&mut self, pool: &Pool, broke: &mut Vec<(Entity, Entity, Vec3)>) {
        self.waves.iter_mut().for_each(|w| w.hits.clear());
        // Whatever a wave has got to, by how near it is.
        let mut order: Vec<(f32, u32)> = Vec::new();
        let mut waiting = vec![Vec::new(); self.waves.len()];
        for (index, r) in &self.rubble {
            let bounds = Shape::Box { half: r.pattern.cut.half }.world_bounds(r.place, r.turn);
            let is_loose = !r.is_fixed || !r.pieces.is_empty();
            let mut nearest = f32::MAX;
            for (w, waits) in self.waves.iter().zip(&mut waiting) {
                if w.left.binary_search(index).is_err() {
                    continue;
                }
                // Loose pieces may be anywhere by now.
                let far = if is_loose { 0.0 } else { bounds.closest(w.boom.at).distance(w.boom.at) };
                if far > w.boom.reach() {
                    continue;
                }
                waits.push(*index);
                if far <= (w.age + 1) as f32 * SHOCK {
                    nearest = nearest.min(far);
                }
            }
            if nearest < f32::MAX {
                order.push((nearest, *index));
            }
        }
        self.waves.iter_mut().zip(waiting).for_each(|(w, waits)| w.left = waits);
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut count = 0;
        for some in order.chunks(TOGETHER) {
            let mut some: Vec<u32> = some.iter().map(|o| o.1).collect();
            some.sort_unstable();
            for w in &mut self.waves {
                let (hits, left) = std::mem::take(&mut w.left).into_iter().partition::<Vec<u32>, _>(|i| {
                    some.binary_search(i).is_ok() && self.rubble.get(i).is_some_and(|r| {
                        let bounds = Shape::Box { half: r.pattern.cut.half }.world_bounds(r.place, r.turn);
                        !r.is_fixed || !r.pieces.is_empty() || bounds.closest(w.boom.at).distance(w.boom.at) <= (w.age + 1) as f32 * SHOCK
                    })
                });
                w.left = left;
                w.hits.extend(hits);
                w.hits.sort_unstable();
            }
            count += self.blast_rubble(&some, pool, broke);
            if count >= BREAKS {
                break;
            }
        }
    }

    /// Cracks these things with the waves that hit them. Gives how many bonds broke.
    fn blast_rubble(&mut self, some: &[u32], pool: &Pool, broke: &mut Vec<(Entity, Entity, Vec3)>) -> usize {
        let (phys, slots, waves) = (&self.phys, &self.body_slots, &self.waves);
        let mut all: Vec<(&mut Rubble, Option<(Entity, Vec3)>, usize)> = self.rubble.iter_mut().filter(|(i, _)| some.binary_search(i).is_ok()).map(|(_, r)| (r, None, 0)).collect();
        pool.slices(&mut all, 1, |_, some| {
            for (r, hit, count) in some {
                let near: Vec<&Boom> = waves.iter().filter(|w| w.hits.binary_search(&r.entity.index).is_ok()).map(|w| &w.boom).collect();
                if near.is_empty() || r.health.iter().all(|h| *h <= 0.0) {
                    continue;
                }
                let (holds, costs) = (r.stuff.holds * r.strength, r.stuff.costs * r.strength);
                // Loose pieces break where they lie.
                let mut middles: Vec<Vec3> = r.pattern.cells.iter().map(|c| r.to_world(c.at)).collect();
                if let Some(body) = slots.get(r.entity.index as usize).filter(|s| !r.is_open && s.active).map(|s| s.body_id) {
                    if let (Some(place), Some(turn)) = (phys.position(body), phys.rotation(body)) {
                        middles.iter_mut().zip(&r.pattern.cells).for_each(|(m, c)| *m = place + turn * c.at);
                    }
                }
                for piece in &r.pieces {
                    if let (Some(place), Some(turn)) = (phys.position(piece.body), phys.rotation(piece.body)) {
                        piece.cells.iter().for_each(|c| middles[*c as usize] = place + turn * (r.pattern.cells[*c as usize].at - piece.origin));
                    }
                }
                let mut most = 0.0;
                for (health, b) in r.health.iter_mut().zip(&r.pattern.bonds) {
                    if *health <= 0.0 {
                        continue;
                    }
                    // The nearer side gets the push, and the bond has to pull the other along.
                    let (a, other) = (b.a as usize, b.b as usize);
                    let pushed = if r.pattern.cells[a].face >= r.pattern.cells[other].face { a } else { other };
                    let weighs = (r.pattern.cells[pushed].volume * r.density).max(1e-3);
                    for blast in &near {
                        let distance = middles[a].distance(blast.at).min(middles[other].distance(blast.at));
                        let push = blast.push_at(distance);
                        if push < FAINT {
                            continue;
                        }
                        let given = push * r.pattern.cells[pushed].face;
                        // Torn off at once, or bent until it breaks by the speed that the piece got.
                        let torn = given / (holds * b.area * LASTS);
                        let bent = given * given / (2.0 * weighs * costs * b.area * SHARES);
                        let damage = torn.max(bent);
                        // Small knocks don't add up.
                        if damage > 0.1 {
                            *health = (*health - damage).max(0.0);
                            if damage > most {
                                most = damage;
                                *hit = Some((blast.entity, blast.at));
                            }
                        }
                    }
                    *count += (*health <= 0.0) as usize;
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

    /// Throws whatever is loose. All blasts of a tick together, as each body has to be looked at only once.
    fn blast_bodies(&mut self, pool: &Pool) {
        let waves: Vec<Wave> = self.waves.iter().filter(|w| w.age == 0 || !w.hits.is_empty()).cloned().collect();
        if waves.is_empty() {
            return;
        }
        let fired: Vec<Boom> = waves.iter().map(|w| w.boom).collect();
        let mut filter = QueryFilter::default();
        (filter.include_static, filter.include_kinematic) = (false, false);
        let mut all = Aabb::EMPTY;
        for b in &fired {
            all = all.join(Aabb::around(b.at, Vec3::splat(b.reach())));
        }
        let mut near = Vec::new();
        self.phys.overlap_aabb(&all, &filter, &mut near);
        (filter.include_static, filter.include_dynamic) = (true, false);
        let own: Vec<Option<BodyId>> = fired.iter().map(|f| self.body_of(f.entity)).collect();
        let mut pushed: Vec<(BodyId, Vec3, Vec3)> = near.into_iter().map(|b| (b, Vec3::ZERO, Vec3::ZERO)).collect();
        let (phys, own, filter, waves, owners, fired) = (&self.phys, &own, &filter, &waves, &self.body_to_entity, &fired);
        pool.slices(&mut pushed, 64, |_, some| {
            for (body, impulse, spot) in some {
                let i = body.index as usize;
                let Some(shape) = phys.shape(phys.bodies.shape[i]) else { continue };
                let bounds = shape.world_bounds(phys.bodies.pos(i), phys.bodies.rot(i));
                let (middle, half) = (bounds.center(), bounds.half());
                let small = half.min_element();
                let area = 2.0 * (half.x * half.y + half.y * half.z + half.z * half.x);
                let mass = 1.0 / phys.bodies.inv_mass[i].max(1e-9);
                let owner = owners.get(i).map_or(u32::MAX, |e| if e.is_none() { u32::MAX } else { e.index });
                let gets = |w: &Wave, own: &Option<BodyId>| {
                    let f = &w.boom;
                    let push = f.push_at(middle.distance(f.at) - small);
                    if push < FAINT || Some(*body) == *own || !w.throws(owner) { 0.0 } else { push * area * f.throws / mass }
                };
                // The two that push hardest. For others it doesn't matter much what is in their way.
                let (mut strongest, mut second) = (0.0f32, 0.0f32);
                for (w, own) in waves.iter().zip(own) {
                    let g = gets(w, own);
                    if g > strongest {
                        (strongest, second) = (g, strongest);
                    } else {
                        second = second.max(g);
                    }
                }
                if strongest < 0.3 {
                    continue;
                }
                let mut speed = Vec3::ZERO;
                for ((f, w), own) in fired.iter().zip(waves).zip(own) {
                    let gets = gets(w, own);
                    if gets < 0.05 {
                        continue;
                    }
                    let way = middle - f.at;
                    let distance = way.length();
                    let way = if distance > 1e-3 { way / distance } else { Vec3::Y };
                    // Behind a wall there is only what comes round it. Next to a stronger blast nobody notices.
                    let shade = if gets < second || gets < strongest * 0.25 {
                        0.5
                    } else if distance > 1.0 && phys.is_blocked(&Ray { origin: f.at, direction: way }, distance - small, filter) {
                        0.15
                    } else {
                        1.0
                    };
                    speed += (way + Vec3::Y * 0.25).normalize() * (gets * shade);
                }
                // Nothing leaves faster than the air behind it.
                let most = speed.length();
                if most > 60.0 {
                    speed = speed * (60.0 / most);
                }
                *impulse = speed * mass;
                // Off its middle, so that it tumbles, and always the same way.
                *spot = middle + Vec3::new((i % 7) as f32 - 3.0, (i % 5) as f32 - 2.0, (i % 3) as f32 - 1.0) * (small * 0.12);
            }
        });
        for (body, impulse, spot) in pushed {
            if impulse != Vec3::ZERO {
                self.phys.apply_impulse_at(body, impulse, spot);
            }
        }
        for w in waves.iter().filter(|w| w.age == 0) {
            self.blast_walkers(&w.boom);
        }
    }

    fn blast_walkers(&mut self, blast: &Boom) {
        let at = blast.at;
        let mut filter = QueryFilter::default();
        filter.include_dynamic = false;
        for walker in self.walker_slots.iter_mut().filter(|w| w.active) {
            let way = walker.ctrl.position - at;
            let distance = way.length();
            let push = blast.push_at(distance);
            if push < FAINT * 4.0 {
                continue;
            }
            let shade = if self.phys.raycast(&Ray { origin: at, direction: way / distance.max(1e-3) }, distance, &filter).is_some() { 0.15 } else { 1.0 };
            let speed = (push * 0.7 * blast.throws * shade / 80.0).min(20.0);
            walker.shove += (way / distance.max(1e-3) + Vec3::Y * 0.4).normalize() * speed;
        }
    }

    /// After the bodies have moved: what hit what, and what can no longer stand.
    pub(crate) fn step_rubble(&mut self, world: &mut World, pool: &Pool) {
        if self.rubble.is_empty() {
            return;
        }
        struct Knock {
            index: u32,
            other: BodyId,
            at: Vec3,
            /// Where the other one was going.
            way: Vec3,
            speed: f32,
            energy: f32,
            /// Of what hit it.
            size: f32,
            body: BodyId,
        }
        let mut knocks: Vec<Knock> = Vec::new();
        for e in self.phys.events.iter().filter(|e| e.kind == ContactEventKind::Hit && !e.is_sensor) {
            for (body, other, way) in [(e.a, e.b, -e.normal), (e.b, e.a, e.normal)] {
                let Some(entity) = self.body_to_entity.get(body.index as usize).filter(|e| !e.is_none()) else { continue };
                if !self.rubble.contains_key(&entity.index) {
                    continue;
                }
                let weigh = |b: BodyId| if self.phys.is_valid(b) && self.phys.bodies.is_dynamic(b.index as usize) { 1.0 / self.phys.mass(b).unwrap_or(1.0).max(1e-6) } else { 0.0 };
                let both = weigh(body) + weigh(other);
                if both > 0.0 {
                    let size = self.phys.is_valid(other).then(|| self.phys.shape(self.phys.bodies.shape[other.index as usize])).flatten();
                    let size = size.map_or(0.1, |s| s.local_bounds().half().min_element());
                    knocks.push(Knock { index: entity.index, other, at: e.point, way, speed: e.speed, energy: 0.5 * e.speed * e.speed / both, size, body });
                }
            }
        }
        // The hardest first. More of them than this in one tick can't be told apart anyway.
        knocks.sort_by(|a, b| b.energy.total_cmp(&a.energy).then(a.index.cmp(&b.index)).then(a.body.cmp(&b.body)).then(a.other.cmp(&b.other)));
        knocks.truncate(256);
        let mut broke = Vec::new();
        let mut through: Vec<(BodyId, Vec3, f32)> = Vec::new();
        for k in knocks {
            let Some(r) = self.rubble.get_mut(&k.index) else { continue };
            let (local, cells) = if !r.is_open {
                let (Some(place), Some(turn)) = (self.phys.position(k.body), self.phys.rotation(k.body)) else { continue };
                (turn.conjugate() * (k.at - place), (0..r.stands.len() as u32).collect::<Vec<_>>())
            } else if let Some(piece) = r.pieces.iter().find(|p| p.body == k.body) {
                if piece.cells.len() < 2 {
                    continue;
                }
                let (Some(place), Some(turn)) = (self.phys.position(k.body), self.phys.rotation(k.body)) else { continue };
                (turn.conjugate() * (k.at - place) + piece.origin, piece.cells.clone())
            } else {
                (r.to_local(k.at), (0..r.stands.len() as u32).filter(|c| r.stands[*c as usize]).collect())
            };
            let before = r.health.iter().filter(|h| **h > 0.0).count();
            // Half of it goes into heat, noise and bending.
            let left = r.crack(local, k.energy * 0.5, k.size + r.pattern.cut.size, &cells);
            if r.health.iter().filter(|h| **h > 0.0).count() < before {
                let other = self.body_to_entity.get(k.other.index as usize).copied().unwrap_or(Entity::NONE);
                broke.push((r.entity, other, k.at));
                r.stress.wake();
                // Whoever broke through goes on with what it has left.
                let keeps = (left * 2.0 / k.energy).clamp(0.0, 1.0).sqrt() * 0.8 + 0.1;
                through.push((k.other, k.way, k.speed * keeps));
            }
        }
        self.strain(pool, &mut broke);
        self.come_off(world, &broke);
        for (body, way, speed) in through {
            if self.phys.is_valid(body) && self.phys.bodies.is_dynamic(body.index as usize) {
                let i = body.index as usize;
                let (v, w) = (self.phys.bodies.vel(i), self.phys.bodies.ang_vel(i));
                let missing = speed - v.dot(way);
                if missing > 0.0 {
                    self.phys.set_velocity(body, v + way * missing, w);
                }
            }
        }
    }

    /// Lets each standing thing find out what it can't carry.
    fn strain(&mut self, pool: &Pool, broke: &mut Vec<(Entity, Entity, Vec3)>) {
        let gravity = self.last_gravity;
        let mut busy: Vec<(&mut Rubble, Vec<u32>)> = self.rubble.values_mut().filter(|r| r.is_fixed && !r.stress.is_calm).map(|r| (r, Vec::new())).collect();
        if busy.is_empty() {
            return;
        }
        let bonds: usize = busy.iter().map(|b| b.0.pattern.bonds.len()).sum();
        let rounds = (STRESS_WORK / bonds.max(1)).clamp(4, 48);
        pool.slices(&mut busy, 1, |_, some| {
            for (r, over) in some {
                let down = r.turn.conjugate() * Vec3::new(0.0, -1.0, 0.0);
                let load: Vec<Vec3> = (0..r.stands.len()).map(|c| down * (r.weight(c, gravity) + r.burden[c])).collect();
                let held = r.held();
                let holds = r.stuff.holds * r.strength;
                *over = r.stress.step(&r.pattern, &r.stands, &held, &r.health, &load, holds, rounds);
                over.iter().for_each(|b| r.health[*b as usize] = 0.0);
            }
        });
        for (r, over) in &busy {
            if let Some(first) = over.first() {
                broke.push((r.entity, r.entity, r.to_world(r.pattern.bonds[*first as usize].at)));
            }
        }
    }

    /// Makes bodies of what no longer hangs together, and then of what rested on that.
    fn come_off(&mut self, world: &mut World, broke: &[(Entity, Entity, Vec3)]) {
        if broke.is_empty() {
            return;
        }
        let mut done: Vec<Broke> = Vec::new();
        let mut open: Vec<(u32, Entity, Vec3)> = broke.iter().map(|b| (b.0.index, b.1, b.2)).collect();
        open.sort_by_key(|o| o.0);
        open.dedup_by_key(|o| o.0);
        let mut shifted = false;
        while !open.is_empty() {
            let mut next: Vec<(u32, Entity, Vec3)> = Vec::new();
            for (index, other, at) in open {
                let mut lost = self.regroup(index);
                lost.sort_unstable();
                let Some(r) = self.rubble.get(&index) else { continue };
                if lost.is_empty() {
                    continue;
                }
                let entity = r.entity;
                done.push(Broke { entity, other, at, count: lost.len() });
                for (i, above) in &mut self.rubble {
                    let before = above.links.len();
                    above.links.retain(|l| l.below != entity || lost.binary_search(&l.below_cell).is_err());
                    if above.links.len() < before {
                        above.stress.wake();
                        shifted = true;
                        next.push((*i, entity, at));
                    }
                }
            }
            open = next;
        }
        if shifted {
            self.share_burdens();
        }
        if done.is_empty() {
            return;
        }
        let kind = world.texts.put("shatter");
        for b in done {
            world.events.send(Event { kind, source: b.entity, target: b.other, value: b.count as f32, at: b.at });
            let loose = self.rubble.get(&b.entity.index).map_or(0, |r| r.stands.iter().filter(|s| !**s).count());
            let _ = world.set(b.entity, Breakable::NAME, "loose", &Value::U32(loose as u32));
        }
        // What was written here is no news.
        self.last_breakable_ver = world.table(Breakable::NAME).map_or(0, |t| t.version);
    }

    /// Splits a thing where its bonds are gone. Gives the cells that stood until now.
    fn regroup(&mut self, index: u32) -> Vec<u32> {
        let Some(mut r) = self.rubble.remove(&index) else { return Vec::new() };
        let pattern = r.pattern.clone();
        let mut lost: Vec<u32> = Vec::new();
        let mut is_lost = vec![false; pattern.cells.len()];
        // Bodies to make: the cells, and how the body that they were part of moves around which point.
        let mut new: Vec<(Vec<u32>, Quat, Vec3, Vec3, Vec3, Vec3)> = Vec::new();
        let (mut gone, mut shapes) = (Vec::new(), Vec::new());
        let standing: Vec<u32> = (0..pattern.cells.len() as u32).filter(|c| r.stands[*c as usize]).collect();
        if r.is_fixed {
            let held = r.held();
            for island in pattern.islands(&standing, &r.health) {
                if island.iter().any(|c| held[*c as usize]) {
                    continue;
                }
                lost.extend(&island);
                new.push((island, r.turn, r.place, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO));
            }
        } else if !r.is_open {
            let islands = pattern.islands(&standing, &r.health);
            let body = self.body_of(r.entity).filter(|b| self.phys.is_valid(*b));
            if let (true, Some(body)) = (islands.len() > 1, body) {
                let i = body.index as usize;
                (r.place, r.turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
                lost = standing.clone();
                new.extend(islands.into_iter().map(|c| (c, r.turn, r.place, Vec3::ZERO, self.phys.bodies.vel(i), self.phys.bodies.ang_vel(i))));
            }
        }
        lost.iter().for_each(|c| is_lost[*c as usize] = true);
        if !lost.is_empty() && !r.is_open {
            r.is_open = true;
            if let Some(slot) = self.body_slots.get_mut(r.entity.index as usize) {
                // The slot stays, so that nobody makes a new body.
                gone.push(std::mem::replace(&mut slot.body_id, BodyId::INVALID));
            }
            if r.is_fixed {
                r.posts = vec![(BodyId::INVALID, ShapeId::INVALID); pattern.cells.len()];
                for (c, cell) in pattern.cells.iter().enumerate() {
                    if is_lost[c] {
                        continue;
                    }
                    let shape = self.phys.add_shape(cell.shape.clone());
                    let mut desc = BodyDesc::static_body(shape, r.to_world(cell.at));
                    desc.rotation = r.turn;
                    desc.material.friction = r.stuff.friction;
                    if let Ok(body) = self.phys.add_body(desc) {
                        r.posts[c] = (body, shape);
                        self.own(body, r.entity);
                    }
                }
            }
        }
        for cell in &lost {
            r.stands[*cell as usize] = false;
            if let Some(post) = r.posts.get_mut(*cell as usize) {
                gone.push(std::mem::replace(&mut post.0, BodyId::INVALID));
                shapes.push(std::mem::replace(&mut post.1, ShapeId::INVALID));
            }
        }
        // Loose pieces that broke again.
        let mut kept = Vec::with_capacity(r.pieces.len() + new.len());
        for piece in std::mem::take(&mut r.pieces) {
            let islands = if piece.cells.len() < 2 { Vec::new() } else { pattern.islands(&piece.cells, &r.health) };
            if islands.len() < 2 || !self.phys.is_valid(piece.body) {
                kept.push(piece);
                continue;
            }
            let i = piece.body.index as usize;
            let (place, turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
            let (v, w) = (self.phys.bodies.vel(i), self.phys.bodies.ang_vel(i));
            new.extend(islands.into_iter().map(|c| (c, turn, place, piece.origin, v, w)));
            gone.push(piece.body);
            shapes.push(piece.shape);
        }
        r.pieces = kept;
        self.drop_bodies(&gone);
        shapes.into_iter().for_each(|s| self.phys.remove_shape(s));
        for (cells, turn, place, origin, v, w) in new {
            let volume: f32 = cells.iter().map(|c| pattern.cells[*c as usize].volume).sum();
            let middle = cells.iter().fold(Vec3::ZERO, |s, c| s + pattern.cells[*c as usize].at * pattern.cells[*c as usize].volume) / volume.max(1e-12);
            let shape = match cells.as_slice() {
                [one] => pattern.cells[*one as usize].shape.clone(),
                _ => Shape::Compound(cells.iter().map(|c| {
                    let cell = &pattern.cells[*c as usize];
                    CompoundChild { shape: cell.shape.clone(), offset: cell.at - middle, rotation: Quat::IDENTITY }
                }).collect()),
            };
            let shape = self.phys.add_shape(shape);
            let arm = turn * (middle - origin);
            let mut desc = BodyDesc::dynamic(shape, place + arm);
            desc.rotation = turn;
            desc.linear_velocity = v + w.cross(arm);
            desc.angular_velocity = w;
            desc.mass_override = volume * r.density;
            desc.density = r.density;
            desc.material.friction = r.stuff.friction;
            if let Ok(body) = self.phys.add_body(desc) {
                self.own(body, r.entity);
                r.pieces.push(Piece { body, shape, origin: middle, cells });
            }
        }
        if !lost.is_empty() {
            r.stress.wake();
        }
        self.rubble.insert(index, r);
        lost
    }

    fn own(&mut self, body: BodyId, entity: Entity) {
        let i = body.index as usize;
        if i >= self.body_to_entity.len() {
            self.body_to_entity.resize(i + 1, Entity::NONE);
        }
        self.body_to_entity[i] = entity;
    }
}

/// Whether two things touch, or nearly.
fn touches(a: &Shape, place_a: Vec3, turn_a: Quat, b: &Shape, place_b: Vec3, turn_b: Quat) -> bool {
    let mut out = Vec::new();
    aero_physics::collide::collide_shapes(a, place_a, turn_a, b, place_b, turn_b, 0.05, &mut out);
    out.iter().any(|m| m.count > 0)
}
