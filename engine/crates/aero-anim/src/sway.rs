//! How a body gives way to blows, sudden stops and landings: two springs, one that leans the trunk and one that bends the
//! knees. Nothing is simulated while nothing happens.
use crate::character::*;
use crate::motions::heading_turn;
use crate::skeleton::Pose;
use aero_math::{exp, Quat, Vec3};

/// What a body knows of the last tick, and how far it is out of its pose.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sway {
    velocity: Vec3,
    is_known: bool,
    /// Where the chest leans to in the world, in radians, and how fast that changes.
    lean: Vec3,
    leaning: Vec3,
    /// How far the knees have given way, in metres.
    pub sink: f32,
    sinking: f32,
}

/// Radians a second for each metre a second of a blow.
const YIELDS: f32 = 1.1;
/// A blow harder than this isn't seen as harder.
const MOST: f32 = 7.0;
pub(crate) const WORDS: usize = 12;

/// One step of a spring that swings `quick` radians a second.
fn spring(at: Vec3, speed: Vec3, quick: f32, damping: f32, dt: f32) -> (Vec3, Vec3) {
    let speed = (speed - at * (quick * quick * dt)) * exp(-2.0 * damping * quick * dt);
    (at + speed * dt, speed)
}

impl Sway {
    /// What happened since the last tick. `jolt` is a blow, in metres a second. Whoever is `carried` moves by a plan, so
    /// that its changes of speed are no surprise.
    pub fn feel(&mut self, velocity: Vec3, wish: Vec3, jolt: Vec3, grounded: bool, carried: bool, dt: f32) {
        let before = std::mem::replace(&mut self.velocity, velocity);
        let mut blow = jolt;
        if std::mem::replace(&mut self.is_known, true) && !carried {
            let change = velocity - before;
            let level = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
            // What it wanted itself isn't a blow, and nobody is thrown at such a speed: it was put there.
            let is_wanted = level(velocity - wish).length() < 0.4;
            if !is_wanted && level(change).length() > 1.2 && change.length() < 40.0 {
                let is_stopped = level(change).dot(level(before)) < 0.0 && level(velocity).length() < level(before).length();
                // Against a wall the chest goes on, a push takes it along.
                blow = blow + level(change) * if is_stopped { -0.7 } else { 1.0 };
            }
            if grounded && before.y < -2.0 && velocity.y > before.y * 0.5 {
                let fall = -before.y;
                self.sinking += (fall * 0.7).min(8.0);
                blow = blow + level(velocity).normalize_or(Vec3::ZERO) * (fall * 0.25).min(2.0);
            }
        }
        if blow != Vec3::ZERO && blow.is_finite() {
            let hard = blow.length();
            self.leaning = self.leaning + blow * (YIELDS * hard.min(MOST) / hard);
            self.sinking += (blow.y * -0.3).max(0.0);
        }
        if self.is_still() {
            return;
        }
        (self.lean, self.leaning) = spring(self.lean, self.leaning, 10.5, 0.36, dt);
        let far = self.lean.length();
        if far > 0.6 {
            self.lean = self.lean * (0.6 / far);
        }
        let (sink, sinking) = spring(Vec3::Y * self.sink, Vec3::Y * self.sinking, 12.0, 0.6, dt);
        (self.sink, self.sinking) = (sink.y.clamp(-0.03, 0.38), sinking.y);
        if self.lean.length_squared() + self.leaning.length_squared() * 0.01 + self.sink * self.sink + self.sinking * self.sinking * 0.01 < 1e-6 {
            (self.lean, self.leaning, self.sink, self.sinking) = (Vec3::ZERO, Vec3::ZERO, 0.0, 0.0);
        }
    }

    fn is_still(&self) -> bool {
        self.lean == Vec3::ZERO && self.leaning == Vec3::ZERO && self.sink == 0.0 && self.sinking == 0.0
    }

    /// Bends the trunk, the head and the arms.
    pub fn bend(&self, heading: f32, pose: &mut Pose) {
        if self.is_still() {
            return;
        }
        let unturned = heading_turn(heading).conjugate();
        let (lean, leaning) = (unturned * self.lean, unturned * self.leaning);
        // Up goes towards where it leans.
        let tilt = |v: Vec3, part: f32| {
            let axis = Vec3::Y.cross(Vec3::new(v.x, 0.0, v.z)) * part;
            let angle = axis.length();
            if angle < 1e-5 { Quat::IDENTITY } else { Quat::from_axis_angle(axis * (1.0 / angle), angle) }
        };
        // The head stays behind, and then comes after.
        let late = lean * -0.35 - leaning * 0.045;
        let mut above = Quat::new(pose.rx[H_PELVIS], pose.ry[H_PELVIS], pose.rz[H_PELVIS], pose.rw[H_PELVIS]);
        let mut chest = above;
        for (bone, turn) in [(H_TORSO, tilt(lean, 0.5)), (H_CHEST, tilt(lean, 0.5)), (H_NECK, tilt(late, 0.5)), (H_HEAD, tilt(late, 0.5))] {
            above = turned(pose, bone, above, turn);
            if bone == H_CHEST {
                chest = above;
            }
        }
        // Arms go out for balance.
        let out = (lean.length() * 0.7 + self.sink.max(0.0) * 1.6).min(0.7);
        for (collar, arm, side) in [(H_COLLAR_L, H_UPPER_ARM_L, -1.0), (H_COLLAR_R, H_UPPER_ARM_R, 1.0)] {
            let above = chest * Quat::new(pose.rx[collar], pose.ry[collar], pose.rz[collar], pose.rw[collar]);
            turned(pose, arm, above, Quat::from_axis_angle(Vec3::Z, side * out) * tilt(leaning, -0.03));
        }
    }

    pub(crate) fn words(&self) -> [u32; WORDS] {
        let (v, l, s) = (self.velocity, self.lean, self.leaning);
        let mut out = [v.x, v.y, v.z, 0.0, l.x, l.y, l.z, s.x, s.y, s.z, self.sink, self.sinking].map(f32::to_bits);
        out[3] = self.is_known as u32;
        out
    }

    pub(crate) fn from_words(w: [u32; WORDS]) -> Option<Sway> {
        let v = w.map(f32::from_bits);
        v.iter().all(|v| v.is_finite()).then(|| Sway {
            velocity: Vec3::new(v[0], v[1], v[2]), is_known: w[3] == 1, lean: Vec3::new(v[4], v[5], v[6]),
            leaning: Vec3::new(v[7], v[8], v[9]), sink: v[10], sinking: v[11],
        })
    }
}

/// Turns a bone as seen from the body, and returns how it is turned there afterwards.
pub(crate) fn turned(pose: &mut Pose, bone: usize, above: Quat, by: Quat) -> Quat {
    let own = Quat::new(pose.rx[bone], pose.ry[bone], pose.rz[bone], pose.rw[bone]);
    let model = by * above * own;
    let q = (above.conjugate() * model).normalize();
    (pose.rx[bone], pose.ry[bone], pose.rz[bone], pose.rw[bone]) = (q.x, q.y, q.z, q.w);
    model
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::humanoid_skeleton;

    #[test]
    fn a_blow_bends_it_and_it_comes_back() {
        let (skeleton, _) = humanoid_skeleton();
        let head = |s: &Sway, heading: f32| {
            let mut pose = skeleton.rest_soa.clone();
            s.bend(heading, &mut pose);
            let mut model = vec![aero_math::Affine::IDENTITY; skeleton.joint_count()];
            skeleton.compute_model(&pose, &mut model);
            heading_turn(heading) * model[H_HEAD].position
        };
        let (rest, dt) = (head(&Sway::default(), 0.0), 1.0 / 60.0);
        for heading in [0.0, 1.0, 3.0] {
            let mut s = Sway::default();
            s.feel(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, true, false, dt);
            // Its own start and stop are no blows.
            s.feel(Vec3::Z * 4.0, Vec3::Z * 4.0, Vec3::ZERO, true, false, dt);
            s.feel(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, true, false, dt);
            assert!(s.is_still());
            let mut far = 0.0f32;
            for i in 0..150 {
                s.feel(Vec3::ZERO, Vec3::ZERO, if i == 0 { Vec3::X * 4.0 } else { Vec3::ZERO }, true, false, dt);
                far = far.max((head(&s, heading) - rest).x);
            }
            assert!(far > 0.04 && far < 0.2, "{far}");
            assert!(s.is_still(), "{s:?}");
        }
        // Against a wall the head goes on ahead, and after a fall the knees give way.
        let mut s = Sway::default();
        s.feel(Vec3::X * 5.0, Vec3::X * 5.0, Vec3::ZERO, true, false, dt);
        for _ in 0..6 {
            s.feel(Vec3::ZERO, Vec3::X * 5.0, Vec3::ZERO, true, false, dt);
        }
        assert!((head(&s, 0.0) - rest).x > 0.03);
        let mut s = Sway::default();
        s.feel(Vec3::Y * -6.0, Vec3::ZERO, Vec3::ZERO, false, false, dt);
        let mut deep = 0.0f32;
        for _ in 0..60 {
            s.feel(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, true, false, dt);
            deep = deep.max(s.sink);
        }
        assert!(deep > 0.1 && deep < 0.3, "{deep}");
        assert_eq!(Sway::from_words(s.words()), Some(s));
    }
}
