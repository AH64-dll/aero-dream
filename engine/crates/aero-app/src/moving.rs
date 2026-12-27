//! `moving`: things that turn, swing, bob and go along paths without a script.
use aero_game::{Around, System};
use aero_math::{sin, Quat, Vec3};
use aero_script::{row_of, rows, Component, Moving, Place};
use aero_world::{Entity, Value, World};
use std::collections::BTreeMap;

/// How finely a curve between two places is measured.
const FINE: usize = 12;
const ENDS: u32 = 0;
const AROUND: u32 = 1;

/// A smooth curve through places, and how long it is up to each of its small steps.
#[derive(Default, PartialEq)]
struct Way {
    places: Vec<Vec3>,
    is_round: bool,
    steps: Vec<(f32, Vec3)>,
}

/// Every path that something goes along, by its words.
#[derive(Default)]
pub(crate) struct Ways {
    known: BTreeMap<(String, bool), Way>,
}

impl Way {
    fn new(places: Vec<Vec3>, is_round: bool) -> Self {
        let mut way = Way { is_round, steps: Vec::new(), places };
        let count = way.places.len();
        let parts = if is_round { count } else { count.saturating_sub(1) };
        let mut long = 0.0;
        for i in 0..=parts * FINE {
            let at = way.curve(i as f32 / FINE as f32);
            long += way.steps.last().map_or(0.0, |s| (at - s.1).length());
            way.steps.push((long, at));
        }
        way
    }

    /// Whole numbers are its places.
    fn curve(&self, t: f32) -> Vec3 {
        let count = self.places.len() as isize;
        let part = (t as isize).min(if self.is_round { count } else { count - 2 }.max(0));
        let t = t - part as f32;
        let get = |i: isize| {
            if self.is_round {
                return self.places[i.rem_euclid(count) as usize];
            }
            // Beyond its ends it goes on straight.
            match i {
                -1 if count > 1 => self.places[0] * 2.0 - self.places[1],
                i if i >= count && count > 1 => self.places[count as usize - 1] * 2.0 - self.places[count as usize - 2],
                i => self.places[i.clamp(0, count - 1) as usize],
            }
        };
        let (a, b, c, d) = (get(part - 1), get(part), get(part + 1), get(part + 2));
        let (t2, t3) = (t * t, t * t * t);
        (b * 2.0 + (c - a) * t + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t2 + (b * 3.0 - a - c * 3.0 + d) * t3) * 0.5
    }

    fn long(&self) -> f32 {
        self.steps.last().map_or(0.0, |s| s.0)
    }

    fn at(&self, gone: f32) -> Vec3 {
        let long = self.long();
        let gone = if self.is_round && long > 0.0 { gone.rem_euclid(long) } else { gone.clamp(0.0, long) };
        let next = self.steps.partition_point(|s| s.0 < gone).clamp(1, self.steps.len().max(2) - 1);
        let (Some(a), Some(b)) = (self.steps.get(next - 1), self.steps.get(next)) else { return self.places[0] };
        a.1 + (b.1 - a.1) * ((gone - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0)
    }
}

/// `way` is way, way-1, way-2 and so on, whichever are there. Otherwise the numbers are written down.
fn places(world: &World, words: &str) -> Vec<Vec3> {
    if words.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.') {
        let number = |w: &str| w.trim().parse::<f32>().ok().filter(|v| v.is_finite());
        return words
            .split_whitespace()
            .filter_map(|p| {
                let mut p = p.split(',').map(number);
                Some(Vec3::new(p.next()??, p.next()??, p.next()??))
            })
            .collect();
    }
    let at = |name: &str| Some(aero_script::placed(world, world.find(name).ok()?.index)?.position);
    at(words).into_iter().chain((1..).map_while(|i| at(&format!("{words}-{i}")))).collect()
}

/// Each axis at its own moment, or a thing that rocks about two of them would only go along a line.
fn swing(far: Vec3, time: f32, every: f32) -> Vec3 {
    let turn = time / every.max(0.02) * aero_math::TAU;
    Vec3::new(far.x * sin(turn), far.y * sin(turn + if far.x != 0.0 { 1.9 } else { 0.0 }), far.z * sin(turn + if far.x != 0.0 { 1.3 } else { 0.0 }))
}

fn turned(degrees: Vec3) -> Quat {
    let r = degrees * (aero_math::PI / 180.0);
    Quat::from_axis_angle(Vec3::Y, r.y) * Quat::from_axis_angle(Vec3::X, r.x) * Quat::from_axis_angle(Vec3::Z, r.z)
}

/// Where it is a moment later.
fn step(m: &mut Moving, place: &Place, way: Option<&Way>, dt: f32) -> (Vec3, Quat) {
    let is_new = m.time == 0.0;
    let (was, now) = (m.time, m.time + dt);
    // A small number stays exact. Whole swings can go, and what waits or starts softly has done that by then.
    let many = m.every.max(0.02) * (8.0 / m.every.max(0.02)).ceil();
    m.time = if now > m.wait + m.soft + many * 2.0 { now - many } else { now };
    let rocks = m.rock != Vec3::ZERO;
    // What it swung before comes off first, so that whoever puts it elsewhere meanwhile keeps their place.
    let mut turn = if rocks { place.rotation * turned(swing(m.rock, was, m.every)).conjugate() } else { place.rotation };
    let mut at = place.position;
    let bob = swing(m.bob, now, m.every);
    match way {
        None => at += bob - swing(m.bob, was, m.every),
        Some(way) => {
            let long = way.long();
            let since = (now - m.wait).max(0.0);
            let mut quick = m.speed;
            if m.soft > 0.0 {
                quick *= (since / m.soft).min(1.0);
                if m.rounds != AROUND {
                    // It slows down as evenly as it got quicker, and gets there.
                    let left = if m.rounds == ENDS { long - m.gone } else { long - m.gone.rem_euclid(long.max(1e-3)) };
                    let far = m.speed * m.soft * 0.5;
                    quick = quick.min(m.speed * (left / far.max(1e-4)).max(0.0).sqrt().max(0.02));
                }
            }
            if since > 0.0 {
                m.gone += quick * dt;
            }
            if m.rounds == ENDS {
                m.gone = m.gone.min(long);
            }
            let folded = |gone: f32| {
                if m.rounds < 2 || long <= 0.0 {
                    return (gone, 1.0);
                }
                let there = gone.rem_euclid(long * 2.0);
                if there > long { (long * 2.0 - there, -1.0) } else { (there, 1.0) }
            };
            let (gone, sign) = folded(m.gone);
            at = way.at(gone) + bob;
            if m.face == 1 && long > 0.0 {
                let near = (m.speed * 0.12).clamp(long * 0.002, long * 0.1);
                let (before, here, after) = (way.at(gone - near * sign), way.at(gone), way.at(gone + near * sign));
                let ahead = after - before;
                if ahead.length() > 1e-5 {
                    let (a, b) = ((here - before).normalize_or(ahead), (after - here).normalize_or(ahead));
                    // How sharp the curve is at this speed tells how far it leans.
                    let curve = (a.x * b.z - a.z * b.x) / near.max(1e-4);
                    let lean = aero_math::atan2(-curve * m.speed * m.speed * m.bank, 9.81).clamp(-1.2, 1.2);
                    let level = Vec3::new(ahead.x, 0.0, ahead.z).length() < ahead.length() * 1e-3;
                    let aim = Quat::look(ahead.normalize_or(-Vec3::Z), if level { Vec3::X } else { Vec3::Y }) * Quat::from_axis_angle(Vec3::Z, lean);
                    turn = if is_new { aim } else { turn.slerp(aim, 1.0 - aero_math::exp(-9.0 * dt)) };
                }
            }
        }
    }
    if m.spin != Vec3::ZERO {
        turn = turn * turned(m.spin * dt);
    }
    if rocks {
        turn = turn * turned(swing(m.rock, now, m.every));
    }
    (at, turn.normalize())
}

impl System for Ways {
    fn name(&self) -> &'static str {
        "moving"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let (ids, all) = rows::<Moving>(world);
        if ids.is_empty() {
            return;
        }
        let all: Vec<(Entity, Moving)> = ids.iter().zip(all).filter(|m| m.1.on == 1).filter_map(|(i, m)| Some((world.entity(*i)?, *m))).collect();
        let mut fresh: Vec<(String, bool)> = Vec::new();
        for (e, mut m) in all {
            let Some(place) = row_of::<Place>(world, e.index).copied() else { continue };
            let key = (world.texts.get(m.path).to_string(), m.rounds == AROUND);
            if !key.0.is_empty() && !fresh.contains(&key) {
                // Its places may move, too.
                let found = places(world, &key.0);
                if self.known.get(&key).is_none_or(|w| w.places != found) {
                    self.known.insert(key.clone(), Way::new(found, key.1));
                }
                fresh.push(key.clone());
            }
            let way = self.known.get(&key).filter(|w| !key.0.is_empty() && !w.places.is_empty());
            let (at, turn) = step(&mut m, &place, way, around.dt);
            // It fails only if a script took the component away in the meantime.
            if at != place.position {
                let _ = world.set(e, Place::NAME, "position", &Value::Vec3(at));
            }
            if turn != place.rotation {
                let _ = world.set(e, Place::NAME, "rotation", &Value::Quat(turn));
            }
            let _ = world.set(e, Moving::NAME, "time", &Value::F32(m.time));
            if way.is_some() {
                let _ = world.set(e, Moving::NAME, "gone", &Value::F32(m.gone));
            }
        }
        self.known.retain(|k, _| fresh.contains(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(m: &mut Moving, way: Option<&Way>, seconds: f32) -> Place {
        let mut place = Place::default();
        for _ in 0..(seconds * 60.0) as usize {
            (place.position, place.rotation) = step(m, &place, way, 1.0 / 60.0);
        }
        place
    }

    #[test]
    fn goes_and_comes_back() {
        let line = Way::new(vec![Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0), Vec3::new(8.0, 0.0, 0.0)], false);
        assert!((line.long() - 8.0).abs() < 1e-3);
        let mut m = Moving { speed: 2.0, rounds: 0, ..Default::default() };
        let half = run(&mut m, Some(&line), 2.0);
        assert!((half.position.x - 4.0).abs() < 0.05 && (half.rotation * -Vec3::Z).x > 0.99, "{half:?}");
        assert!((run(&mut m, Some(&line), 4.0).position.x - 8.0).abs() < 1e-3);
        let mut m = Moving { speed: 2.0, rounds: 2, ..Default::default() };
        assert!((run(&mut m, Some(&line), 6.0).position.x - 4.0).abs() < 0.05);
        let mut m = Moving { speed: 2.0, rounds: 0, soft: 1.0, ..Default::default() };
        assert!((run(&mut m, Some(&line), 7.0).position.x - 8.0).abs() < 0.02);
        // Swinging and bobbing for whole rounds ends where it began.
        let mut m = Moving { rock: Vec3::new(10.0, 0.0, 20.0), bob: Vec3::Y, every: 2.0, ..Default::default() };
        let back = run(&mut m, None, 300.0);
        assert!(back.position.length() < 0.06 && back.rotation.w > 0.999 && m.time < 20.0, "{back:?}");
        let circle = Way::new(vec![Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z], true);
        assert!((circle.at(circle.long()) - Vec3::X).length() < 1e-3 && (5.6..6.4).contains(&circle.long()));
    }
}
