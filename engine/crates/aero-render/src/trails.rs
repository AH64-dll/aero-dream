//! Bands that fast things leave behind: blades, shots, tyres, magic. Matches `shaders/render/trail.glsl`.
use crate::camera::Eye;
use crate::scene::Scene;
use aero_math::Vec3;
use aero_script::Trail;
use aero_world::Entity;
use std::collections::BTreeMap;

/// Knots of one band. Longer ones have them further apart.
const MOST: f32 = 96.0;
/// Metres in one tick that only something that was put elsewhere makes.
const JUMP: f32 = 60.0;
/// Steps between two knots, as in the shader.
const STEPS: u32 = 4;

#[derive(Clone, Copy)]
struct Past {
    at: Vec3,
    across: Vec3,
    seconds: f64,
}

struct Band {
    entity: Entity,
    look: Trail,
    /// The oldest is first.
    past: Vec<Past>,
    is_there: bool,
}

/// Where things with a `trail` were. Whoever steps the world tells it in each tick.
#[derive(Default)]
pub struct TrailPlan {
    bands: BTreeMap<u32, Band>,
}

impl TrailPlan {
    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    pub fn clear(&mut self) {
        self.bands.clear();
    }

    /// Everything that leaves a band now: where it is, and its band's width as a way in the world.
    pub fn step(&mut self, all: impl Iterator<Item = (Entity, Trail, Vec3, Vec3)>, seconds: f64) {
        self.bands.values_mut().for_each(|b| b.is_there = false);
        for (entity, look, at, across) in all {
            let band = self.bands.entry(entity.index).or_insert_with(|| Band { entity, look, past: Vec::new(), is_there: true });
            if band.entity != entity || band.past.last().is_some_and(|p| (p.at - at).length() > JUMP || p.seconds >= seconds) {
                band.past.clear();
            }
            (band.entity, band.look, band.is_there) = (entity, look, true);
            // The newest knot goes with the thing until the next one is due.
            let gap = (look.seconds / MOST) as f64;
            let now = Past { at, across, seconds };
            let n = band.past.len();
            if n >= 2 && seconds - band.past[n - 2].seconds < gap {
                band.past[n - 1] = now;
            } else {
                band.past.push(now);
            }
        }
        self.bands.retain(|_, b| {
            let old = seconds - b.look.seconds as f64;
            // One that is too old stays, so that the end shrinks evenly.
            let gone = b.past.iter().take_while(|p| p.seconds < old).count().saturating_sub(b.is_there as usize);
            b.past.drain(..gone.min(b.past.len()));
            !b.past.is_empty()
        });
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Knot {
    pub at: Vec3,
    pub age: f32,
    pub across: Vec3,
    pub width: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct TrailPush {
    pub frame: u64,
    pub knots: u64,
    pub color: [f32; 4],
    pub count: u32,
    pub tail: f32,
}

/// One band of a picture: which of the knots are its own.
pub(crate) struct Drawn {
    pub first: u32,
    pub count: u32,
    pub color: [f32; 4],
    pub tail: f32,
    /// How far ahead of the camera it begins.
    pub far: f32,
}

impl Drawn {
    pub fn corners(&self) -> u32 {
        (self.count - 1) * STEPS * 6
    }
}

impl TrailPlan {
    /// The bands as they are between two ticks, from the newest knot to the oldest.
    pub(crate) fn collect(&self, scene: &Scene, eye: &Eye, part: f32, knots: &mut Vec<Knot>) -> Vec<Drawn> {
        let now = scene.seconds + (part as f64 - 1.0) * scene.dt as f64;
        let forward = eye.place.rotation * -Vec3::Z;
        let mut all = Vec::with_capacity(self.bands.len());
        for band in self.bands.values() {
            let (look, first) = (&band.look, knots.len());
            let width = if look.across == Vec3::ZERO { look.width } else { 0.0 };
            let mut knot = |p: &Past, at: Vec3, across: Vec3| {
                let age = ((now - p.seconds) as f32 / look.seconds.max(1e-3)).max(0.0);
                knots.push(Knot { at, age, across, width });
            };
            // The knot after `now` is only partly reached.
            let reached = band.past.partition_point(|p| p.seconds <= now);
            if let (Some(a), Some(b)) = (reached.checked_sub(1).map(|i| &band.past[i]), band.past.get(reached)) {
                let k = ((now - a.seconds) / (b.seconds - a.seconds)) as f32;
                knot(&Past { seconds: now, ..*b }, a.at.lerp(b.at, k), a.across.lerp(b.across, k));
            }
            band.past[..reached].iter().rev().for_each(|p| knot(p, p.at, p.across));
            let count = knots.len() - first;
            let is_still = knots[first..].windows(2).all(|w| w[0].at == w[1].at && w[0].across == w[1].across);
            if count < 2 || is_still {
                knots.truncate(first);
                continue;
            }
            let far = (knots[first].at - eye.place.position).dot(forward);
            all.push(Drawn { first: first as u32, count: count as u32, color: look.color.to_array(), tail: look.tail, far });
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_script::Component;

    fn run(plan: &mut TrailPlan, ticks: std::ops::Range<u32>, there: bool) {
        for t in ticks {
            let look = Trail { seconds: 0.5, ..Trail::start() };
            let one = (Entity { index: 3, generation: 1 }, look, Vec3::X * t as f32 * 0.1, Vec3::ZERO);
            plan.step(there.then_some(one).into_iter(), t as f64 / 60.0);
        }
    }

    #[test]
    fn a_band_is_as_long_as_its_time_and_outlives_what_left_it() {
        let mut plan = TrailPlan::default();
        run(&mut plan, 0..200, true);
        let past = &plan.bands[&3].past;
        assert!((30..=33).contains(&past.len()), "{}", past.len());
        run(&mut plan, 200..220, false);
        assert!((8..=12).contains(&plan.bands[&3].past.len()));
        run(&mut plan, 220..240, false);
        assert!(plan.is_empty());
    }

    #[test]
    fn jumps_and_steps_back_in_time_begin_again() {
        let mut plan = TrailPlan::default();
        run(&mut plan, 0..20, true);
        run(&mut plan, 5000..5002, true);
        assert_eq!(plan.bands[&3].past.len(), 2);
        run(&mut plan, 100..101, true);
        assert_eq!(plan.bands[&3].past.len(), 1);
    }
}
