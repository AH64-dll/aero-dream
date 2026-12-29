//! `mover`: a player that walks, jumps, drives and looks around without a line of script.
use aero_game::{Around, System};
use aero_math::{Quat, Vec3};
use aero_script::abi::RayAsk;
use aero_script::{row_of, rows, Body, Camera, Car, Component, Controls, Mover, Place, Walker};
use aero_world::{Entity, Value, World};

/// How soon it has the speed that is asked for, on the ground and in the air.
const GRIP: [f32; 2] = [14.0, 3.0];
/// A jump still counts so many seconds after an edge, and so many before the ground.
const LATE: f32 = 0.1;
const EARLY: f32 = 0.12;
const EYES: u32 = 0;
const BEHIND: u32 = 1;
const SIDE: u32 = 2;

/// Turns controls into a wish, before anything moves.
pub(crate) struct Steer;
/// Puts the camera where it belongs, after everything has moved.
pub(crate) struct Follow;

fn players(world: &World) -> Vec<(Entity, Mover)> {
    let (ids, movers) = rows::<Mover>(world);
    ids.iter().zip(movers).filter_map(|(i, m)| Some((world.entity(*i)?, *m))).collect()
}

fn set(world: &mut World, e: Entity, component: &str, field: &str, value: Value) {
    // It fails only if a script took the component away in the meantime.
    let _ = world.set(e, component, field, &value);
}

/// The shorter way around from one angle to another.
fn towards(from: f32, to: f32, part: f32) -> f32 {
    let way = (to - from + aero_math::PI).rem_euclid(aero_math::TAU) - aero_math::PI;
    from + way * part
}

pub(crate) fn yaw(q: Quat) -> f32 {
    let ahead = q * -Vec3::Z;
    aero_math::atan2(-ahead.x, -ahead.z)
}

/// What its camera takes for the place of the body, which follows a bit later, and how it dips: for eyes X is how high they
/// are above theirs on stairs, for a camera behind it X belongs to that. Y is how deep it goes after a fall, Z how it leans.
fn give_way(m: &Mover, walker: &Walker, at: Vec3, dt: f32) -> (Vec3, Vec3, f32) {
    if m.feel <= 0.0 || m.seen == Vec3::ZERO || (m.seen - at).length() > 2.5 + m.feel {
        return (at, Vec3::new(if m.view == EYES { 0.0 } else { m.dip.x }, 0.0, 0.0), 0.0);
    }
    let soon = |rate: f32| 1.0 - aero_math::exp(-rate * dt / m.feel);
    let off = at - m.seen;
    // In the air the camera goes with the body, or one would not see where it lands.
    let mut seen = m.seen + Vec3::new(off.x * soon(9.0), off.y * soon(if walker.grounded == 1 { 11.0 } else { 26.0 }), off.z * soon(9.0));
    if (seen - at).length() < 0.002 {
        seen = at;
    }
    // This is the tick in which it landed, after so many seconds in the air.
    let mut dipping = m.dipping - if walker.grounded == 1 && m.kept.y > 0.25 { m.feel * m.kept.y * 3.5 } else { 0.0 };
    dipping = (dipping - m.dip.y * (196.0 * dt)) * aero_math::exp(-20.0 * dt);
    let mut deep = m.dip.y + dipping * dt;
    let ahead = Quat::from_axis_angle(Vec3::Y, m.turn) * Vec3::X;
    let mut lean = m.dip.z + (walker.velocity.dot(ahead) * -0.004 * m.feel - m.dip.z) * soon(8.0);
    if deep.abs() < 1e-3 && dipping.abs() < 0.02 {
        (deep, dipping) = (0.0, 0.0);
    }
    if lean.abs() < 1e-4 {
        lean = 0.0;
    }
    (seen, Vec3::new(if m.view == EYES { seen.y - at.y } else { m.dip.x }, deep, lean), dipping)
}

/// What somebody who is steered wants in a tick.
pub(crate) struct Steps {
    pub wish: Vec3,
    pub jump: Option<f32>,
    pub facing: Option<Quat>,
}

pub(crate) fn steer(m: &mut Mover, controls: &Controls, walker: &Walker, rotation: Quat, is_flat: bool, dt: f32) -> Steps {
    if m.kept.x == 0.0 {
        (m.kept, m.turn) = (Vec3::ONE, m.turn + yaw(rotation));
    }
    m.kept.y = if walker.grounded == 1 || walker.flying == crate::agile::CARRIED { 0.0 } else { m.kept.y + dt };
    m.kept.z = if controls.presses(Controls::JUMP) { 0.0 } else { m.kept.z + dt };
    if m.view == EYES || m.view == BEHIND {
        m.turn = (m.turn - controls.look.x).rem_euclid(aero_math::TAU);
        m.tilt = (m.tilt + controls.look.y).clamp(-1.45, 1.45);
    }
    let speed = m.speed * if controls.holds(Controls::SPRINT) { m.sprint } else { 1.0 };
    let walk = controls.walk;
    let wish = match m.view {
        EYES | BEHIND => {
            // Who swims dives where it looks, and comes up again with the key to jump.
            let down = if walker.swims() && (m.tilt < -0.35 || walker.depth > walker.height * 1.1) { m.tilt } else { 0.0 };
            let up = if walker.swims() && controls.holds(Controls::JUMP) { Vec3::Y * 0.6 } else { Vec3::ZERO };
            Quat::from_axis_angle(Vec3::Y, m.turn) * (Quat::from_axis_angle(Vec3::X, down) * Vec3::new(walk.x, 0.0, -walk.y)) + up
        }
        SIDE => Vec3::X * walk.x,
        _ if is_flat => Vec3::new(walk.x, walk.y, 0.0),
        _ => Vec3::new(walk.x, 0.0, -walk.y),
    } * speed;
    let part = (GRIP[(walker.grounded == 0) as usize] * dt).min(1.0);
    // Vertical speed belongs to whoever flies.
    let mut now = walker.wish + (wish - walker.wish) * part;
    if (now - wish).length() < 0.01 {
        now = wish;
    }
    let jumps = m.jump > 0.0 && m.kept.z < EARLY && m.kept.y < LATE;
    if jumps {
        (m.kept.y, m.kept.z) = (1.0, 1.0);
    }
    // Until it matters again, so that a player who stands still changes nothing.
    m.kept.z = m.kept.z.min(1.0);
    m.kept.y = m.kept.y.min(1.0);
    let facing = match m.view {
        EYES => Some(Quat::from_axis_angle(Vec3::Y, m.turn)),
        _ if wish.x.hypot(wish.z) < 0.1 || is_flat => None,
        _ => {
            let to = aero_math::atan2(-wish.x, -wish.z);
            Some(Quat::from_axis_angle(Vec3::Y, towards(yaw(rotation), to, (12.0 * dt).min(1.0))))
        }
    };
    Steps { wish: now, jump: jumps.then_some(m.jump), facing }
}

const PLANE: u32 = 4;
/// How a camera behind a car looks down on it.
const DOWN: f32 = -0.2;

/// What the controls do to a car. Its camera turns with it by itself, but for a second after somebody has looked around.
fn drive(m: &mut Mover, controls: &Controls, car: &mut Car, rotation: Quat, speed: f32, dt: f32) {
    let heading = yaw(rotation);
    let rest = if m.view == BEHIND { DOWN } else { 0.0 };
    if m.kept.x == 0.0 {
        (m.kept, m.turn, m.tilt) = (Vec3::new(1.0, heading, 1.0), m.turn + heading, if m.tilt == 0.0 { rest } else { m.tilt });
    }
    if m.view == EYES {
        // The head is in the car.
        m.turn = towards(m.turn, m.turn + towards(0.0, heading - m.kept.y, 1.0), 1.0);
    }
    m.kept.y = heading;
    let looks = controls.look.x != 0.0 || controls.look.y != 0.0;
    m.kept.z = if looks { 0.0 } else { (m.kept.z + dt).min(1.0) };
    m.turn -= controls.look.x;
    m.tilt = (m.tilt + controls.look.y).clamp(-1.3, 1.0);
    if m.kept.z >= 1.0 && speed.abs() > 1.0 {
        let part = 1.0 - aero_math::exp(-3.5 * dt);
        m.turn = towards(m.turn, heading, part);
        m.tilt += (rest - m.tilt) * part;
    }
    m.turn = (m.turn + aero_math::PI).rem_euclid(aero_math::TAU) - aero_math::PI;
    // A key is all or nothing, a wheel in somebody's hands isn't.
    let quick = if controls.walk.x == 0.0 { 6.0 } else { 3.5 } * dt;
    car.steer += (controls.walk.x - car.steer).clamp(-quick, quick);
    if car.kind == PLANE {
        let more = controls.holds(Controls::SPRINT) as i32 - controls.holds(Controls::CROUCH) as i32;
        car.throttle = (car.throttle + more as f32 * 0.5 * dt).clamp(0.0, 1.0);
        car.pitch = -controls.walk.y;
    } else {
        car.throttle = controls.walk.y;
    }
    car.handbrake = controls.holds(Controls::JUMP) as u32;
}

/// `e` is the car itself, `who` has the controls.
fn step_car(world: &mut World, e: Entity, who: Entity, m: &mut Mover, dt: f32) -> Option<()> {
    let (controls, mut car) = (*row_of::<Controls>(world, who.index)?, *row_of::<Car>(world, e.index)?);
    let (rotation, was) = (row_of::<Place>(world, e.index)?.rotation, car);
    let speed = row_of::<Body>(world, e.index).map_or(0.0, |b| b.velocity.dot(rotation * -Vec3::Z));
    drive(m, &controls, &mut car, rotation, speed, dt);
    for (field, value, old) in [("throttle", car.throttle, was.throttle), ("steer", car.steer, was.steer), ("pitch", car.pitch, was.pitch)] {
        if value != old {
            set(world, e, Car::NAME, field, Value::F32(value));
        }
    }
    if car.handbrake != was.handbrake {
        set(world, e, Car::NAME, "handbrake", Value::U32(car.handbrake));
    }
    Some(())
}

/// What the controls do to a horse: it goes where its rider wants to, but it has to turn first.
fn step_beast(world: &mut World, beast: Entity, who: Entity, m: &mut Mover, speed: f32, dt: f32) -> Option<()> {
    let (controls, walker) = (*row_of::<Controls>(world, who.index)?, *row_of::<Walker>(world, beast.index)?);
    let place = *row_of::<Place>(world, beast.index)?;
    if m.view == EYES || m.view == BEHIND {
        m.turn = (m.turn - controls.look.x).rem_euclid(aero_math::TAU);
        m.tilt = (m.tilt + controls.look.y).clamp(-1.45, 1.45);
    }
    let walk = match m.view {
        SIDE => Vec3::X * controls.walk.x,
        view => Quat::from_axis_angle(Vec3::Y, if view <= BEHIND { m.turn } else { 0.0 }) * Vec3::new(controls.walk.x, 0.0, -controls.walk.y),
    };
    let heading = yaw(place.rotation);
    let mut fast = 0.0;
    if walk.length() > 0.1 {
        let to = aero_math::atan2(-walk.x, -walk.z);
        let off = towards(0.0, to - heading, 1.0);
        // The faster it goes, the wider are its curves.
        let quick = 2.8 / (1.0 + walker.velocity.length() * 0.09) * dt;
        let turned = heading + off.clamp(-quick, quick);
        if off.abs() > 1e-4 {
            set(world, beast, Place::NAME, "rotation", Value::Quat(Quat::from_axis_angle(Vec3::Y, turned)));
        }
        fast = speed * walk.length().min(1.0) * if controls.holds(Controls::SPRINT) { m.sprint } else { 1.0 } * aero_math::cos(off).max(0.12);
    }
    let now = walker.wish.dot(place.rotation * -Vec3::Z).max(0.0);
    let goes = now + (fast - now).clamp(-9.0 * dt, 5.0 * dt);
    let wish = Quat::from_axis_angle(Vec3::Y, yaw(row_of::<Place>(world, beast.index)?.rotation)) * -Vec3::Z * goes;
    if wish != walker.wish {
        set(world, beast, Walker::NAME, "wish", Value::Vec3(wish));
    }
    if m.jump > 0.0 && controls.presses(Controls::JUMP) && walker.grounded == 1 {
        set(world, beast, Walker::NAME, "jump", Value::F32(m.jump));
    }
    Some(())
}

/// Who sits steers what it sits on, or only looks around.
fn step_ride(world: &mut World, e: Entity, m: &mut Mover, dt: f32) -> Option<()> {
    let ride = crate::seats::ride(world, e)?;
    if ride.is_steered && ride.is_beast {
        step_beast(world, ride.thing, e, m, ride.speed, dt)?;
    } else if ride.is_steered {
        step_car(world, ride.thing, e, m, dt)?;
    } else {
        let controls = *row_of::<Controls>(world, e.index)?;
        let speed = ride.velocity(world).length();
        drive(m, &controls, &mut Car::start(), ride.turn, speed, dt);
    }
    if row_of::<Walker>(world, e.index).is_some_and(|w| w.wish != Vec3::ZERO) {
        set(world, e, Walker::NAME, "wish", Value::Vec3(Vec3::ZERO));
    }
    Some(())
}

/// Writes down what `mover` keeps, if that changed.
fn keep(world: &mut World, e: Entity, m: &Mover) {
    let Some(old) = row_of::<Mover>(world, e.index).filter(|o| *o != m).copied() else { return };
    for (field, value, was) in [("turn", m.turn, old.turn), ("tilt", m.tilt, old.tilt)] {
        if value != was {
            set(world, e, Mover::NAME, field, Value::F32(value));
        }
    }
    set(world, e, Mover::NAME, "kept", Value::Vec3(m.kept));
}

impl System for Steer {
    fn name(&self) -> &'static str {
        "mover"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let all = players(world);
        if all.is_empty() {
            return;
        }
        let is_flat = aero_mech2d::is_flat_world(world);
        for (e, mut m) in all {
            if step_car(world, e, e, &mut m, around.dt).is_some() || step_ride(world, e, &mut m, around.dt).is_some() {
                keep(world, e, &m);
                continue;
            }
            let (Some(controls), Some(walker), Some(place)) =
                (row_of::<Controls>(world, e.index).copied(), row_of::<Walker>(world, e.index).copied(), row_of::<Place>(world, e.index).copied())
            else {
                continue;
            };
            let Steps { wish, jump, facing } = steer(&mut m, &controls, &walker, place.rotation, is_flat, around.dt);
            set(world, e, Walker::NAME, "wish", Value::Vec3(wish));
            if let Some(jump) = jump {
                set(world, e, Walker::NAME, "jump", Value::F32(jump));
            }
            if let Some(facing) = facing.filter(|f| *f != place.rotation) {
                set(world, e, Place::NAME, "rotation", Value::Quat(facing));
            }
            if let Some(slides) = row_of::<aero_script::Momentum>(world, e.index).map(|m| m.slide) {
                let wants = controls.holds(Controls::CROUCH) as u32;
                if slides != wants {
                    set(world, e, aero_script::Momentum::NAME, "slide", Value::U32(wants));
                }
            }
            keep(world, e, &m);
        }
    }
}

impl System for Follow {
    fn name(&self) -> &'static str {
        "mover camera"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        for (e, m) in players(world).into_iter().filter(|p| p.1.view <= BEHIND) {
            let (ids, _) = rows::<Camera>(world);
            let own = ids.iter().find_map(|i| Some((world.entity(*i)?, *row_of::<Place>(world, *i)?)).filter(|c| c.1.parent == e));
            let (Some((camera, mut at)), Some(place)) = (own, row_of::<Place>(world, e.index).copied()) else { continue };
            let before = at;
            let walker = row_of::<Walker>(world, e.index).copied();
            let ride = crate::seats::ride(world, e);
            // What it sits on is never in the way.
            let own_thing = ride.map_or(e, |r| r.thing);
            let car = row_of::<Car>(world, own_thing.index).copied();
            let longer = car.map_or(if ride.is_some_and(|r| r.is_beast) { 1.2 } else { 0.0 }, |c| c.wheel_base * 0.5);
            let (mut seen, dip, dipping) = give_way(&m, &walker.unwrap_or_else(Walker::start), place.position, around.dt);
            if car.is_some() {
                // A fast one would leave it behind. Only bumps are softened.
                (seen.x, seen.z) = (place.position.x, place.position.z);
            }
            let m = Mover { back: m.back + longer, ..m };
            if (car.is_some() || ride.is_some()) && m.view == EYES {
                at.rotation = Quat::from_axis_angle(Vec3::Y, towards(0.0, m.turn - yaw(place.rotation), 1.0)) * Quat::from_axis_angle(Vec3::X, m.tilt);
            } else if m.view == EYES {
                at.rotation = Quat::from_axis_angle(Vec3::Z, dip.z) * Quat::from_axis_angle(Vec3::X, m.tilt);
                // Its place is that of the game, plus what was added in the last tick.
                let added = |m: &Mover, seen: Vec3, dip: Vec3| if m.kept.x == 0.0 || seen == Vec3::ZERO { 0.0 } else { dip.x + dip.y };
                at.position.y += added(&m, seen, dip) - added(&m, m.seen, m.dip);
            } else {
                // Over the shoulder of who stands there, never behind a wall.
                let turn = Quat::from_axis_angle(Vec3::Y, m.turn) * Quat::from_axis_angle(Vec3::X, m.tilt);
                let height = walker.map_or(if car.is_some() { 0.9 } else { 0.6 }, |w| w.height * 0.35);
                let (own, back) = (place.position + Vec3::Y * height, turn * Vec3::Z);
                let late = seen - place.position + Vec3::Y * dip.y;
                let blocked = around.ray(&RayAsk { from: own, direction: late.normalize_or(Vec3::Y), reach: late.length() + 0.2, ignore: own_thing });
                let pivot = own + late * blocked.map_or(1.0, |h| ((h.distance - 0.2) / late.length().max(0.01)).clamp(0.0, 1.0));
                let hit = around.ray(&RayAsk { from: pivot, direction: back, reach: m.back + 0.25, ignore: own_thing });
                let room = hit.map_or(m.back, |h| (h.distance - 0.25).clamp(0.2, m.back));
                // `x` is how much further away than that it was, so that it comes in at once and goes out slowly.
                let was = m.back - dip.x;
                let far = if room < was { room } else { was + (room - was) * (5.0 * around.dt).min(1.0) };
                let inside = place.rotation.conjugate();
                at.position = inside * (pivot - place.position + back * far);
                at.rotation = (inside * turn * Quat::from_axis_angle(Vec3::Z, dip.z)).normalize();
                let near = if m.back - far < 1e-3 { 0.0 } else { m.back - far };
                if near != dip.x {
                    set(world, e, Mover::NAME, "dip", Value::Vec3(Vec3::new(near, dip.y, dip.z)));
                }
            }
            if dipping != m.dipping {
                set(world, e, Mover::NAME, "dipping", Value::F32(dipping));
            }
            if seen != m.seen {
                set(world, e, Mover::NAME, "seen", Value::Vec3(seen));
            }
            if dip != m.dip && (m.view == EYES || (dip.y, dip.z) != (m.dip.y, m.dip.z)) {
                let x = if m.view == EYES { dip.x } else { row_of::<Mover>(world, e.index).map_or(0.0, |m| m.dip.x) };
                set(world, e, Mover::NAME, "dip", Value::Vec3(Vec3::new(x, dip.y, dip.z)));
            }
            if at.position != before.position {
                set(world, camera, Place::NAME, "position", Value::Vec3(at.position));
            }
            if at.rotation != before.rotation {
                set(world, camera, Place::NAME, "rotation", Value::Quat(at.rotation));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_math::Vec2;

    #[test]
    fn walks_turns_and_jumps_in_time() {
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        let e = world.spawn(Some("player"));
        for name in ["place", "walker", "controls", "mover"] {
            let table = world.table_number(name).unwrap();
            world.add(e, table).unwrap();
        }
        world.set(e, "place", "rotation", &Value::Quat(Quat::from_axis_angle(Vec3::Y, 0.5))).unwrap();
        let pool = Pool::new(1);
        let step = |world: &mut World, walk: Vec2, pressed: u32, grounded: u32| {
            world.set(e, "controls", "walk", &Value::Vec2(walk)).unwrap();
            world.set(e, "controls", "pressed", &Value::U32(pressed)).unwrap();
            world.set(e, "walker", "grounded", &Value::U32(grounded)).unwrap();
            world.set(e, "walker", "jump", &Value::F32(0.0)).unwrap();
            Steer.step(world, &Around::alone(&pool, 1.0 / 60.0));
            let w = *row_of::<Walker>(world, e.index).unwrap();
            (w.wish, w.jump)
        };
        for _ in 0..60 {
            step(&mut world, Vec2::new(0.0, 1.0), 0, 1);
        }
        // Forwards is where it looked at the start.
        let (wish, _) = step(&mut world, Vec2::new(0.0, 1.0), 0, 1);
        assert!((wish - Quat::from_axis_angle(Vec3::Y, 0.5) * -Vec3::Z * 4.0).length() < 0.02, "{wish:?}");
        // Just after an edge it still jumps, but only once.
        assert_eq!(step(&mut world, Vec2::ZERO, 0, 0).1, 0.0);
        assert_eq!(step(&mut world, Vec2::ZERO, Controls::JUMP, 0).1, 5.0);
        assert_eq!(step(&mut world, Vec2::ZERO, Controls::JUMP, 0).1, 0.0);
        // Pressed just before the ground, it jumps when it is there.
        assert_eq!(step(&mut world, Vec2::ZERO, 0, 1).1, 5.0);
        for _ in 0..90 {
            step(&mut world, Vec2::ZERO, 0, 1);
        }
        // Standing still changes nothing.
        let place = world.table("place").unwrap().version;
        step(&mut world, Vec2::ZERO, 0, 1);
        assert_eq!(world.table("place").unwrap().version, place);
    }

    #[test]
    fn the_camera_glides_dips_and_comes_to_rest() {
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        let mut add = |parts: &[&str]| {
            let e = world.spawn(None);
            for part in parts {
                let table = world.table_number(part).unwrap();
                world.add(e, table).unwrap();
            }
            e
        };
        let (e, eye) = (add(&["place", "walker", "controls", "mover"]), add(&["place", "camera"]));
        world.set(eye, "place", "parent", &Value::Entity(e)).unwrap();
        world.set(eye, "place", "position", &Value::Vec3(Vec3::Y * 0.7)).unwrap();
        let pool = Pool::new(1);
        for view in [EYES, BEHIND] {
            world.set(e, "mover", "view", &Value::U32(view)).unwrap();
            // Up a stair at once, then standing, then half a second in the air and down again.
            let (mut high, mut last, mut most, mut deep) = (1.0f32, f32::NAN, 0.0f32, 0.0f32);
            for i in 0..400 {
                if i == 100 {
                    high += 0.17;
                }
                let flies = (200..230).contains(&i);
                world.set(e, "place", "position", &Value::Vec3(Vec3::Y * high)).unwrap();
                world.set(e, "walker", "grounded", &Value::U32(!flies as u32)).unwrap();
                Steer.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
                world.set(e, "walker", "grounded", &Value::U32(!(200..229).contains(&i) as u32)).unwrap();
                Follow.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
                let sees = high + row_of::<Place>(&world, eye.index).unwrap().position.y;
                if i > 60 {
                    most = most.max((sees - last).abs());
                    deep = deep.max(if i > 200 { last - sees } else { 0.0 });
                }
                last = sees;
            }
            let rest = if view == EYES { 0.7 } else { row_of::<Walker>(&world, e.index).unwrap().height * 0.35 };
            assert!((last - high - rest).abs() < 1e-3, "{view}: {last} {high}");
            assert!(most < 0.04 && deep > 0.005, "{view}: {most} {deep}");
            let place = world.table("place").unwrap().version;
            let mover = world.table("mover").unwrap().version;
            Steer.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
            Follow.step(&mut world, &Around::alone(&pool, 1.0 / 60.0));
            assert_eq!((world.table("place").unwrap().version, world.table("mover").unwrap().version), (place, mover));
        }
    }
}
