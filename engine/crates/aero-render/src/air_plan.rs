//! Where smoke is, and what happened to it in each tick. Pictures come at their own times, and the GPU catches up then.
use crate::data::LightData;
use aero_math::{Aabb, Quat, Vec3};
use aero_script::Smoke;
use aero_world::Entity;
use std::collections::VecDeque;

/// Something that air flows around. Matches `Solid` in `shaders/render/air.glsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Solid {
    pub turn: Quat,
    pub at: Vec3,
    /// 0 box, 1 sphere, 2 capsule, 3 cylinder, or 4: a triangle with corners `at`, `half` and `velocity`.
    pub kind: u32,
    /// For round ones X is the radius and Y half of the whole height.
    pub half: Vec3,
    pub pad: f32,
    pub velocity: Vec3,
    pub pad2: f32,
    pub spin: Vec3,
    pub pad3: f32,
}

impl Solid {
    pub fn capsule(at: Vec3, radius: f32, half_height: f32, velocity: Vec3) -> Solid {
        let half = Vec3::new(radius, half_height, radius);
        Solid { turn: Quat::IDENTITY, at, kind: 2, half, pad: 0.0, velocity, pad2: 0.0, spin: Vec3::ZERO, pad3: 0.0 }
    }

    pub(crate) fn bounds(&self) -> Aabb {
        match self.kind {
            4 => Aabb::of(&[self.at, self.half, self.velocity]),
            1 => Aabb::around(self.at, Vec3::splat(self.half.x)),
            _ => {
                let (t, h) = (self.turn, self.half);
                Aabb::around(self.at, (t * (Vec3::X * h.x)).abs() + (t * (Vec3::Y * h.y)).abs() + (t * (Vec3::Z * h.z)).abs())
            }
        }
    }
}


/// An explosion.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Boom {
    pub at: Vec3,
    pub power: f32,
    pub since: f64,
    /// Goes up with each one.
    pub number: u64,
    /// Of an `effect`: it pushes nothing and leaves no soot.
    pub is_look: bool,
    /// Whether a box shows its fire and smoke. If all boxes are taken elsewhere, flat pictures have to do.
    pub is_in_air: bool,
}

/// An `effect` that is an explosion.
#[derive(Clone, Copy, Debug)]
pub struct ShowBoom {
    pub entity: Entity,
    pub burst: u32,
    pub at: Vec3,
    pub size: f32,
}

/// What moved in a box at some time.
pub(crate) struct Moment {
    pub time: f64,
    pub moving: Vec<Solid>,
}

/// A box of air in which smoke flows.
pub(crate) struct AirBox {
    pub id: u32,
    /// Whose `smoke` it is, or none for one that explosions brought.
    pub owner: Option<Entity>,
    pub look: Smoke,
    pub corner: Vec3,
    pub cell: f32,
    pub size: [u32; 3],
    pub since: f64,
    /// When nothing is left of it.
    pub until: f64,
    pub still: Vec<Solid>,
    /// Goes up when `still` has changed.
    pub changes: u32,
    /// Since the last picture.
    pub moments: VecDeque<Moment>,
}

/// Seconds that explosions are remembered, for pictures that come late.
const REMEMBERS: f64 = 5.0;
/// Ticks that are kept for the next picture, and things that move in all of them.
const MOMENTS: usize = 240;
const MOVING: usize = 200_000;
/// Cells for speed in a box of usual detail.
const CELLS: f32 = 90_000.0;
/// Boxes of explosions at the same time. More explosions share them.
const BLAST_BOXES: usize = 6;
pub const MOST: usize = 8;
/// Seconds that the smoke of an explosion stays.
const BLAST_LASTS: f64 = 14.0;

/// How far the fire of an `effect` of size 1 goes.
const SHOW_FIRE: f32 = 3.2;

fn is_same_place(boom: &Boom, at: Vec3, power: f32) -> bool {
    boom.at.distance(at) < (fireball(boom.power.max(power)) * 1.5).max(2.5)
}

fn root3(x: f32) -> f32 {
    aero_math::powf(x.max(1e-9), 1.0 / 3.0)
}

/// How far the fire of so many kilograms goes, in metres.
pub(crate) fn fireball(power: f32) -> f32 {
    1.7 * root3(power)
}

/// How many cells of which size fill the box.
fn grid(half: Vec3, detail: f32) -> ([u32; 3], f32) {
    let whole = half * 2.0;
    let mut cell = root3(whole.x * whole.y * whole.z / (CELLS * detail)).max(0.04);
    loop {
        // Blocks of 8, as the shaders' groups.
        let size = whole.to_array().map(|w| ((w / cell / 8.0 - 0.01).ceil().max(1.0) as u32) * 8);
        if size.iter().all(|n| *n <= 160) && (size[0] * size[1] * size[2]) as f32 <= CELLS * detail * 1.6 + 4096.0 {
            return (size, cell);
        }
        cell *= 1.05;
    }
}



impl AirBox {
    fn new(id: u32, owner: Option<Entity>, look: Smoke, middle: Vec3, since: f64) -> AirBox {
        let (size, cell) = grid(look.half, look.detail);
        let half = Vec3::new(size[0] as f32, size[1] as f32, size[2] as f32) * (cell * 0.5);
        // The bottom is one cell lower than asked for, so that the floor holds the smoke, and the middle stays.
        let corner = Vec3::new(middle.x - half.x, middle.y - look.half.y - cell, middle.z - half.z);
        AirBox { id, owner, look, corner, cell, size, since, until: f64::MAX, still: Vec::new(), changes: 1, moments: VecDeque::new() }
    }

    pub fn far(&self) -> Vec3 {
        self.corner + Vec3::new(self.size[0] as f32, self.size[1] as f32, self.size[2] as f32) * self.cell
    }

    pub fn bounds(&self) -> Aabb {
        Aabb { min: self.corner, max: self.far() }
    }

    pub fn holds(&self, at: Vec3, room: f32) -> bool {
        let (a, b) = (at - self.corner, self.far() - at);
        a.min_element().min(b.min_element()) > room
    }
}

#[derive(Default)]
pub struct AirPlan {
    pub(crate) boxes: Vec<AirBox>,
    pub(crate) booms: Vec<Boom>,
    next: u32,
    time: f64,
    /// Which `effect`s have already gone off, and when.
    shown: Vec<(Entity, u32, f64)>,
    ticked: f64,
    last_boom: u64,
    /// What the GPU can do: 0 is usual, and 1 makes the smoke of explosions finer.
    pub power: f32,
    /// How much less of it blasts leave, as `look.dust` says: 0 is all.
    pub less: f32,
    /// Where the last picture was seen from.
    pub(crate) eye: Vec3,
}

impl AirPlan {
    /// After each tick: explosions of this tick with their power, and what is solid in a box. That is what never moves,
    /// and what may.
    pub fn tick(&mut self, smokes: &[(Entity, Smoke, Vec3)], shows: &[ShowBoom], now: f64, blasts: impl Iterator<Item = (Vec3, f32)>, solids: impl Fn(&Aabb) -> (Vec<Solid>, Vec<Solid>)) {
        self.sync(smokes, now);
        for (at, power) in blasts {
            // Whoever made an effect for this blast by hand gets one explosion, not two.
            self.booms.retain(|b| !(b.is_look && is_same_place(b, at, power)));
            self.add_boom(at, power, now, false);
        }
        self.show(shows, now);
        self.for_booms(now);
        for b in &mut self.boxes {
            let (still, moving) = solids(&b.bounds());
            if still != b.still {
                b.still = still;
                b.changes += 1;
            }
            b.moments.push_back(Moment { time: now, moving });
            while b.moments.len() > MOMENTS || (b.moments.len() > 1 && b.moments.iter().map(|m| m.moving.len()).sum::<usize>() > MOVING) {
                b.moments.pop_front();
            }
        }
    }

    fn add_boom(&mut self, at: Vec3, power: f32, now: f64, is_look: bool) {
        self.last_boom += 1;
        self.booms.push(Boom { at, power, since: now, number: self.last_boom, is_look, is_in_air: false });
    }

    /// Lets each `effect` go off when it is new, or when its `burst` was changed.
    fn show(&mut self, shows: &[ShowBoom], now: f64) {
        if now <= self.ticked {
            // Back in time: what went off later has not yet done so.
            self.shown.retain(|s| s.2 < now);
        }
        self.ticked = now;
        self.shown.retain(|s| shows.iter().any(|o| o.entity == s.0));
        for one in shows {
            match self.shown.iter_mut().find(|s| s.0 == one.entity) {
                Some(s) if s.1 == one.burst => continue,
                Some(s) => (s.1, s.2) = (one.burst, now),
                None => self.shown.push((one.entity, one.burst, now)),
            }
            let size = one.size.clamp(0.05, 100.0) * (SHOW_FIRE / 1.7);
            let power = size * size * size;
            if one.at.is_finite() && !self.booms.iter().any(|b| !b.is_look && is_same_place(b, one.at, power)) {
                self.add_boom(one.at, power, now, true);
            }
        }
    }

    /// The explosions of the last tick, with their power.
    pub fn booms_now(&self) -> impl Iterator<Item = (Vec3, f32)> + '_ {
        self.booms.iter().filter(|b| b.since == self.time && !b.is_look).map(|b| (b.at, b.power))
    }

    /// Another game, or another time in it.
    pub fn clear(&mut self) {
        (self.boxes, self.booms) = (Vec::new(), Vec::new());
    }

    /// Which boxes there should be. Pictures ask too, since smoke may be added while time stands still.
    pub(crate) fn sync(&mut self, smokes: &[(Entity, Smoke, Vec3)], now: f64) {
        if now < self.time - 1e-6 {
            self.clear();
        }
        self.time = now;
        self.booms.retain(|b| now - b.since < REMEMBERS);
        self.boxes.retain_mut(|b| {
            let Some(owner) = b.owner else { return b.until > now };
            let Some((_, look, at)) = smokes.iter().find(|s| s.0 == owner) else { return false };
            let is_same = b.look.half == look.half && b.look.detail == look.detail;
            b.look = *look;
            // It may be moved a little without starting again.
            let middle = (b.corner + b.far()) * 0.5;
            let off = Vec3::new(at.x - middle.x, at.y - look.half.y - b.cell - b.corner.y, at.z - middle.z).abs();
            is_same && off.max_element() < b.cell
        });
        for (entity, look, at) in smokes {
            if self.boxes.len() < MOST && !self.boxes.iter().any(|b| b.owner == Some(*entity)) {
                self.next += 1;
                self.boxes.push(AirBox::new(self.next, Some(*entity), *look, *at, now));
            }
        }
    }

    /// Explosions bring smoke of their own if they are in nobody's box.
    fn for_booms(&mut self, now: f64) {
        loop {
            let mut lost: Vec<Boom> = Vec::new();
            for boom in self.booms.iter().filter(|b| b.power >= 0.02 && now - b.since < 0.01) {
                let room = fireball(boom.power);
                match self.boxes.iter_mut().find(|b| b.holds(boom.at + Vec3::Y * room, room * 0.8)) {
                    Some(b) if b.owner.is_none() => b.until = b.until.max(boom.since + BLAST_LASTS),
                    Some(_) => {}
                    None => lost.push(*boom),
                }
            }
            let eye = self.eye;
            let looks = |b: &Boom| fireball(b.power) / (b.at.distance(eye) + 5.0);
            let Some(first) = lost.iter().copied().max_by(|a, b| looks(a).total_cmp(&looks(b))) else { break };
            let others = self.boxes.iter().filter(|b| b.owner.is_none()).count();
            if self.boxes.len() >= MOST || others >= BLAST_BOXES {
                break;
            }
            self.make_room(first, lost, now, others);
        }
        for boom in self.booms.iter_mut().filter(|b| now - b.since < 0.01) {
            let fire = fireball(boom.power);
            boom.is_in_air = self.boxes.iter().any(|b| b.holds(boom.at + Vec3::Y * (fire * 0.5), -0.2 * fire));
        }
    }

    fn make_room(&mut self, first: Boom, mut lost: Vec<Boom>, now: f64, others: usize) {
        // One box around the strongest and all that are near enough to it.
        let reach = |b: &Boom| fireball(b.power) * 3.2;
        let mut bounds = Aabb::around(first.at, Vec3::splat(reach(&first)));
        let most = (reach(&first) * 5.0).max(40.0);
        lost.sort_by(|a, b| a.at.distance(first.at).total_cmp(&b.at.distance(first.at)));
        let mut low = first.at.y;
        for boom in &lost {
            let wider = bounds.join(Aabb::around(boom.at, Vec3::splat(reach(boom))));
            if (wider.max - wider.min).max_element() <= most {
                bounds = wider;
                low = low.min(boom.at.y);
            }
        }
        let fire = fireball(first.power);
        // The ground isn't far below an explosion, and smoke rises.
        let (bottom, top) = (low - (fire * 0.8).min(4.0), bounds.max.y + fire * 1.6);
        let half = Vec3::new((bounds.max.x - bounds.min.x) * 0.5, (top - bottom) * 0.5, (bounds.max.z - bounds.min.z) * 0.5);
        let look = Smoke { half, color: Vec3::splat(0.55), lasts: 0.4 + 4.1 * (1.0 - self.less), dusty: 0.6 * (1.0 - self.less), detail: (1.0 + 3.0 * self.power) / (1 + others) as f32, ..Smoke::default() };
        self.next += 1;
        let middle = Vec3::new(bounds.center().x, bottom + half.y, bounds.center().z);
        let mut new = AirBox::new(self.next, None, look, middle, now - 1.0 / 60.0);
        new.until = now + BLAST_LASTS * (1.0 - 0.7 * self.less as f64);
        self.boxes.push(new);
    }

    /// Explosions light up what is around them.
    pub(crate) fn flashes(&self, now: f64) -> Vec<LightData> {
        let one = |b: &Boom| {
            let (size, age) = (root3(b.power), (now - b.since).max(0.0) as f32);
            let bright = (1.0 - age / (0.25 + 0.12 * size)).max(0.0);
            (bright > 0.0).then(|| LightData {
                position: b.at + Vec3::Y * (size * (0.5 + age)),
                reach: 18.0 * size,
                color: Vec3::new(1.0, 0.55, 0.22) * (900.0 * size * size * bright * bright),
                size: size * 0.7,
                forward: Vec3::Y,
                cone: -1.0,
            })
        };
        self.booms.iter().filter_map(one).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grids_fit_their_boxes() {
        for half in [Vec3::new(4.0, 2.0, 4.0), Vec3::new(40.0, 1.0, 40.0), Vec3::new(0.1, 0.1, 0.1), Vec3::new(500.0, 500.0, 500.0)] {
            for detail in [0.1, 1.0, 4.0] {
                let (size, cell) = grid(half, detail);
                assert!(size.iter().all(|n| *n % 8 == 0 && *n <= 160), "{size:?}");
                assert!(size.iter().zip((half * 2.0).to_array()).all(|(n, w)| *n as f32 * cell >= w * 0.98), "{size:?} {cell} {half:?}");
            }
        }
    }

    #[test]
    fn many_explosions_share_boxes_that_go_away() {
        let mut plan = AirPlan::default();
        let nothing = |_: &Aabb| (Vec::new(), Vec::new());
        let all = (0..80).map(|i| (Vec3::new((i % 10) as f32 * 4.0, 1.0, (i / 10) as f32 * 4.0), 3.0));
        plan.tick(&[], &[], 1.0, all, nothing);
        for tick in 1..10 {
            plan.tick(&[], &[], 1.0 + tick as f64 / 60.0, std::iter::empty(), nothing);
        }
        assert!(!plan.boxes.is_empty() && plan.boxes.len() <= BLAST_BOXES);
        assert_eq!(plan.boxes[0].moments.len(), 10);
        assert_eq!(plan.flashes(1.1).len(), 80);
        plan.tick(&[], &[], 20.0, std::iter::empty(), nothing);
        assert!(plan.boxes.is_empty() && plan.booms.is_empty());
    }

    #[test]
    fn effects_go_off_once() {
        let mut plan = AirPlan::default();
        let nothing = |_: &Aabb| (Vec::new(), Vec::new());
        let one = |index, burst, x| ShowBoom { entity: Entity { index, generation: 1 }, burst, at: Vec3::new(x, 1.0, 0.0), size: 1.0 };
        let mut count = |shows: &[ShowBoom], now: f64, blast: Option<(Vec3, f32)>| {
            let before = plan.last_boom;
            plan.tick(&[], shows, now, blast.into_iter(), nothing);
            assert!(plan.booms.iter().all(|b| b.is_in_air));
            plan.last_boom - before
        };
        assert_eq!(count(&[one(1, 0, 0.0)], 1.0, None), 1);
        assert_eq!(count(&[one(1, 0, 0.0)], 1.1, None), 0);
        assert_eq!(count(&[one(1, 1, 0.0)], 1.2, None), 1);
        // Back to where it was there, and to where it was not.
        assert_eq!(count(&[one(1, 0, 0.0)], 1.05, None), 1);
        assert_eq!(count(&[], 0.5, None), 0);
        assert_eq!(count(&[one(1, 0, 0.0)], 1.0, None), 1);
        // With a blast at the same place there is only that one.
        assert_eq!(count(&[one(1, 0, 0.0), one(2, 0, 30.0)], 2.0, Some((Vec3::new(30.0, 1.0, 0.0), 20.0))), 1);
        assert_eq!(plan.booms_now().count(), 1);
    }
}
