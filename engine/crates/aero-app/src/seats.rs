//! Getting on things and off again: chairs, cars, horses. `sits` says who sits where, and this keeps them there.
use crate::agile::{set, CARRIED};
use aero_game::{Around, System};
use aero_math::{sin, smoothstep, Quat, Vec3, PI};
use aero_render::whereabouts;
use aero_script::abi::RayAsk;
use aero_script::{row_of, rows, Animator, Body, Car, Component, Controls, Model, Mover, Place, RagdollRig, Reach, Seat, Sits, Walker};
use aero_world::{Entity, Text, Value, World};

const COMES: u32 = 0;
const GETS_ON: u32 = 1;
const STAYS: u32 = 2;
const GETS_OFF: u32 = 3;
/// The middle of who sits, seen from where they sit: the recorded move sits 0.45 above its soles and 0.4 behind its place.
const SITTING: Vec3 = Vec3::new(0.0, 0.45, -0.4);
/// The same for legs on both sides of something.
const RIDING: Vec3 = Vec3::new(0.0, 0.08, 0.0);
/// The seat of the driver in the ready-made `car`, and its steering wheel.
const IN_CAR: Vec3 = Vec3::new(-0.38, -0.12, 0.2);
const CAR_WHEEL: Vec3 = Vec3::new(-0.38, 0.27, -0.27);
/// How far each hand is from the middle of a steering wheel.
const GRIP: f32 = 0.17;
/// How far a steering wheel leans, from lying flat.
const LEANS: f32 = 1.2;
const FULL_LOCK: f32 = 1.7;

/// A seat as it is now.
#[derive(Clone, Copy)]
pub(crate) struct Ride {
    /// What goes when it is steered. For a chair that is the chair.
    pub thing: Entity,
    pub drives: bool,
    /// By who sits there already.
    pub is_steered: bool,
    pub speed: f32,
    pub is_beast: bool,
    /// It goes somewhere, or can be pushed.
    moves: bool,
    /// Legs on both sides.
    straddles: bool,
    seat: Seat,
    pub point: Vec3,
    pub turn: Quat,
}

impl Ride {
    fn of(world: &World, on: Entity) -> Option<Ride> {
        let seat = *row_of::<Seat>(world, Some(on).filter(|e| world.is_alive(*e))?.index)?;
        let at = whereabouts(world, on)?;
        let goes = |e: Entity| row_of::<Car>(world, e.index).is_some() || row_of::<Walker>(world, e.index).is_some();
        let above = row_of::<Place>(world, on.index)?.parent;
        let thing = if !goes(on) && world.is_alive(above) { above } else { on };
        let car = row_of::<Car>(world, thing.index);
        let is_beast = car.is_none() && row_of::<Walker>(world, thing.index).is_some();
        let is_loose = row_of::<Body>(world, thing.index).is_some_and(|b| b.kind != 0);
        Some(Ride {
            thing, drives: seat.drives != 0 && (car.is_some() || is_beast), is_steered: false, speed: seat.speed, is_beast, moves: car.is_some() || is_beast || is_loose,
            straddles: is_beast || car.is_some_and(|c| c.kind == 1), seat, point: at.position + at.rotation * seat.at, turn: at.rotation,
        })
    }

    /// Where the middle of who sits there is.
    fn place(&self) -> Vec3 {
        self.point + self.turn * if self.straddles { RIDING } else { SITTING }
    }

    pub fn velocity(&self, world: &World) -> Vec3 {
        let body = row_of::<Body>(world, self.thing.index).filter(|b| b.kind == 2).map(|b| b.velocity);
        body.or_else(|| row_of::<Walker>(world, self.thing.index).map(|w| w.velocity)).unwrap_or(Vec3::ZERO)
    }

    /// Beside it, where there is room and ground.
    fn beside(&self, around: &Around, half: f32) -> Vec3 {
        if !self.moves {
            // It only gets up.
            return self.place();
        }
        let level = Quat::from_axis_angle(Vec3::Y, crate::mover::yaw(self.turn));
        let from = self.point + Vec3::Y * 0.35;
        for way in [-Vec3::X, Vec3::X, Vec3::Z, -Vec3::Z] {
            let out = level * way;
            // From outside back to it: that is how wide it is.
            let back = around.ray(&RayAsk { from: self.point + out * 6.0, direction: -out, reach: 6.0, ignore: Entity::NONE });
            let wide = back.filter(|h| h.entity == self.thing).map_or(if way.x == 0.0 { 1.2 } else { 0.6 }, |h| 6.0 - h.distance) + 0.5;
            if around.ray(&RayAsk { from, direction: out, reach: wide + 0.35, ignore: self.thing }).is_some() {
                continue;
            }
            let ground = around.ray(&RayAsk { from: from + out * wide, direction: -Vec3::Y, reach: 3.0, ignore: self.thing });
            if let Some(ground) = ground.filter(|h| h.normal.y > 0.6) {
                return ground.point + Vec3::Y * (half + 0.02);
            }
        }
        self.point + Vec3::Y * (half + 0.6)
    }
}

/// What somebody sits on now, or is just getting on.
pub(crate) fn ride(world: &World, e: Entity) -> Option<Ride> {
    let sits = row_of::<Sits>(world, e.index).filter(|s| s.state != GETS_OFF)?;
    let ride = Ride::of(world, sits.on)?;
    Some(Ride { is_steered: ride.drives && sits.state == STAYS, ..ride })
}

/// Where one sits on something that doesn't say it.
fn find_place(world: &World, around: &Around, on: Entity) -> Vec3 {
    if row_of::<Car>(world, on.index).is_some_and(|c| c.kind == 0) {
        return IN_CAR;
    }
    if let Some(w) = row_of::<Walker>(world, on.index) {
        return Vec3::new(0.0, w.height * 0.38, w.height * 0.06);
    }
    let Some(at) = whereabouts(world, on) else { return Vec3::ZERO };
    let ask = RayAsk { from: at.position + Vec3::Y * 3.0, direction: -Vec3::Y, reach: 6.0, ignore: Entity::NONE };
    let top = around.ray(&ask).filter(|h| h.entity == on).map_or(at.position, |h| h.point);
    at.rotation.conjugate() * (top - at.position)
}

fn is_limp(world: &World, e: Entity) -> bool {
    row_of::<RagdollRig>(world, e.index).is_some_and(|r| r.active != 0 || r.spawned != 0)
}

fn give(world: &mut World, e: Entity, component: &str) -> bool {
    world.table_number(component).is_ok_and(|table| world.add(e, table).is_ok())
}

fn take(world: &mut World, e: Entity, component: &str) {
    if let Ok(table) = world.table_number(component) {
        world.remove(e, table);
    }
}

fn act(world: &mut World, e: Entity, clip: &str, at_once: bool) {
    if row_of::<Animator>(world, e.index).is_none() && (clip.is_empty() || !give(world, e, Animator::NAME)) {
        return;
    }
    let clip = world.texts.put(clip);
    set(world, e, Animator::NAME, "clip", Value::Text(clip));
    if at_once {
        for (field, value) in [("active", clip), ("previous", Text(0))] {
            set(world, e, Animator::NAME, field, Value::Text(value));
        }
        set(world, e, Animator::NAME, "time", Value::F32(0.0));
    }
}

/// Before anything moves: whoever presses `use` gets on or off.
pub(crate) struct Board;

impl System for Board {
    fn name(&self) -> &'static str {
        "seats"
    }

    fn step(&mut self, world: &mut World, _: &Around) {
        if rows::<Seat>(world).0.is_empty() {
            return;
        }
        let (ids, all) = rows::<Controls>(world);
        let asks: Vec<Entity> = ids.iter().zip(all).filter(|(_, c)| c.presses(Controls::USE)).filter_map(|(i, _)| world.entity(*i)).collect();
        for e in asks {
            let (Some(walker), Some(place)) = (row_of::<Walker>(world, e.index), row_of::<Place>(world, e.index)) else { continue };
            if let Some(sits) = row_of::<Sits>(world, e.index) {
                if sits.state == STAYS {
                    set(world, e, Sits::NAME, "on", Value::Entity(Entity::NONE));
                }
                continue;
            }
            if walker.flying != 0 || is_limp(world, e) {
                continue;
            }
            let taken: Vec<Entity> = rows::<Sits>(world).1.iter().map(|s| s.on).collect();
            let at = place.position;
            let free = rows::<Seat>(world).0.iter().filter_map(|i| world.entity(*i)).filter(|s| *s != e && !taken.contains(s));
            let near = free.filter_map(|s| {
                let ride = Ride::of(world, s).filter(|r| r.thing != e)?;
                let far = (ride.point - at).length();
                (far < ride.seat.near).then_some((s, far))
            });
            let Some((on, _)) = near.min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            if give(world, e, Sits::NAME) {
                set(world, e, Sits::NAME, "on", Value::Entity(on));
            }
        }
    }
}

/// After everything has moved: whoever sits goes with it.
#[derive(Default)]
pub(crate) struct Carry {
    /// Who sits, and on what, for when somebody takes the component or the seat away.
    who: Vec<(Entity, Entity)>,
}

impl Carry {
    fn step_one(&mut self, world: &mut World, around: &Around, e: Entity, sits: Sits) -> Option<()> {
        let (place, walker) = (*row_of::<Place>(world, e.index)?, *row_of::<Walker>(world, e.index)?);
        let half = walker.height * 0.5;
        if is_limp(world, e) {
            self.let_go(world, e);
            return None;
        }
        let ride = Ride::of(world, sits.on);
        let mut now = sits;
        now.time += around.dt;
        match (sits.state, ride) {
            (COMES, Some(mut ride)) => {
                if ride.seat.at == Vec3::ZERO {
                    let at = find_place(world, around, sits.on);
                    set(world, sits.on, Seat::NAME, "at", Value::Vec3(at));
                    let looks = row_of::<Model>(world, sits.on.index).map_or("", |m| world.texts.get(m.shape));
                    if at == IN_CAR && ride.seat.wheel == Vec3::ZERO && matches!(looks, "car" | "ready car") {
                        set(world, sits.on, Seat::NAME, "wheel", Value::Vec3(CAR_WHEEL));
                    }
                    ride = Ride::of(world, sits.on)?;
                }
                let far = (ride.place() - place.position).length();
                now = Sits { state: GETS_ON, time: 0.0, long: (far / 2.6).clamp(0.25, 0.9), from: place.position, turned: place.rotation, ..sits };
                set(world, e, Walker::NAME, "flying", Value::U32(CARRIED));
                set(world, e, Walker::NAME, "jump", Value::F32(0.0));
                self.who.push((e, ride.thing));
                if ride.moves {
                    let pose = world.texts.get(ride.seat.pose).to_string();
                    act(world, e, if !pose.is_empty() { &pose } else if ride.straddles { "ride" } else { "sit" }, true);
                }
                if ride.seat.wheel != Vec3::ZERO && row_of::<Reach>(world, e.index).is_none() {
                    give(world, e, Reach::NAME);
                }
                if let Some(mut m) = row_of::<Mover>(world, e.index).copied() {
                    (m.kept.y, m.kept.z) = (crate::mover::yaw(ride.turn), 1.0);
                    set(world, e, Mover::NAME, "kept", Value::Vec3(m.kept));
                }
            }
            (GETS_ON, Some(ride)) => {
                let part = smoothstep(0.0, 1.0, now.time / now.long.max(0.01));
                let hop = if ride.straddles { 0.35 * sin(part * PI) } else { 0.0 };
                self.put(world, e, sits.from.lerp(ride.place(), part) + Vec3::Y * hop, sits.turned.slerp(ride.turn, part));
                if now.time >= now.long {
                    (now.state, now.time) = (STAYS, 0.0);
                    if !ride.moves {
                        let pose = world.texts.get(ride.seat.pose).to_string();
                        act(world, e, if pose.is_empty() { "sit" } else { &pose }, false);
                    }
                }
                self.hold(world, e, &ride, sits.on);
            }
            (STAYS, Some(ride)) => {
                now.time = sits.time;
                self.put(world, e, ride.place(), ride.turn);
                self.hold(world, e, &ride, sits.on);
            }
            (GETS_OFF, _) => {
                let part = smoothstep(0.0, 1.0, now.time / now.long.max(0.01));
                let level = Quat::from_axis_angle(Vec3::Y, crate::mover::yaw(sits.turned));
                self.put(world, e, sits.from.lerp(sits.to, part), sits.turned.slerp(level, part));
                if now.time >= now.long {
                    self.let_go(world, e);
                    return Some(());
                }
            }
            (COMES, None) => {
                take(world, e, Sits::NAME);
                return Some(());
            }
            // It gets up, or what it sat on is gone.
            (_, None) => {
                let was = self.who.iter().find(|w| w.0 == e).map(|w| w.1);
                let ride = was.and_then(|on| seat_of(world, on));
                let to = ride.map_or(place.position + Vec3::Y * 0.4, |r| r.beside(around, half));
                let far = (to - place.position).length();
                // Out of a chair it is the recording that takes its time.
                let is_chair = ride.is_some_and(|r| !r.moves);
                now = Sits { state: GETS_OFF, time: 0.0, long: if is_chair { 0.8 } else { (far / 3.0).clamp(0.2, 0.7) }, from: place.position, turned: place.rotation, to, ..sits };
                act(world, e, "", !is_chair);
                if let Some(ride) = ride.filter(|r| r.drives) {
                    stop(world, ride.thing);
                }
                if row_of::<Reach>(world, e.index).is_some_and(|r| r.left == r.right && was == Some(r.left)) {
                    take(world, e, Reach::NAME);
                }
                if let Some(mut m) = row_of::<Mover>(world, e.index).copied() {
                    (m.kept.y, m.kept.z) = (0.0, 1.0);
                    set(world, e, Mover::NAME, "kept", Value::Vec3(m.kept));
                }
            }
            _ => {}
        }
        for (field, value, is_new) in [
            ("state", Value::U32(now.state), now.state != sits.state), ("time", Value::F32(now.time), now.time != sits.time),
            ("long", Value::F32(now.long), now.long != sits.long), ("from", Value::Vec3(now.from), now.from != sits.from),
            ("turned", Value::Quat(now.turned), now.turned != sits.turned), ("to", Value::Vec3(now.to), now.to != sits.to),
        ] {
            if is_new {
                set(world, e, Sits::NAME, field, value);
            }
        }
        Some(())
    }

    fn put(&self, world: &mut World, e: Entity, at: Vec3, turn: Quat) {
        let Some(old) = row_of::<Place>(world, e.index).copied() else { return };
        if old.position != at {
            set(world, e, Place::NAME, "position", Value::Vec3(at));
        }
        if old.rotation != turn {
            set(world, e, Place::NAME, "rotation", Value::Quat(turn));
        }
    }

    fn hold(&self, world: &mut World, e: Entity, ride: &Ride, on: Entity) {
        if ride.seat.wheel == Vec3::ZERO {
            return;
        }
        let (Some(old), Some(at)) = (row_of::<Reach>(world, e.index).copied(), whereabouts(world, on)) else { return };
        if !old.left.is_none() && old.left != on {
            return;
        }
        let turned = row_of::<Car>(world, ride.thing.index).map_or(0.0, |c| c.steer * FULL_LOCK);
        // The wheel leans to who holds it: the palms lie on it from behind, and it turns in its own plane.
        let lean = Quat::from_axis_angle(Vec3::X, LEANS);
        let own = |side: f32| {
            let v = ride.seat.wheel + lean * (Quat::from_axis_angle(Vec3::Y, -turned) * (Vec3::X * (side * GRIP)) + Vec3::Y * 0.012);
            Vec3::new(v.x / at.scale.x, v.y / at.scale.y, v.z / at.scale.z)
        };
        let palm = lean * -Vec3::Y;
        for (field, value, is_new) in [
            ("left", Value::Entity(on), old.left != on), ("right", Value::Entity(on), old.right != on),
            ("left_at", Value::Vec3(own(-1.0)), old.left_at != own(-1.0)), ("right_at", Value::Vec3(own(1.0)), old.right_at != own(1.0)),
            ("palm", Value::Vec3(palm), old.palm != palm), ("closed", Value::F32(0.8), old.closed != 0.8),
        ] {
            if is_new {
                set(world, e, Reach::NAME, field, value);
            }
        }
    }

    /// It walks by itself again.
    fn let_go(&mut self, world: &mut World, e: Entity) {
        let was = self.who.iter().position(|w| w.0 == e).map(|i| self.who.remove(i).1);
        if !world.is_alive(e) {
            return;
        }
        if let Some(ride) = was.and_then(|on| seat_of(world, on)) {
            let velocity = ride.velocity(world);
            set(world, e, Walker::NAME, "velocity", Value::Vec3(velocity));
        }
        if row_of::<Walker>(world, e.index).is_some_and(|w| w.flying == CARRIED) {
            set(world, e, Walker::NAME, "flying", Value::U32(0));
        }
        take(world, e, Sits::NAME);
    }
}

/// A seat of something, to get off it.
fn seat_of(world: &World, thing: Entity) -> Option<Ride> {
    Ride::of(world, thing).or_else(|| {
        let own = rows::<Seat>(world).0.iter().filter_map(|i| world.entity(*i)).find(|s| row_of::<Place>(world, s.index).is_some_and(|p| p.parent == thing))?;
        Ride::of(world, own)
    })
}

/// Nobody steers it any more.
fn stop(world: &mut World, thing: Entity) {
    if row_of::<Car>(world, thing.index).is_some() {
        for field in ["throttle", "steer", "pitch"] {
            set(world, thing, Car::NAME, field, Value::F32(0.0));
        }
        set(world, thing, Car::NAME, "handbrake", Value::U32(1));
    } else {
        set(world, thing, Walker::NAME, "wish", Value::Vec3(Vec3::ZERO));
    }
}

impl System for Carry {
    fn name(&self) -> &'static str {
        "seated"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let (ids, all) = rows::<Sits>(world);
        if ids.is_empty() && self.who.is_empty() {
            return;
        }
        let all: Vec<(Entity, Sits)> = ids.iter().zip(all).filter_map(|(i, s)| Some((world.entity(*i)?, *s))).collect();
        let gone: Vec<Entity> = self.who.iter().map(|w| w.0).filter(|w| !all.iter().any(|a| a.0 == *w)).collect();
        for e in gone {
            if world.is_alive(e) {
                act(world, e, "", false);
            }
            self.let_go(world, e);
        }
        for (e, sits) in all {
            self.step_one(world, around, e, sits);
        }
    }

    fn save(&self) -> Vec<u8> {
        self.who.iter().flat_map(|(a, b)| [a.index, a.generation, b.index, b.generation]).flat_map(u32::to_le_bytes).collect()
    }

    fn load(&mut self, _: &World, bytes: &[u8]) -> aero_game::Result<()> {
        let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let entity = |b: &[u8]| Entity { index: word(b), generation: word(&b[4..]) };
        self.who = bytes.chunks_exact(16).map(|b| (entity(b), entity(&b[8..]))).collect();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;

    #[test]
    fn gets_on_goes_along_and_gets_off() {
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        let mut add = |parts: &[&str], at: Vec3| {
            let e = world.spawn(None);
            for part in parts {
                let table = world.table_number(part).unwrap();
                world.add(e, table).unwrap();
            }
            world.set(e, "place", "position", &Value::Vec3(at)).unwrap();
            e
        };
        let me = add(&["place", "walker", "controls"], Vec3::new(-1.5, 0.9, 0.0));
        let car = add(&["place", "body", "car", "seat"], Vec3::Y);
        world.set(car, "body", "kind", &Value::U32(2)).unwrap();
        let pool = Pool::new(1);
        let mut carry = Carry::default();
        let mut run = |world: &mut World, presses: bool, ticks: usize| {
            for i in 0..ticks {
                world.set(me, "controls", "pressed", &Value::U32(if presses && i == 0 { Controls::USE } else { 0 })).unwrap();
                Board.step(world, &Around::alone(&pool, 1.0 / 60.0));
                // Somebody saves and loads in every tick.
                let kept = carry.save();
                carry = Carry::default();
                carry.load(world, &kept).unwrap();
                carry.step(world, &Around::alone(&pool, 1.0 / 60.0));
            }
        };
        let flying = |world: &World| row_of::<Walker>(world, me.index).unwrap().flying;
        run(&mut world, true, 70);
        assert!(ride(&world, me).unwrap().is_steered && flying(&world) == CARRIED);
        world.set(car, "place", "position", &Value::Vec3(Vec3::new(20.0, 1.0, 0.0))).unwrap();
        run(&mut world, false, 1);
        assert!((row_of::<Place>(&world, me.index).unwrap().position.x - 20.0).abs() < 1.0);
        run(&mut world, true, 70);
        assert!(row_of::<Sits>(&world, me.index).is_none() && flying(&world) == 0);
        assert_eq!(row_of::<Car>(&world, car.index).unwrap().handbrake, 1);
        // What is gone carries nobody.
        for gone in ["sits", "seat"] {
            run(&mut world, true, 70);
            assert_eq!(flying(&world), CARRIED);
            let table = world.table_number(gone).unwrap();
            world.remove(if gone == "sits" { me } else { car }, table);
            run(&mut world, false, 70);
            assert!(row_of::<Sits>(&world, me.index).is_none() && flying(&world) == 0, "{gone}");
        }
    }
}
