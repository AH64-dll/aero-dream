//! People on ladders. Whoever walks at one climbs it: the body goes up evenly, and hands and feet go from rung to rung,
//! wherever those are.
use crate::agile::{borrow, climb_to, set};
use aero_game::Around;
use aero_math::{sin, smoothstep, Affine, Vec3, PI};
use aero_render::whereabouts;
use aero_script::abi::RayAsk;
use aero_script::{row_of, rows, Agile, Component, Ladder, Place, RagdollRig, Walker};
use aero_world::{Entity, Text, Value, World};

pub(crate) const NAME: &str = "ladder";
/// So far before the rungs the body is.
const AWAY: f32 = 0.36;
/// And so much higher than the middle between its feet, so that the lower leg is nearly straight.
const HIGHER: f32 = 0.13;
const FASTEST: f32 = 1.6;
/// Hands are so high above the soles, for somebody 1.8 m tall.
const HANDS: f32 = 1.32;
/// How long a hand or a foot stays on a rung, as a part of the time from one to the next but one.
const STAYS: f32 = 0.56;

/// A ladder and somebody on it.
struct Way {
    at: Affine,
    ladder: Ladder,
    /// 1 on its front, -1 behind it.
    side: f32,
}

impl Way {
    fn of(world: &World, e: Entity, side: f32) -> Option<Way> {
        if !world.is_alive(e) {
            return None;
        }
        Some(Way { at: whereabouts(world, e)?, ladder: *row_of::<Ladder>(world, e.index)?, side: if side < 0.0 { -1.0 } else { 1.0 } })
    }

    fn tall(&self) -> f32 {
        self.ladder.half.y * 2.0
    }

    /// Level, from the ladder to whoever is on it.
    fn out(&self) -> Vec3 {
        let out = self.at.rotation * Vec3::Z * self.side;
        Vec3::new(out.x, 0.0, out.z).normalize_or(Vec3::Z)
    }

    /// A point of it, so far to the right and so high above its lower end.
    fn point(&self, right: f32, high: f32) -> Vec3 {
        self.at.point(Vec3::new(right * self.side, high - self.ladder.half.y, 0.0))
    }

    fn feet(&self, high: f32) -> Vec3 {
        self.point(0.0, high) + self.out() * AWAY + Vec3::Y * HIGHER
    }

    fn highest_rung(&self) -> f32 {
        aero_shape::rungs(self.tall(), self.ladder.rung) as f32 * self.ladder.rung
    }
}

/// Everybody who comes to a ladder now.
pub(crate) fn get_on(world: &mut World, around: &Around) {
    if rows::<Ladder>(world).0.is_empty() || aero_mech2d::is_flat_world(world) {
        return;
    }
    let ladders: Vec<Entity> = rows::<Ladder>(world).0.iter().filter_map(|i| world.entity(*i)).collect();
    let walkers: Vec<Entity> = rows::<Walker>(world).0.iter().filter_map(|i| world.entity(*i)).collect();
    for e in walkers {
        let found = ladders.iter().find_map(|l| Some((*l, comes(world, around, e, *l)?)));
        let Some((ladder, (side, high, feet, long))) = found else { continue };
        if !borrow(world, e) {
            continue;
        }
        let name = world.texts.put(NAME);
        for (field, value) in [
            ("doing", Value::Text(name)), ("time", Value::F32(0.0)), ("long", Value::F32(long)), ("from", Value::Vec3(feet)),
            ("edge", Value::Vec3(Vec3::new(side, high, 0.0))), ("on", Value::Entity(ladder)), ("fall", Value::F32(0.0)),
        ] {
            set(world, e, Agile::NAME, field, value);
        }
        set(world, e, Walker::NAME, "flying", Value::U32(crate::agile::CARRIED));
        set(world, e, Walker::NAME, "jump", Value::F32(0.0));
    }
}

/// The side that somebody gets on at, how high, where its feet are now and how long that takes.
fn comes(world: &World, around: &Around, e: Entity, ladder: Entity) -> Option<(f32, f32, Vec3, f32)> {
    let (w, p) = (row_of::<Walker>(world, e.index)?, row_of::<Place>(world, e.index)?);
    let wish = Vec3::new(w.wish.x, 0.0, w.wish.z);
    if wish.length() < 0.5 || w.flying != 0 || row_of::<Agile>(world, e.index).is_some_and(|a| a.doing.0 != 0) {
        return None;
    }
    let mut way = Way::of(world, ladder, 1.0)?;
    let far = p.position - way.at.position;
    if far.length() > way.ladder.half.y + way.ladder.half.x + w.height + 1.0 {
        return None;
    }
    if row_of::<RagdollRig>(world, e.index).is_some_and(|r| r.active != 0 || r.spawned != 0) {
        return None;
    }
    let feet = p.position - Vec3::Y * (w.height * 0.5);
    let up = (way.at.rotation * Vec3::Y).y.max(0.2);
    let high = (feet - way.point(0.0, 0.0)).y / up;
    // Seen from the ladder at the height of the feet.
    let from = feet - way.point(0.0, high);
    let ahead = from.dot(way.out());
    let aside = (from - way.out() * ahead).length();
    way.side = if ahead < 0.0 { -1.0 } else { 1.0 };
    let to_it = -wish.dot(way.out()) / wish.length();
    let speed = Vec3::new(w.velocity.x, 0.0, w.velocity.z).dot(way.out());
    if aside > way.ladder.half.x + 0.15 || to_it < 0.7 || speed > 1.0 {
        return None;
    }
    let (ahead, tall) = (ahead.abs(), way.tall());
    if high > -0.6 && high < tall - 0.9 && ahead < w.radius + 0.35 {
        return Some((way.side, high.max(0.0), feet, 0.35));
    }
    // From above: out over its top, where there is nothing to stand on.
    if w.grounded == 0 || high < tall - 0.9 || high > tall + 0.6 || ahead > w.radius + 0.25 {
        return None;
    }
    way.side = -way.side;
    let beyond = way.feet(tall) + Vec3::Y * 0.6;
    let is_edge = around.ray(&RayAsk { from: beyond, direction: -Vec3::Y, reach: 1.6, ignore: e }).is_none();
    is_edge.then_some((way.side, tall - 1.0, feet, 0.9))
}

/// One more tick on a ladder.
pub(crate) fn go_on(world: &mut World, around: &Around, e: Entity, a: &Agile) {
    let (Some(w), Some(p)) = (row_of::<Walker>(world, e.index).copied(), row_of::<Place>(world, e.index).copied()) else { return };
    let is_limp = row_of::<RagdollRig>(world, e.index).is_some_and(|r| r.active != 0);
    let way = Way::of(world, a.on, a.edge.x).filter(|_| w.flying == crate::agile::CARRIED && !is_limp && a.long > 0.0);
    let Some(way) = way else { return let_go(world, e, a, w.flying == crate::agile::CARRIED, w.velocity) };
    let (out, dt) = (way.out(), around.dt);
    if w.jump > 0.0 {
        return let_go(world, e, a, true, out * 2.4 + Vec3::Y * 1.8);
    }
    let (time, gap) = (a.time + dt, way.ladder.rung);
    let wish = Vec3::new(w.wish.x, 0.0, w.wish.z);
    let asks = (-wish.dot(out) / 1.4).clamp(-1.0, 1.0);
    let mut speed = a.edge.z;
    let mut high = a.edge.y;
    let want = if time < a.long || asks.abs() < 0.25 { 0.0 } else { asks * way.ladder.climb_speed.min(FASTEST) };
    speed += (want - speed).clamp(-7.0 * dt, 7.0 * dt);
    high += speed * dt;
    if want == 0.0 && time >= a.long {
        // Whoever stops has both hands and both feet on rungs.
        let rest = ((high / gap - 0.04).round() + 0.04) * gap;
        high += (rest - high).clamp(-0.5 * dt, 0.5 * dt);
    }
    let ground = |from: Vec3, reach: f32| around.ray(&RayAsk { from, direction: -Vec3::Y, reach, ignore: e }).filter(|h| h.normal.y > 0.7 && h.distance > 0.01).map(|h| h.point);
    let ends = way.tall() - 1.0;
    if high >= ends - 0.05 && speed > 0.0 {
        // Off over the top, if one can stand there.
        let edge = way.point(0.0, way.tall());
        let over = |far: f32| edge - out * far + Vec3::Y * 0.7;
        if let (Some(near), Some(stand)) = (ground(over(0.12), 1.4), ground(over(0.6), 1.4)) {
            let feet = way.feet(high);
            if near.y - feet.y < 1.3 {
                climb_to(world, e, feet, Vec3::new(edge.x, near.y, edge.z) - out * 0.06, stand);
                set(world, e, Agile::NAME, "on", Value::Entity(Entity::NONE));
                return;
            }
        }
    }
    if high > ends {
        (high, speed) = (ends, 0.0);
    }
    let mut feet = way.feet(high);
    if speed < 0.0 {
        let floor = ground(feet + Vec3::Y * 0.4, 0.45);
        if floor.is_some() || high < -0.25 {
            let position = floor.unwrap_or(feet) + Vec3::Y * (w.height * 0.5 + 0.01);
            set(world, e, Place::NAME, "position", Value::Vec3(position));
            return let_go(world, e, a, true, out * 0.5);
        }
    }
    if time < a.long {
        // From above it is out first and then down.
        let part = time / a.long;
        let (level, down) = if a.long > 0.5 { (smoothstep(0.0, 0.65, part), smoothstep(0.3, 1.0, part)) } else { (smoothstep(0.0, 1.0, part), smoothstep(0.0, 1.0, part)) };
        let to = feet;
        feet = a.from.lerp(to, level);
        feet.y = a.from.y + (to.y - a.from.y) * down;
    }
    let position = feet + Vec3::Y * (w.height * 0.5);
    let faces = aero_math::Quat::from_axis_angle(Vec3::Y, aero_math::atan2(out.x, out.z));
    let rotation = if time < a.long { p.rotation.slerp(faces, (dt * if a.long > 0.5 { 7.0 } else { 14.0 }).min(1.0)) } else { faces };
    set(world, e, Place::NAME, "position", Value::Vec3(position));
    set(world, e, Place::NAME, "rotation", Value::Quat(rotation));
    set(world, e, Walker::NAME, "velocity", Value::Vec3((position - p.position) * (1.0 / dt.max(1e-4))));
    set(world, e, Agile::NAME, "time", Value::F32(time));
    set(world, e, Agile::NAME, "edge", Value::Vec3(Vec3::new(way.side, high, speed)));
}

fn let_go(world: &mut World, e: Entity, a: &Agile, was_carried: bool, velocity: Vec3) {
    set(world, e, Agile::NAME, "doing", Value::Text(Text(0)));
    set(world, e, Agile::NAME, "on", Value::Entity(Entity::NONE));
    if was_carried {
        set(world, e, Walker::NAME, "flying", Value::U32(0));
        set(world, e, Walker::NAME, "jump", Value::F32(0.0));
        set(world, e, Walker::NAME, "velocity", Value::Vec3(velocity));
    }
    crate::agile::leave(world, e, a);
}

/// Where the hands and feet of somebody on a ladder are.
#[derive(Clone, Copy)]
pub(crate) struct Holds {
    /// Wrists and ankles, left before right, seen from the body.
    pub hands: [Vec3; 2],
    pub feet: [Vec3; 2],
    /// How firmly, from 0 to 1.
    pub part: f32,
    /// How far it has climbed, in seconds of the move that shows it.
    pub seconds: f32,
}

/// How high a hand or foot is, and how far it is away from the ladder, if the soles are `high`. `phase` is 0 or 0.5.
fn limb(high: f32, gap: f32, phase: f32) -> (f32, f32) {
    let goes = high / (2.0 * gap) + phase;
    let round = goes.floor();
    let part = goes - round;
    let rung = 2.0 * round + if phase > 0.0 { 0.0 } else { 1.0 };
    let steps = smoothstep(STAYS, 1.0, part);
    ((rung + 2.0 * steps) * gap, sin(steps * PI) * 0.09)
}

pub(crate) fn holds(world: &World, a: &Agile, place: &Affine, height: f32) -> Option<Holds> {
    let way = Way::of(world, a.on, a.edge.x)?;
    let (gap, high, out) = (way.ladder.rung, a.edge.y, way.out());
    let size = height / 1.8;
    let above = (HANDS * size / gap).round() * gap;
    let seen = |at: Vec3| place.rotation.conjugate() * (at - place.position);
    let (wide, narrow) = ((way.ladder.half.x - 0.05).clamp(0.06, 0.21), (way.ladder.half.x - 0.09).clamp(0.05, 0.13));
    let hand = |right: f32, phase: f32| {
        let (at, off) = limb(high, gap, phase);
        seen(way.point(right * wide, (at + above).min(way.highest_rung())) + out * (off + 0.075 * size))
    };
    let foot = |right: f32, phase: f32| {
        let (at, off) = limb(high, gap, phase);
        // The ball of the foot is on the rung, so the ankle is behind it and a bit above.
        seen(way.point(right * narrow, at.max(0.0)) + out * (off + 0.12 * size) + Vec3::Y * (0.1 * size))
    };
    let part = smoothstep(0.0, 1.0, a.time / a.long.max(0.01));
    Some(Holds { hands: [hand(-1.0, 0.0), hand(1.0, 0.5)], feet: [foot(-1.0, 0.5), foot(1.0, 0.0)], part, seconds: high / (2.0 * gap) * 1.4 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_and_feet_stay_on_rungs_and_go_without_a_jump() {
        let gap = 0.3;
        for phase in [0.0, 0.5] {
            let (mut last, mut stays) = (limb(0.0, gap, phase).0, 0);
            for i in 1..=400 {
                let high = i as f32 * 0.01;
                let (at, off) = limb(high, gap, phase);
                assert!((-0.001..0.06).contains(&(at - last)) && (at - high).abs() < gap * 1.6, "{high}: {last} {at}");
                if off < 1e-4 {
                    assert!((at / gap - (at / gap).round()).abs() < 1e-3);
                    stays += 1;
                }
                last = at;
            }
            assert!(stays > 200);
        }
        // At rest all are on rungs.
        for k in 0..9 {
            let high = (k as f32 + 0.04) * gap;
            assert!([0.0, 0.5].into_iter().all(|phase| limb(high, gap, phase).1 < 1e-4), "{k}");
        }
    }

    /// Somebody at a ladder of 3.9 m before a block of 3.8 m, who wants what `wish` says at each tick. Where its feet are after each.
    fn climbs(from: Vec3, ticks: usize, wish: impl Fn(usize) -> Vec3) -> (Vec<Vec3>, World, Entity) {
        use crate::{agile::Agility, ground::Floor, physics::Physics};
        use aero_game::System;
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().chain(aero_mech::mech_schemas()).for_each(|s| drop(world.define(s)));
        let mut add = |parts: &[&str], at: Vec3| {
            let e = world.spawn(None);
            for part in parts {
                let table = world.table_number(part).unwrap();
                world.add(e, table).unwrap();
            }
            world.set(e, "place", "position", &Value::Vec3(at)).unwrap();
            e
        };
        let who = add(&["place", "walker"], from + Vec3::Y * 0.9);
        let ladder = add(&["place", "ladder"], Vec3::new(0.0, 1.95, 0.0));
        let boxes = [(Vec3::new(0.0, -0.5, 0.0), Vec3::new(30.0, 0.5, 30.0)), (Vec3::new(0.0, 1.9, -2.1), Vec3::new(3.0, 1.9, 2.0))];
        let boxes = boxes.map(|(at, half)| (add(&["place", "body"], at), half));
        for (e, half) in boxes {
            for (field, value) in [("half", Value::Vec3(half)), ("shape", Value::U32(1)), ("kind", Value::U32(0))] {
                world.set(e, "body", field, &value).unwrap();
            }
        }
        world.set(ladder, "ladder", "half", &Value::Vec2(aero_math::Vec2::new(0.25, 1.95))).unwrap();
        let (pool, dt) = (aero_jobs::Pool::new(1), 1.0 / 60.0);
        let physics = Physics::new(aero_render::Library::default(), Floor::default(), aero_game::Hits::default(), crate::interface::SharedImpacts::default());
        let mut earlier: Vec<Box<dyn System>> = vec![Box::new(physics)];
        let mut agile = Agility::new(None, "../../motions".into());
        let mut feet: Vec<Vec3> = Vec::new();
        for tick in 0..ticks {
            let wish = wish(tick);
            world.set(who, "walker", "wish", &Value::Vec3(Vec3::new(wish.x, 0.0, wish.z))).unwrap();
            if wish.y > 0.0 {
                world.set(who, "walker", "jump", &Value::F32(wish.y)).unwrap();
            }
            earlier[0].step(&mut world, &Around::alone(&pool, dt));
            agile.step(&mut world, &Around::after(&earlier, &pool, dt));
            let now = row_of::<Place>(&world, who.index).unwrap().position - Vec3::Y * 0.9;
            assert!(feet.last().is_none_or(|last| (*last - now).length() < 0.16), "tick {tick}: from {:?} to {now:?}", feet.last());
            feet.push(now);
        }
        (feet, world, who)
    }

    #[test]
    fn it_climbs_up_stops_and_gets_off_at_the_top() {
        let (feet, world, who) = climbs(Vec3::Z * 1.5, 500, |t| if (120..180).contains(&t) || t > 380 { Vec3::ZERO } else { Vec3::Z * -1.5 });
        assert!((feet[140].y - feet[179].y).abs() < 1e-3 && feet[179].y > 0.5 && feet[179].y < 2.5, "{:?}", feet[179]);
        let last = feet[499];
        assert!((last.y - 3.8).abs() < 0.05 && last.z < -0.5, "{last:?}");
        assert!(row_of::<Agile>(&world, who.index).is_none() && row_of::<Walker>(&world, who.index).unwrap().flying == 0);
    }

    #[test]
    fn it_gets_on_from_above_and_down_to_the_ground() {
        let (feet, world, who) = climbs(Vec3::new(0.0, 3.82, -1.5), 420, |_| Vec3::Z * 1.5);
        let last = feet[419];
        assert!(last.y.abs() < 0.05 && last.z > 1.0, "{last:?}");
        assert!(row_of::<Agile>(&world, who.index).is_none());
        // Slower than a fall.
        assert!(feet.windows(2).all(|two| two[0].y - two[1].y < 0.08));
    }

    #[test]
    fn a_jump_lets_go() {
        let (feet, world, who) = climbs(Vec3::Z * 1.5, 260, |t| if t < 150 { Vec3::Z * -1.5 } else if t == 150 { Vec3::Y * 5.0 } else { Vec3::ZERO });
        assert!(feet[149].y > 1.0 && feet[259].y.abs() < 0.05 && feet[259].z > 0.3, "{:?} {:?}", feet[149], feet[259]);
        assert!(row_of::<Agile>(&world, who.index).is_none());
    }
}
