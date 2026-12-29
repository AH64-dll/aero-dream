//! `force`: whoever has one rules over what is near. It pulls, holds, throws, freezes, breaks and mends.
use crate::components::Breakable;
use crate::rubble::Rubble;
use crate::Mechanics;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Vec3};
use aero_physics::{BodyId, QueryFilter};
use aero_script::{rows, Component, Force};
use aero_world::{Entity, Event, Value, World};

/// So many walls become one piece again in a tick.
const WHOLE_AT_ONCE: usize = 5;
/// Bodies on their way home touch nothing of the same thing.
pub(crate) const HOMEWARD: u32 = 0x2000_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Does {
    Pull,
    Push,
    Hold,
    Orbit,
    Lift,
    Freeze,
    Weight,
    Wind,
    Break,
    Mend,
}

impl Does {
    fn of(name: &str) -> Option<Does> {
        Some(match name {
            "pull" => Does::Pull,
            "push" => Does::Push,
            "hold" => Does::Hold,
            "orbit" => Does::Orbit,
            "lift" => Does::Lift,
            "freeze" => Does::Freeze,
            "weight" => Does::Weight,
            "wind" => Does::Wind,
            "break" => Does::Break,
            "mend" => Does::Mend,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Acting {
    entity: Entity,
    does: Does,
    at: Vec3,
    /// Of its place, for `way`.
    turn: Quat,
    own: Force,
}

/// All forces that are on, in the order of their entities.
pub(crate) fn acting(world: &World) -> Vec<Acting> {
    if world.table(Force::NAME).map_or(true, |t| t.is_empty()) {
        return Vec::new();
    }
    let (ids, list) = rows::<Force>(world);
    let mut all: Vec<Acting> = ids.iter().zip(list).filter(|(_, f)| f.on != 0 || f.throw != Vec3::ZERO).filter_map(|(i, f)| {
        let place = aero_script::placed(world, *i)?;
        let does = Does::of(world.texts.get(f.does))?;
        place.position.is_finite().then_some(Acting { entity: world.entity(*i)?, does, at: place.position, turn: place.rotation, own: *f })
    }).collect();
    all.sort_by_key(|a| a.entity.index);
    all
}

/// The same number for the same body, between 0 and 1.
fn die(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ k.wrapping_mul(0x85eb_ca6b);
    x = (x ^ x >> 15).wrapping_mul(0x2c1b_3c6d);
    x = (x ^ x >> 12).wrapping_mul(0x297a_2d39);
    ((x ^ x >> 15) & 0xff_ffff) as f32 / 16_777_215.0
}

/// The turn from one to the other, as an axis times its angle.
fn turning(from: Quat, to: Quat) -> Vec3 {
    let q = to * from.conjugate();
    let q = if q.w < 0.0 { Quat { x: -q.x, y: -q.y, z: -q.z, w: -q.w } } else { q };
    let axis = Vec3::new(q.x, q.y, q.z);
    let s = axis.length();
    if s < 1e-5 { axis * 2.0 } else { axis * (2.0 * aero_math::atan2(s, q.w) / s) }
}

impl Acting {
    /// What it adds each second to the speed of a walker, against `gravity` if it carries.
    pub(crate) fn on_walker(&self, who: Entity, at: Vec3, v: Vec3, gravity: f32) -> Vec3 {
        let f = &self.own;
        let way = self.at - at;
        let far = way.length();
        if f.on == 0 || f.walkers == 0 || who == f.spares || who == self.entity || far > f.reach {
            return Vec3::ZERO;
        }
        let to = way / far.max(0.05);
        let up = Vec3::Y * gravity;
        match self.does {
            Does::Pull => to * f.strength * (far * 2.0).min(1.0),
            Does::Push => -to * f.strength * (1.0 - far / f.reach),
            Does::Hold => way * 20.0 - v * 8.0 + up,
            Does::Orbit => (self.swirl(at, who.index, v) - v) * 4.0 + up,
            Does::Lift => up + Vec3::Y * (f.strength * 0.3 - v.y) * 2.0,
            Does::Freeze => v * -12.0 + up,
            Does::Weight => self.turn * f.way + up,
            Does::Wind => {
                let blows = self.turn * f.way - v;
                blows * (blows.length() * 0.005)
            }
            Does::Break | Does::Mend => Vec3::ZERO,
        }
    }

    /// What it rules in this place doesn't hit the one it spares.
    pub(crate) fn shields(&self, who: Entity, at: Vec3) -> bool {
        self.own.on != 0 && self.own.spares == who && (at - self.at).length() <= self.own.reach + 1.0
    }

    /// The speed that a thing should have on its ring around the middle.
    fn swirl(&self, at: Vec3, number: u32, _: Vec3) -> Vec3 {
        let out = at - self.at;
        let flat = Vec3::new(out.x, 0.0, out.z);
        let far = flat.length().max(0.05);
        let ring = self.own.reach * (0.3 + 0.45 * die(number, 1));
        let high = self.own.reach * 0.35 * (die(number, 2) - 0.3);
        let around = Vec3::new(-flat.z, 0.0, flat.x) / far;
        around * self.own.strength + flat / far * ((ring - far) * 3.0).clamp(-15.0, 15.0) + Vec3::Y * ((high - out.y) * 3.0).clamp(-12.0, 12.0)
    }
}

impl Mechanics {
    /// Before bodies move.
    pub(crate) fn step_forces(&mut self, world: &mut World, pool: &Pool, dt: f32, gravity: f32) {
        let all = acting(world);
        for a in &all {
            match a.does {
                Does::Break if a.own.on != 0 => self.shatter_near(world, a),
                Does::Break | Does::Mend => {}
                _ => self.move_near(world, a, pool, dt, gravity),
            }
        }
        self.mend(world, &all, dt, gravity);
    }

    /// The bodies that a force rules, the nearest first.
    fn ruled(&self, a: &Acting) -> Vec<(f32, BodyId)> {
        let f = &a.own;
        let filter = QueryFilter { include_static: false, include_kinematic: false, ..QueryFilter::default() };
        let mut near = Vec::new();
        self.phys.overlap_aabb(&Aabb::around(a.at, Vec3::splat(f.reach)), &filter, &mut near);
        let mut out: Vec<(f32, BodyId)> = near.into_iter().filter_map(|b| {
            let i = b.index as usize;
            let far = (self.phys.bodies.pos(i) - a.at).length_squared();
            let owner = self.body_to_entity.get(i).copied().unwrap_or(Entity::NONE);
            let rubble = self.rubble.get(&owner.index).filter(|r| !owner.is_none() && r.entity == owner);
            let is_piece = rubble.is_some_and(|r| r.is_open);
            let is_free = rubble.is_none_or(|r| r.mend.is_none()) && (owner.is_none() || owner != f.spares && owner != a.entity);
            let fits = f.takes == 0 || is_piece == (f.takes == 1);
            let mass = 1.0 / self.phys.bodies.inv_mass[i].max(1e-9);
            (far <= f.reach * f.reach && is_free && fits && mass <= f.heaviest).then_some((far, b))
        }).collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.index.cmp(&b.1.index)));
        out.truncate(f.most as usize);
        out
    }

    fn move_near(&mut self, world: &mut World, a: &Acting, pool: &Pool, dt: f32, gravity: f32) {
        let ruled = self.ruled(a);
        let f = a.own;
        if f.throw != Vec3::ZERO {
            let (way, speed) = (a.turn * f.throw, f.throw.length());
            for (_, b) in &ruled {
                let (i, k) = (b.index as usize, b.index);
                let off = Vec3::new(die(k, 3) - 0.5, die(k, 4) - 0.5, die(k, 5) - 0.5) * (speed * 0.16);
                self.phys.set_velocity(*b, way + off, self.phys.bodies.ang_vel(i) + off);
            }
            let _ = world.set(a.entity, Force::NAME, "throw", &Value::Vec3(Vec3::ZERO));
            let _ = world.set(a.entity, Force::NAME, "on", &Value::U32(0));
            let _ = world.set(a.entity, Force::NAME, "held", &Value::U32(0));
            let kind = world.texts.put("thrown");
            world.events.send(Event { kind, source: a.entity, target: f.spares, value: ruled.len() as f32, at: a.at });
            return;
        }
        let count = ruled.len();
        // What is held needs room: the more there is, the larger the ball that it makes.
        let ball = 0.45 * aero_math::powf(count as f32, 1.0 / 3.0);
        let mut next = vec![(Vec3::ZERO, Vec3::ZERO); count];
        let phys = &self.phys;
        pool.slices(&mut next, 128, |start, some| {
            for (n, out) in some.iter_mut().enumerate() {
                let n = start + n;
                let b = ruled[n].1;
                let i = b.index as usize;
                let (at, v, w) = (phys.bodies.pos(i), phys.bodies.vel(i), phys.bodies.ang_vel(i));
                let way = a.at - at;
                let far = way.length();
                let to = way / far.max(0.05);
                // What gravity will take in this tick is given back to all that is carried.
                let up = Vec3::Y * (gravity * phys.bodies.gravity_scale[i] * dt);
                let soon = |k: f32| (k * dt).min(1.0);
                *out = match a.does {
                    Does::Pull => (v + to * (f.strength * dt * (far * 2.0).min(1.0)) - v * soon(if far < 1.0 { 4.0 } else { 0.4 }), w),
                    Does::Push => (v - to * (f.strength * dt * (1.0 - far / f.reach)), w),
                    Does::Hold => {
                        let (y, around) = (die(b.index, 1) * 2.0 - 1.0, die(b.index, 2) * aero_math::TAU);
                        let flat = (1.0 - y * y).max(0.0).sqrt();
                        let spot = Vec3::new(flat * aero_math::cos(around), y, flat * aero_math::sin(around)) * (ball * aero_math::powf(die(b.index, 3), 1.0 / 3.0));
                        let want = (way + spot) * 7.0;
                        let most = f.strength * 2.5;
                        let want = if want.length() > most { want.normalize_or(Vec3::ZERO) * most } else { want };
                        (v + (want - v) * soon(12.0) + up, w * (1.0 - soon(1.5)))
                    }
                    Does::Orbit => (v + (a.swirl(at, b.index, v) - v) * soon(5.0) + up, w),
                    Does::Lift => (v + Vec3::Y * ((f.strength * 0.3 * (0.5 + die(b.index, 1)) - v.y) * soon(2.0)) + up, w),
                    Does::Freeze => (v * (1.0 - soon(18.0)) + up, w * (1.0 - soon(18.0))),
                    Does::Weight => (v + a.turn * f.way * dt + up, w),
                    Does::Wind => {
                        let half = phys.shape(phys.bodies.shape[i]).map_or(Vec3::splat(0.2), |s| s.local_bounds().half());
                        let area = 4.0 * half.length_squared() / 3.0;
                        let blows = a.turn * f.way - v;
                        let k = (0.6 * area * phys.bodies.inv_mass[i] * blows.length() * dt).min(0.5);
                        (v + blows * k, w + Vec3::new(blows.z, 0.0, -blows.x) * (k * 0.3))
                    }
                    Does::Break | Does::Mend => (v, w),
                };
            }
        });
        for ((_, b), (v, w)) in ruled.iter().zip(next) {
            let i = b.index as usize;
            // What lies still under a force that does nothing there may go on sleeping.
            if self.phys.bodies.is_asleep(i) && (v - self.phys.bodies.vel(i)).length() < 0.02 {
                continue;
            }
            self.phys.set_velocity(*b, v, w);
        }
        if f.held != count as u32 {
            let _ = world.set(a.entity, Force::NAME, "held", &Value::U32(count as u32));
        }
    }

    /// Breaks what is breakable in reach.
    fn shatter_near(&mut self, world: &mut World, a: &Acting) {
        let (reach, mut broke) = (a.own.reach, Vec::new());
        let bodies = &self.body_slots;
        for (index, r) in &mut self.rubble {
            if r.mend.is_some() || r.entity == a.own.spares {
                continue;
            }
            let (mut place, mut turn) = (r.place, r.turn);
            if !r.is_open && !r.is_fixed {
                let Some(b) = bodies.get(*index as usize).filter(|s| s.active).map(|s| s.body_id).filter(|b| self.phys.is_valid(*b)) else { continue };
                (place, turn) = (self.phys.bodies.pos(b.index as usize), self.phys.bodies.rot(b.index as usize));
            } else if r.world_bounds.closest(a.at).distance(a.at) > reach {
                continue;
            }
            let mut any = false;
            for (bond, health) in r.pattern.bonds.iter().zip(&mut r.health) {
                if *health > 0.0 && (place + turn * bond.at - a.at).length_squared() < reach * reach {
                    (*health, any) = (0.0, true);
                }
            }
            if any {
                for (c, cell) in r.pattern.cells.iter().enumerate() {
                    if (place + turn * cell.at - a.at).length_squared() < reach * reach {
                        r.grounded[c] = false;
                        r.links.retain(|l| l.cell as usize != c);
                    }
                }
                r.stir();
                broke.push((r.entity, a.entity, a.at));
            }
        }
        self.come_off(world, &broke);
        // Pieces that are free fly out, or the wall would only have cracks.
        let out = Acting { own: Force { takes: 1, ..a.own }, ..*a };
        for (_, b) in self.ruled(&out) {
            let i = b.index as usize;
            let (away, v) = ((self.phys.bodies.pos(i) - a.at).normalize_or(Vec3::Y), self.phys.bodies.vel(i));
            let speed = a.own.strength * (0.25 + 0.35 * die(b.index, 7));
            let to = a.turn * a.own.way * (0.6 + 0.6 * die(b.index, 8)) + away * speed;
            if v.length() < to.length() * 0.6 {
                self.phys.set_velocity(b, to, Vec3::new(die(b.index, 3) - 0.5, die(b.index, 4) - 0.5, die(b.index, 5) - 0.5) * 9.0);
            }
        }
    }

    /// Broken things in reach of a force that mends fly together again, and whole ones go back to where they were made.
    fn mend(&mut self, world: &mut World, all: &[Acting], dt: f32, gravity: f32) {
        let menders: Vec<&Acting> = all.iter().filter(|a| a.does == Does::Mend && a.own.on != 0).collect();
        let is_near = |at: Vec3| menders.iter().find(|a| (a.at - at).length() <= a.own.reach);
        let up = Vec3::Y * (gravity * dt);
        let mut whole = Vec::new();
        for (index, r) in &mut self.rubble {
            let mender = menders.iter().find(|a| r.world_bounds.closest(a.at).distance(a.at) <= a.own.reach);
            let is_hurt = r.is_open || r.health.iter().any(|h| *h < 1.0);
            let group = |r: &Rubble, phys: &mut aero_physics::World, group: u32| {
                r.pieces.iter().map(|p| p.body).chain(r.posts.iter().map(|p| p.0)).filter(|b| b.is_valid()).for_each(|b| {
                    if phys.is_valid(b) {
                        phys.bodies_ignore_set(b, group);
                    }
                });
            };
            let Some(mender) = mender.filter(|_| is_hurt) else {
                if r.mend.take().is_some() {
                    // Let go half way: it falls again.
                    group(r, &mut self.phys, 0);
                }
                continue;
            };
            let long = (20.0 / mender.own.strength.max(0.1)).clamp(0.2, 30.0);
            if r.mend.is_none() {
                group(r, &mut self.phys, HOMEWARD);
                r.mend = Some([long, long]);
            }
            let Some([left, whole_time]) = &mut r.mend else { continue };
            *left -= dt;
            let (left, whole_time) = (*left, *whole_time);
            if left <= 0.0 {
                // A whole street in one tick would be felt. The others hold still at home until it is their turn.
                if whole.len() < WHOLE_AT_ONCE {
                    whole.push(*index);
                    continue;
                }
            }
            let half = r.pattern.cut.half.y.max(0.01);
            for p in &r.pieces {
                if !self.phys.is_valid(p.body) {
                    continue;
                }
                let i = p.body.index as usize;
                // From the bottom up, each a bit before the next.
                let high = ((r.turn * p.origin).y / half * 0.5 + 0.5).clamp(0.0, 1.0);
                let after = whole_time * (0.45 - 0.35 * high) * (0.8 + 0.2 * die(p.body.index, 6));
                let home = r.place + r.turn * p.origin;
                let (way, spin) = (home - self.phys.bodies.pos(i), turning(self.phys.bodies.rot(i), r.turn));
                let k = (1.7 / (left - after).max(dt * 2.0)).min(0.6 / dt);
                self.phys.set_velocity(p.body, way * k + up, spin * k);
            }
        }
        for index in whole {
            self.make_whole(world, index);
        }
        if menders.is_empty() {
            return;
        }
        for i in 0..self.body_slots.len() {
            let s = &self.body_slots[i];
            let b = s.body_id;
            if !s.active || !self.phys.is_valid(b) || !self.phys.bodies.is_dynamic(b.index as usize) || self.rubble.get(&(i as u32)).is_some_and(|r| r.is_open) {
                continue;
            }
            let (at, turn) = s.home;
            let Some(mender) = is_near(at).filter(|m| m.own.spares.index != i as u32 || m.own.spares.is_none()) else { continue };
            let j = b.index as usize;
            let (way, spin) = (at - self.phys.bodies.pos(j), turning(self.phys.bodies.rot(j), turn));
            if way.length() < 0.02 && spin.length() < 0.03 {
                continue;
            }
            let k = (mender.own.strength * 0.35).min(0.5 / dt);
            self.phys.set_velocity(b, way * k + up * self.phys.bodies.gravity_scale[j], spin * k);
        }
    }

    /// Takes the pieces away, and gives it one body again.
    fn make_whole(&mut self, world: &mut World, index: u32) {
        let Some(old) = self.rubble.remove(&index) else { return };
        self.clear_rubble(&old);
        if old.is_open {
            if let Some(slot) = self.body_slots.get_mut(index as usize).filter(|s| s.entity_gen == old.entity.generation) {
                slot.active = false;
            }
            self.last_body_ver = u64::MAX;
            self.rubble_ver = self.rubble_ver.wrapping_add(1);
            self.mark_nav_dirty(old.world_bounds);
        }
        // It is cut anew when it has a body, and what stood on it stands there again.
        (self.last_breakable_ver, self.rubble_waits) = (u64::MAX, true);
        self.mended.push(index);
        let _ = world.set(old.entity, Breakable::NAME, "loose", &Value::U32(0));
        let kind = world.texts.put("mended");
        world.events.send(Event { kind, source: old.entity, target: old.entity, value: 1.0, at: old.place });
    }

    /// After `fresh` things were cut: those that stood on a mended one find out again what they stand on.
    pub(crate) fn stand_on_mended(&mut self, fresh: &[u32], pool: &Pool) {
        if self.mended.is_empty() {
            return;
        }
        let done: Vec<Aabb> = self.mended.iter().filter(|i| fresh.contains(i)).filter_map(|i| self.rubble.get(i)).map(|r| r.world_bounds.grow(0.1)).collect();
        self.mended.retain(|i| !fresh.contains(i));
        let above: Vec<u32> = self.rubble.iter()
            .filter(|(i, r)| r.is_fixed && !r.is_open && !fresh.contains(i) && done.iter().any(|b| b.overlaps(&r.world_bounds)))
            .map(|(i, _)| *i).collect();
        self.find_grounds(&above, pool);
    }
}
