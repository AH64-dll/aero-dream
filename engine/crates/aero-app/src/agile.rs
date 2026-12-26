//! `agile`: a walker that gets over, under and up things by itself. Rays find out what is in its way, and a recorded
//! move is bent until it fits: nobody has to mark anything in a level.
use crate::ladders;
use crate::recordings::{Recordings, MOVES};
use aero_anim::Finder;
use aero_game::{Around, System};
use aero_math::{atan2, smoothstep, Quat, Vec3};
use aero_script::abi::{RayAsk, RayHit};
use aero_script::{row_of, rows, Agile, Body, Component, Place, RagdollRig, Walker};
use aero_world::{Entity, Text, Value, World};
use std::path::PathBuf;
use std::sync::Arc;

/// Of `walker.flying`: somebody else moves it.
pub(crate) const CARRIED: u32 = 2;

pub(crate) struct Agility {
    recordings: Recordings,
}

/// What it is about to do.
#[derive(Clone, Copy, Debug)]
struct Plan {
    name: &'static str,
    /// The middle of what is in the way, on top of it. For a climb the edge.
    edge: Vec3,
    /// Where its feet will be.
    to: Vec3,
    /// Seconds.
    long: f32,
}

/// Lower edges are climbed on without hanging.
const HANGS: f32 = 1.35;
/// How high the hands of somebody who hangs are above the soles, in the recording.
const HANDS: f32 = 1.5;
/// And so high they are when somebody gets on something low.
const LEANS: f32 = 0.6;
/// From this part of the recording on a climb goes on after the pull.
const OVER: f32 = 0.3;

/// Which parts of recordings show what somebody does.
pub(crate) struct Shown {
    pub take: &'static str,
    /// How far it is through, from 0 to 1.
    pub part: f32,
    /// How far through the pull before it is, and how much of it is gone.
    pub before: Option<(f32, f32)>,
    /// How firmly the hands hold the edge.
    pub holds: f32,
}

/// Seconds of a climb: to the edge, up to it, over it.
fn climb_times(tall: f32) -> [f32; 3] {
    if tall < HANGS { [0.0, 0.0, 0.8 + tall * 0.45] } else { [0.12 + (tall - HANDS).max(0.0) * 0.25, 0.62, 0.95] }
}

/// The hands leave the edge when a knee is on it.
fn lets_go(part: f32) -> f32 {
    1.0 - smoothstep(0.62, 0.78, part)
}

pub(crate) fn shown(a: &Agile, name: &str) -> Option<Shown> {
    let whole = |take: &'static str| Shown { take, part: (a.time / a.long.max(0.01)).clamp(0.0, 1.0), before: None, holds: 0.0 };
    Some(match name {
        "vault" => whole("vault"),
        "leap" => whole("leap"),
        "up_front" => whole("up_front"),
        "up_back" => whole("up_back"),
        "duck" => whole("duck"),
        "hurdle" => whole("hurdle"),
        "roll" => whole("roll"),
        "climb" => {
            let [to, up, over] = climb_times(a.edge.y - a.from.y);
            if up <= 0.0 {
                let one = whole("climb");
                return Some(Shown { holds: smoothstep(0.0, 0.14, one.part) * lets_go(one.part), ..one });
            }
            if a.time < to + up {
                return Some(Shown { take: "pull", part: ((a.time - to) / up).max(0.0), before: None, holds: smoothstep(0.0, to, a.time) });
            }
            let since = a.time - to - up;
            let before = (since < 0.3).then_some((1.0, since / 0.3));
            let part = (OVER + since / over * (1.0 - OVER)).min(1.0);
            Shown { take: "climb", part, before, holds: lets_go(part) }
        }
        _ => return None,
    })
}

/// One take, by how far it is through.
struct Course<'a> {
    finder: &'a Finder,
    first: usize,
    count: usize,
}

impl<'a> Course<'a> {
    fn of(finder: &'a Finder, name: &str) -> Option<Course<'a>> {
        let take = finder.motions.find(name)?;
        Some(Course { finder, first: take.first as usize, count: take.count as usize })
    }

    fn seconds(&self) -> f32 {
        (self.count - 1) as f32 / aero_anim::RATE
    }

    /// Metres ahead and up after some seconds.
    fn at(&self, seconds: f32) -> (f32, f32) {
        let m = &self.finder.motions;
        let ([ax, az, _], [bx, bz, _]) = (m.path_at(self.first), m.path_at(self.first + self.count - 1));
        let way = Vec3::new(bx - ax, 0.0, bz - az).normalize_or(-Vec3::Z);
        let frame = (seconds * aero_anim::RATE).clamp(0.0, (self.count - 1) as f32);
        let (i, part) = (frame as usize, frame - frame.floor());
        let of = |i: usize| {
            let i = self.first + i.min(self.count - 1);
            let [x, z, _] = m.path_at(i);
            (Vec3::new(x - ax, 0.0, z - az).dot(way), m.rise_at(i))
        };
        let (a, b) = (of(i), of(i + 1));
        (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part)
    }

    /// How far it has turned since the start, in radians.
    fn turned(&self, seconds: f32) -> f32 {
        let m = &self.finder.motions;
        let frame = (seconds * aero_anim::RATE).clamp(0.0, (self.count - 1) as f32);
        let (i, part) = (frame as usize, frame - frame.floor());
        let of = |i: usize| m.path_at(self.first + i.min(self.count - 1))[2] - m.path_at(self.first)[2];
        of(i) + (of(i + 1) - of(i)) * part
    }

    /// When it is highest, and how high.
    fn top(&self) -> (f32, f32) {
        let high = |i: usize| self.finder.motions.rise_at(self.first + i);
        let best = (0..self.count).fold(0, |best, i| if high(i) > high(best) { i } else { best });
        (best as f32 / aero_anim::RATE, high(best).max(0.05))
    }
}

/// Somebody who looks around.
struct Look<'a> {
    world: &'a World,
    around: &'a Around<'a>,
    who: Entity,
    feet: Vec3,
    /// Where it wants to go, level.
    way: Vec3,
    speed: f32,
    radius: f32,
    /// How much further its hands are ahead: who swims lies.
    lies: f32,
}

impl Look<'_> {
    fn ray(&self, from: Vec3, direction: Vec3, reach: f32) -> Option<RayHit> {
        self.around.ray(&RayAsk { from, direction, reach, ignore: self.who })
    }

    fn is_free(&self, from: Vec3, to: Vec3) -> bool {
        let way = to - from;
        let far = way.length();
        far < 1e-3 || self.ray(from, way * (1.0 / far), far).is_none()
    }

    /// Ground that one can stand on, looked for from above.
    fn ground(&self, from: Vec3, reach: f32) -> Option<Vec3> {
        self.ray(from, -Vec3::Y, reach).filter(|h| h.normal.y > 0.7 && h.distance > 0.01).map(|h| h.point)
    }

    /// Things that can be pushed away aren't climbed.
    fn is_firm(&self, hit: &RayHit) -> bool {
        row_of::<Body>(self.world, hit.entity.index).is_none_or(|b| b.kind != 1)
    }

    fn plan(&self, a: &Agile, step: f32, is_standing: bool) -> Option<Plan> {
        let near = self.radius + 0.22 + self.speed * 0.2 + self.lies;
        let up = |h: f32| self.feet + Vec3::Y * h;
        let hit = [0.45, 0.85, 1.25, 1.7].into_iter().filter(|h| *h < a.climb)
            .filter_map(|h| self.ray(up(h), self.way, near))
            .filter(|h| h.normal.y.abs() < 0.5 && -h.normal.dot(self.way) > 0.55 && self.is_firm(h))
            .min_by(|a, b| a.distance.total_cmp(&b.distance));
        if let Some(hit) = hit {
            if let Some(plan) = self.over_or_up(a, step, is_standing, &hit) {
                return Some(plan);
            }
        }
        if !is_standing {
            return None;
        }
        if a.duck != 0 {
            if let Some(plan) = self.under(near) {
                return Some(plan);
            }
        }
        if a.leap > 0.0 && self.speed > 2.5 { self.across(a.leap) } else { None }
    }

    fn over_or_up(&self, a: &Agile, step: f32, is_standing: bool, hit: &RayHit) -> Option<Plan> {
        let into = Vec3::new(-hit.normal.x, 0.0, -hit.normal.z).normalize_or(self.way);
        let wall = Vec3::new(hit.point.x, self.feet.y, hit.point.z);
        let high = a.climb.max(a.over);
        let top = self.ground(wall + into * 0.12 + Vec3::Y * (high + 0.3), high)?;
        let tall = top.y - self.feet.y;
        if tall < step + 0.03 || tall > high {
            return None;
        }
        let is_near = hit.distance < self.radius + 0.17 + self.speed * 0.08 + self.lies;
        // Is there room above the edge?
        let above = wall - into * 0.3 + Vec3::Y * (tall + 0.45);
        if !self.is_free(self.feet + Vec3::Y * 0.5 - self.way * 0.02, Vec3::new(self.feet.x, above.y, self.feet.z)) || !self.is_free(above, above + into * 0.8) {
            return None;
        }
        let over = |far: f32| wall + into * far + Vec3::Y * (tall + 0.35);
        let deep = [0.3, 0.55, 0.8, 1.05].into_iter().find(|far| self.ground(over(*far), 0.65).is_none());
        if let Some(deep) = deep.filter(|_| is_standing && tall <= a.over && self.speed > 1.4) {
            let land = over(deep + 0.7);
            if self.is_free(over(0.0), land + into * 0.35) {
                if let Some(ground) = self.ground(land, tall + 0.35 + 2.5) {
                    let far = (wall - self.feet).dot(into).max(0.0) + deep + 0.7;
                    let long = (far / self.speed.max(2.4)).clamp(0.55, 1.1);
                    let name = if tall < 0.65 && self.speed > 2.5 { "hurdle" } else { "vault" };
                    return Some(Plan { name, edge: wall + into * (deep * 0.5) + Vec3::Y * tall, to: ground, long });
                }
            }
        }
        if tall > a.climb || !is_near || self.way.dot(into) < 0.6 {
            return None;
        }
        let stand = self.ground(over(0.42), 0.6)?;
        if !self.is_free(stand + Vec3::Y * 0.3, stand + Vec3::Y * 1.5) {
            return None;
        }
        if tall < 0.7 && self.speed > 1.8 && is_standing {
            // Low enough to be jumped on without hands.
            let far = (stand - self.feet).dot(into).max(0.3);
            return Some(Plan { name: "leap", edge: wall + Vec3::Y * tall, to: stand, long: (far / self.speed).clamp(0.4, 0.7) });
        }
        Some(Plan { name: "climb", edge: Vec3::new(wall.x, top.y, wall.z), to: stand, long: climb_times(tall).iter().sum() })
    }

    /// Below something that is at the height of its head.
    fn under(&self, near: f32) -> Option<Plan> {
        let up = |h: f32| self.feet + Vec3::Y * h;
        let hit = self.ray(up(1.55), self.way, near + 0.3).or_else(|| self.ray(up(1.3), self.way, near + 0.3))?;
        let is_open = |h: f32| self.is_free(up(h), up(h) + self.way * (hit.distance + 0.5));
        if !is_open(0.5) || !is_open(0.85) {
            return None;
        }
        let out = (1..=8).map(|k| hit.distance + k as f32 * 0.25).find(|far| {
            let low = up(0.7) + self.way * *far;
            self.is_free(low, low + Vec3::Y * 1.1) && self.is_free(low, low + self.way * 0.5)
        })?;
        let far = out + 0.5;
        if !self.is_free(up(0.7), up(0.7) + self.way * (far + self.radius)) {
            return None;
        }
        let to = self.ground(up(0.7) + self.way * far, 1.2)?;
        Some(Plan { name: "duck", edge: hit.point, to, long: (far / self.speed.max(1.8)).clamp(0.6, 1.6) })
    }

    /// Over a gap, if there is ground beyond.
    fn across(&self, leap: f32) -> Option<Plan> {
        let from = |far: f32| self.feet + self.way * far + Vec3::Y * 0.6;
        let begins = self.radius + 0.1 + self.speed * 0.04;
        if self.ray(from(begins), -Vec3::Y, 1.7).is_some() {
            return None;
        }
        let count = ((leap - begins) / 0.2).max(0.0) as usize;
        let (far, ground) = (1..=count).map(|k| begins + k as f32 * 0.2).find_map(|far| Some((far, self.ground(from(far), 1.7)?)))?;
        let to = self.ground(from(far + 0.3), 1.7).unwrap_or(ground);
        if far < 0.7 || !self.is_free(self.feet + Vec3::Y, to + Vec3::Y) {
            return None;
        }
        let long = ((far + 0.3) / self.speed.max(3.0)).clamp(0.45, 1.0);
        Some(Plan { name: "leap", edge: self.feet + self.way * (far * 0.5), to, long })
    }
}

/// Where the feet of a climber are after some seconds: the hands stay on the edge, and the body goes with them.
fn climbs(moves: &Finder, a: &Agile, time: f32, all: Vec3, way: Vec3) -> Vec3 {
    let [to, up, over] = climb_times(a.edge.y - a.from.y);
    let Some(course) = Course::of(moves, "climb") else { return a.to };
    let whole = course.seconds();
    // So far before the edge the hips are when the arms begin to push.
    let edge = Vec3::new(a.edge.x - a.from.x, 0.0, a.edge.z - a.from.z).dot(way);
    let long = all.length();
    let begins = if up > 0.0 { OVER * whole } else { 0.0 };
    let (first, last) = (course.at(begins), course.at(whole));
    let mut feet = a.from;
    let mut front = 0.0;
    if up > 0.0 {
        front = edge - 0.45;
        let Some(pull) = Course::of(moves, "pull") else { return a.to };
        let part = ((time - to) / up).clamp(0.0, 1.0);
        let hangs = a.edge.y - HANDS + pull.at(part * pull.seconds()).1;
        let caught = smoothstep(0.0, to + 0.12, time);
        feet += way * (front * caught) + Vec3::Y * ((hangs.max(a.from.y) - a.from.y) * caught);
    } else {
        // Hops up as far as the hands need it.
        let hop = (a.edge.y - LEANS - a.from.y).max(0.0);
        feet.y += hop * smoothstep(0.0, 0.3, time);
    }
    let since = time - to - up;
    if since <= 0.0 {
        return feet;
    }
    // Up first and then over the edge, as the recording does it.
    let (far, rise) = course.at(begins + since / over * (whole - begins));
    let ahead = ((far - first.0) / (last.0 - first.0).max(0.1)).clamp(0.0, 1.0);
    let high = ((rise - first.1) / (last.1 - first.1).max(0.1)).clamp(0.0, 1.1);
    let bottom = feet.y;
    feet = a.from + way * (front + (long - front) * ahead);
    feet.y = bottom + (a.to.y - bottom) * high;
    feet
}

impl Agility {
    /// `motions` is the folder of the engine's recordings.
    pub fn new(game: Option<PathBuf>, motions: PathBuf) -> Agility {
        // Everybody who plays together has to know them from the first tick on.
        Agility { recordings: Recordings::new(game, motions, true) }
    }

    fn begin(&self, world: &mut World, around: &Around, moves: &Finder, e: Entity, a: &Agile) {
        let (Some(w), Some(p)) = (row_of::<Walker>(world, e.index).copied(), row_of::<Place>(world, e.index).copied()) else { return };
        let is_standing = w.grounded == 1;
        // Water breaks a fall.
        let fell = if is_standing || w.depth > 0.6 { 0.0 } else { a.fall.max(-w.velocity.y) };
        if fell != a.fall {
            set(world, e, Agile::NAME, "fall", Value::F32(fell));
        }
        let wish = Vec3::new(w.wish.x, 0.0, w.wish.z);
        let is_limp = row_of::<RagdollRig>(world, e.index).is_some_and(|r| r.active != 0 || r.spawned != 0);
        if is_limp || w.flying != 0 || wish.length() < 0.5 || (!is_standing && w.velocity.y > 1.5) {
            return;
        }
        let way = wish.normalize();
        let feet = p.position - Vec3::Y * (w.height * 0.5);
        let speed = Vec3::new(w.velocity.x, 0.0, w.velocity.z).dot(way).max(0.0);
        let plan = if is_standing && a.roll > 0.0 && a.fall >= a.roll && wish.length() > 1.0 {
            Some(Plan { name: "roll", edge: feet, to: feet + way * 2.6, long: 1.05 })
        } else {
            Look { world: &*world, around, who: e, feet, way, speed, radius: w.radius, lies: if w.swims() { 0.4 } else { 0.0 } }.plan(a, w.step, is_standing)
        };
        let Some(plan) = plan.filter(|plan| Course::of(moves, plan.name).is_some()) else { return };
        do_it(world, e, feet, &plan);
    }

    fn go_on(&self, world: &mut World, around: &Around, moves: &Finder, e: Entity, a: &Agile) {
        let (Some(w), Some(p)) = (row_of::<Walker>(world, e.index).copied(), row_of::<Place>(world, e.index).copied()) else { return };
        let name = world.texts.get(a.doing).to_string();
        if name == ladders::NAME {
            return ladders::go_on(world, around, e, a);
        }
        if w.jump > 0.0 {
            // Nobody jumps in the middle of it, or right after.
            set(world, e, Walker::NAME, "jump", Value::F32(0.0));
        }
        let is_limp = row_of::<RagdollRig>(world, e.index).is_some_and(|r| r.active != 0);
        let course = Course::of(moves, &name).filter(|_| w.flying == CARRIED && a.long > 0.05 && !is_limp);
        let Some(course) = course else {
            // Somebody took it away in the middle, or it was knocked down.
            set(world, e, Agile::NAME, "doing", Value::Text(Text(0)));
            if w.flying == CARRIED {
                set(world, e, Walker::NAME, "flying", Value::U32(0));
            }
            leave(world, e, a);
            return;
        };
        let time = a.time + around.dt;
        let part = (time / a.long).min(1.0);
        let whole = course.seconds();
        let (far, rise) = course.at(part * whole);
        let end = course.at(whole);
        let (top_at, top) = course.top();
        let level = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        let all = level(a.to - a.from);
        let way = all.normalize_or(p.rotation * -Vec3::Z);
        let is_up = name.starts_with("up_");
        let is_low = is_up || name == "roll" || name == "duck";
        let mut feet = if name == "climb" {
            climbs(moves, a, time, all, way)
        } else if is_low {
            a.from + all * (far / end.0.max(0.1)).clamp(0.0, 1.0)
        } else {
            // Highest above the middle of what is in the way.
            let half = course.at(top_at).0.max(0.05);
            let middle = level(a.edge - a.from).dot(way).clamp(0.1, all.length());
            let ahead = if far < half { far / half * middle } else { middle + (far - half) / (end.0 - half).max(0.05) * (all.length() - middle) };
            let falls = smoothstep(top_at / whole, 1.0, part);
            let need = (a.edge.y - a.from.y + 0.04).max(0.22).max(a.to.y - a.from.y);
            a.from + way * ahead + Vec3::Y * (rise / top * need * (1.0 - falls) + falls * (a.to.y - a.from.y + rise * 0.3))
        };
        if is_low {
            // On the ground that is there, and not through a wall.
            let ask = |from: Vec3, direction: Vec3, reach: f32| around.ray(&RayAsk { from, direction, reach, ignore: e });
            let now = p.position - Vec3::Y * (w.height * 0.5);
            let step = level(feet - now);
            if step.length() > 1e-4 && ask(now + Vec3::Y * 0.5, way, step.length() + w.radius).is_some() {
                feet = Vec3::new(now.x, feet.y, now.z);
            }
            feet.y = ask(feet + Vec3::Y * 0.6, -Vec3::Y, 1.4).map_or(now.y - 3.0 * around.dt, |h| h.point.y);
        }
        let is_done = part >= 1.0;
        let position = feet + Vec3::Y * (w.height * 0.5);
        // Whoever gets up keeps looking where it did, and turns as the recording does.
        let turned = if is_up { Quat::from_axis_angle(Vec3::Y, a.edge.x + course.turned(part * whole)) } else { Quat::from_axis_angle(Vec3::Y, atan2(-way.x, -way.z)) };
        let mut velocity = (position - p.position) * (1.0 / around.dt.max(1e-4));
        if is_done {
            let wish = level(w.wish);
            velocity = if wish.dot(way) > 0.3 { way * wish.length().min(6.0) } else { Vec3::ZERO };
        }
        set(world, e, Place::NAME, "position", Value::Vec3(position));
        // It turns there within the first moments.
        let rotation = p.rotation.slerp(turned, if is_up { 1.0 } else { (around.dt * 14.0).min(1.0) });
        set(world, e, Place::NAME, "rotation", Value::Quat(rotation));
        set(world, e, Walker::NAME, "velocity", Value::Vec3(velocity));
        set(world, e, Agile::NAME, "time", Value::F32(time));
        if is_done {
            set(world, e, Agile::NAME, "doing", Value::Text(Text(0)));
            set(world, e, Agile::NAME, "fall", Value::F32(0.0));
            set(world, e, Walker::NAME, "flying", Value::U32(0));
            leave(world, e, a);
        }
    }

    /// Somebody lies there and gets up from now on.
    fn get_up(&self, world: &mut World, moves: Option<&Finder>, one: &aero_mech::Fallen) {
        let e = one.entity;
        let Some(&(_, torso)) = one.poses.get(1) else { return };
        let (front, spine) = (torso * -Vec3::Z, torso * Vec3::Y);
        let is_on_back = front.y > 0.0;
        // Whoever lies on its back looks to where its feet are when it stands.
        let ahead = Vec3::new(front.x, 0.0, front.z) + Vec3::new(spine.x, 0.0, spine.z) * if is_on_back { -1.0 } else { 1.0 };
        let yaw = atan2(-ahead.x, -ahead.z);
        set(world, e, Place::NAME, "position", Value::Vec3(one.feet + Vec3::Y * one.half));
        set(world, e, Place::NAME, "rotation", Value::Quat(Quat::from_axis_angle(Vec3::Y, yaw)));
        let name = if is_on_back { "up_back" } else { "up_front" };
        let Some(course) = moves.and_then(|m| Course::of(m, name)) else {
            set(world, e, Walker::NAME, "flying", Value::U32(0));
            return;
        };
        if !borrow(world, e) {
            return;
        }
        let m = &course.finder.motions;
        let ([ax, az, heading], [bx, bz, _]) = (m.path_at(course.first), m.path_at(course.first + course.count - 1));
        let to = one.feet + Quat::from_axis_angle(Vec3::Y, yaw - heading) * Vec3::new(bx - ax, 0.0, bz - az);
        let long = course.seconds();
        let name = world.texts.put(name);
        for (field, value) in [
            ("doing", Value::Text(name)), ("time", Value::F32(0.0)), ("long", Value::F32(long)), ("from", Value::Vec3(one.feet)),
            ("edge", Value::Vec3(Vec3::X * yaw)), ("to", Value::Vec3(to)), ("fall", Value::F32(0.0)),
        ] {
            set(world, e, Agile::NAME, field, value);
        }
        set(world, e, Walker::NAME, "flying", Value::U32(CARRIED));
    }
}

pub(crate) fn set(world: &mut World, e: Entity, component: &str, field: &str, value: Value) {
    // It fails only if a script took the component away in the meantime.
    let _ = world.set(e, component, field, &value);
}

/// Begins it.
fn do_it(world: &mut World, e: Entity, feet: Vec3, plan: &Plan) {
    let name = world.texts.put(plan.name);
    for (field, value) in [
        ("doing", Value::Text(name)), ("time", Value::F32(0.0)), ("long", Value::F32(plan.long)), ("from", Value::Vec3(feet)),
        ("edge", Value::Vec3(plan.edge)), ("to", Value::Vec3(plan.to)),
    ] {
        set(world, e, Agile::NAME, field, value);
    }
    set(world, e, Walker::NAME, "flying", Value::U32(CARRIED));
}

/// Climbs over an edge that the hands are on already.
pub(crate) fn climb_to(world: &mut World, e: Entity, feet: Vec3, edge: Vec3, to: Vec3) {
    do_it(world, e, feet, &Plan { name: "climb", edge, to, long: climb_times((edge.y - feet.y).max(0.3)).iter().sum() });
}

/// Gives the component to somebody only for what it does now. Says whether it has it.
pub(crate) fn borrow(world: &mut World, e: Entity) -> bool {
    if row_of::<Agile>(world, e.index).is_some() {
        return true;
    }
    let Ok(table) = world.table_number(Agile::NAME) else { return false };
    if world.add(e, table).is_err() {
        return false;
    }
    for (field, value) in [("over", Value::F32(0.0)), ("climb", Value::F32(0.0)), ("leap", Value::F32(0.0)), ("duck", Value::U32(0)), ("roll", Value::F32(0.0))] {
        set(world, e, Agile::NAME, field, value);
    }
    true
}

/// Takes it away again from whoever only borrowed it.
pub(crate) fn leave(world: &mut World, e: Entity, a: &Agile) {
    if (a.over, a.climb, a.leap, a.duck, a.roll) == (0.0, 0.0, 0.0, 0, 0.0) {
        if let Ok(table) = world.table_number(Agile::NAME) {
            world.remove(e, table);
        }
    }
}

impl System for Agility {
    fn name(&self) -> &'static str {
        "agile"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let fallen = around.find::<crate::physics::Physics>().map_or(&[][..], |p| p.fallen());
        if !fallen.is_empty() {
            let moves = self.recordings.get(MOVES);
            fallen.iter().for_each(|one| self.get_up(world, moves.as_deref(), one));
        }
        ladders::get_on(world, around);
        let (ids, all) = rows::<Agile>(world);
        if ids.is_empty() {
            return;
        }
        let all: Vec<(Entity, Agile)> = ids.iter().zip(all).filter_map(|(i, a)| Some((world.entity(*i)?, *a))).collect();
        let Some(moves): Option<Arc<Finder>> = self.recordings.get(MOVES) else { return };
        for (e, a) in all {
            if a.doing.0 != 0 { self.go_on(world, around, &moves, e, &a) } else { self.begin(world, around, &moves, e, &a) }
        }
    }

    fn troubles(&mut self, _: &World) -> Vec<String> {
        std::mem::take(&mut self.recordings.wrong)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ground::Floor, physics::Physics};
    use aero_jobs::Pool;

    /// Runs along X against boxes, each a middle and half of its size. Says what it did and where its feet are then.
    fn runs(speed: f32, from: Vec3, ticks: usize, boxes: &[(Vec3, Vec3)]) -> (Vec<String>, Vec3) {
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
        let who = add(&["place", "walker", "agile"], from + Vec3::Y * 0.9);
        let water = (from.y < -1.0).then(|| add(&["place", "water"], Vec3::new(-5.0, -2.0, 0.0)));
        let all: Vec<(Entity, Vec3)> = boxes.iter().map(|b| (add(&["place", "body"], b.0), b.1)).collect();
        for (e, half) in all {
            for (field, value) in [("half", Value::Vec3(half)), ("shape", Value::U32(1)), ("kind", Value::U32(0))] {
                world.set(e, "body", field, &value).unwrap();
            }
        }
        world.set(who, "walker", "wish", &Value::Vec3(Vec3::X * speed)).unwrap();
        if let Some(water) = water {
            world.set(water, "water", "half", &Value::Vec3(Vec3::new(8.0, 2.0, 8.0))).unwrap();
        }
        let (pool, dt) = (Pool::new(1), 1.0 / 60.0);
        let physics = Physics::new(aero_render::Library::default(), Floor::default(), aero_game::Hits::default(), crate::interface::SharedImpacts::default());
        let mut earlier: Vec<Box<dyn System>> = vec![Box::new(physics)];
        let mut agile = Agility::new(None, "../../motions".into());
        let mut did: Vec<String> = Vec::new();
        let mut last = from.y;
        for _ in 0..ticks {
            earlier[0].step(&mut world, &Around::alone(&pool, dt));
            agile.step(&mut world, &Around::after(&earlier, &pool, dt));
            let now = row_of::<Agile>(&world, who.index).unwrap();
            let name = world.texts.get(now.doing).to_string();
            if !name.is_empty() && did.last() != Some(&name) {
                did.push(name);
            }
            let feet = row_of::<Place>(&world, who.index).unwrap().position.y - 0.9;
            assert!((feet - last).abs() < 0.25, "{did:?}: a jump from {last} to {feet}");
            last = feet;
        }
        assert!(agile.recordings.wrong.is_empty(), "{:?}", agile.recordings.wrong);
        (did, row_of::<Place>(&world, who.index).unwrap().position - Vec3::Y * 0.9)
    }

    #[test]
    fn it_finds_the_way_over_and_under() {
        let floor = (Vec3::new(0.0, -0.5, 0.0), Vec3::new(30.0, 0.5, 30.0));
        let wall = |tall: f32, deep: f32| (Vec3::new(3.0 + deep * 0.5, tall * 0.5, 0.0), Vec3::new(deep * 0.5, tall * 0.5, 2.0));
        // What is in the way, how fast it comes, what it does and how high it is then.
        for (speed, thing, does, high) in [
            (4.0, wall(0.5, 0.3), &["hurdle"][..], 0.0), (4.0, wall(1.0, 0.3), &["vault"], 0.0), (3.0, wall(0.5, 20.0), &["leap"], 0.5),
            (1.4, wall(0.6, 20.0), &["climb"], 0.6), (3.0, wall(1.2, 20.0), &["climb"], 1.2), (3.0, wall(2.1, 20.0), &["climb"], 2.1),
            // Too high, and a step that legs take by themselves.
            (3.0, wall(2.6, 20.0), &[], 0.0), (3.0, wall(0.25, 20.0), &[], 0.25),
            (3.0, (Vec3::new(3.0, 2.0, 0.0), Vec3::new(0.2, 0.75, 2.0)), &["duck"], 0.0),
        ] {
            let (did, at) = runs(speed, Vec3::ZERO, 300, &[floor, thing]);
            assert_eq!(did, does, "{speed} m/s at {thing:?}");
            assert!((at.y - high).abs() < 0.08, "{does:?} ends at {at:?}, not {high}");
            assert!(at.z.abs() < 0.05 && (does.is_empty() || at.x > 3.3), "{does:?} ends at {at:?}");
        }
    }

    #[test]
    fn it_climbs_out_of_the_water() {
        let rim = (Vec3::new(13.0, -1.9, 0.0), Vec3::new(10.0, 2.15, 8.0));
        let (did, at) = runs(1.5, Vec3::Y * -1.2, 400, &[(Vec3::new(0.0, -4.5, 0.0), Vec3::new(30.0, 0.5, 30.0)), rim]);
        assert!(did == ["climb"] && (at.y - 0.25).abs() < 0.08 && at.x > 3.5, "{did:?} {at:?}");
    }

    #[test]
    fn it_leaps_over_a_gap_and_rolls_off_a_fall() {
        let shelf = |from: f32, to: f32, top: f32| (Vec3::new((from + to) * 0.5, top - 1.0, 0.0), Vec3::new((to - from) * 0.5, 1.0, 2.0));
        let (did, at) = runs(5.0, Vec3::Y * 4.0, 150, &[shelf(-2.0, 3.0, 4.0), shelf(5.2, 30.0, 4.0)]);
        assert!(did == ["leap"] && (at.y - 4.0).abs() < 0.08 && at.x > 5.2, "{did:?} {at:?}");
        let (did, at) = runs(4.0, Vec3::Y * 3.2, 220, &[shelf(-2.0, 1.0, 3.2), shelf(-5.0, 40.0, 0.0)]);
        assert!(did == ["roll"] && at.y.abs() < 0.08 && at.x > 6.0, "{did:?} {at:?}");
    }

    #[test]
    fn whoever_fell_gets_up_by_itself() {
        for back in [false, true] {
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
            let who = add(&["place", "model", "walker", "locomotion", "ragdoll"], Vec3::Y * 0.9);
            let floor = add(&["place", "body"], Vec3::Y * -0.5);
            let shape = Value::Text(world.texts.put("humanoid seed=5"));
            for (e, part, field, value) in [
                (floor, "body", "half", Value::Vec3(Vec3::new(30.0, 0.5, 30.0))), (floor, "body", "shape", Value::U32(1)), (floor, "body", "kind", Value::U32(0)),
                (who, "model", "shape", shape), (who, "ragdoll", "rises", Value::F32(0.4)),
            ] {
                world.set(e, part, field, &value).unwrap();
            }
            let (pool, dt) = (Pool::new(1), 1.0 / 60.0);
            let library = aero_render::Library::default();
            let figures = crate::physics::Figures::default();
            let physics = Physics::new(library.clone(), Floor::default(), aero_game::Hits::default(), crate::interface::SharedImpacts::default());
            let mut earlier: Vec<Box<dyn System>> = vec![Box::new(physics.with_figures(figures.clone())), Box::new(Agility::new(None, "../../motions".into()))];
            let mut show = crate::animation::Playback::with_waits(library, true, "../../motions".into()).with_figures(figures);
            let mut did = Vec::new();
            let mut lowest = f32::MAX;
            for i in 0..500 {
                if i == 30 {
                    let way = if back { Vec3::Z } else { -Vec3::Z };
                    for (field, value) in [("velocity", Value::Vec3(way * 3.0)), ("spin", Value::Vec3(Vec3::Y.cross(way) * 3.0)), ("active", Value::U32(1))] {
                        world.set(who, "ragdoll", field, &value).unwrap();
                    }
                }
                for k in 0..earlier.len() {
                    let (before, now) = earlier.split_at_mut(k);
                    now[0].step(&mut world, &Around::after(before, &pool, dt));
                }
                show.step(&mut world, &Around::after(&earlier, &pool, dt));
                lowest = lowest.min(row_of::<Place>(&world, who.index).unwrap().position.y);
                let name = row_of::<Agile>(&world, who.index).map_or(String::new(), |a| world.texts.get(a.doing).to_string());
                if !name.is_empty() && did.last() != Some(&name) {
                    did.push(name);
                }
            }
            let (at, walker) = (row_of::<Place>(&world, who.index).unwrap(), row_of::<Walker>(&world, who.index).unwrap());
            assert_eq!(did, [if back { "up_back" } else { "up_front" }]);
            assert!(lowest < 0.35 && (at.position.y - 0.9).abs() < 0.05 && (at.rotation * Vec3::Y).y > 0.99, "{lowest} {:?}", at.position);
            assert!(walker.flying == 0 && walker.grounded == 1 && row_of::<Agile>(&world, who.index).is_none());
        }
    }
}
