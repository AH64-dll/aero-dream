//! How an animal gets up: it rolls onto its belly, folds its legs below it, and pushes itself up, front first. Its bones
//! keep their lengths, and it always touches the ground.
use aero_math::{Quat, Vec3};
use aero_physics::{BeastBuild, RagdollBone, Shape, BEAST_BODIES};

/// How long it takes, in seconds.
pub const RISING: f32 = 1.3;

/// What a body has to know to stay joined to the one it hangs on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Limb {
    /// Where it hangs on the one before it, when standing at the origin and looking along -Z.
    pub joint: Vec3,
    /// From its middle to where its round ends begin, and how thick these are.
    pub half: f32,
    pub radius: f32,
}

impl Limb {
    pub fn of(bone: &RagdollBone) -> Limb {
        let (half, radius) = match bone.shape {
            Shape::Capsule { half_height, radius } => (half_height, radius),
            _ => (0.0, 0.0),
        };
        Limb { joint: bone.joint_anchor, half, radius }
    }
}

type Pose = (Vec3, Quat);

/// From where to where somebody gets up.
pub struct Rise<'a> {
    pub from: &'a [Pose],
    pub to: &'a [Pose],
    pub limbs: &'a [Limb],
    /// The ground between its feet, and how it will be turned.
    pub ground: Vec3,
    pub turn: Quat,
}

/// Forward, for the upper, lower and last bone of a leg that is folded below the belly, in radians. Each counts from the
/// ground's upright.
const FOLDED: [[f32; 3]; 2] = [[-0.6, 1.1, -1.2], [1.15, -0.75, 0.85]];

/// From 0 to 1 while `t` goes from `a` to `b`, softly.
fn soft(t: f32, a: f32, b: f32) -> f32 {
    let k = ((t - a) / (b - a)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

impl Rise<'_> {
    /// Whether this is an animal, with all that has to be known about it.
    pub fn fits(&self) -> bool {
        [self.from.len(), self.to.len(), self.limbs.len()] == [BEAST_BODIES; 3]
    }

    /// Where all its bodies are after this part of the time, from 0 to 1. Only for what `fits`.
    pub fn at(&self, t: f32, out: &mut [Pose]) {
        let (rolled, ends) = (soft(t, 0.0, 0.5), soft(t, 0.8, 1.0));
        let mut turns = [Quat::IDENTITY; BEAST_BODIES];
        for (i, turn) in turns.iter_mut().enumerate() {
            let stands = self.to[i].1;
            let (folded, unfolds) = match i {
                4..=15 => {
                    let (is_hind, part) = ((i >= 10) as usize, (i - 4) % 3);
                    let way = self.turn * Quat::from_axis_angle(Vec3::X, FOLDED[is_hind][part]) * self.turn.conjugate();
                    // The hind legs follow a little later.
                    let later = is_hind as f32 * 0.12;
                    (way * stands, soft(t, 0.35 + later, 0.85 + later))
                }
                _ => (stands, 1.0),
            };
            *turn = self.from[i].1.slerp(folded, rolled).slerp(stands, unfolds * rolled).normalize();
        }
        // Whichever end has the longer legs in this moment is higher.
        let level = self.joined(&turns);
        let [front, hind] = [4..10, 10..16].map(|legs| self.lowest(&level, legs));
        let along = (self.limbs[4].joint.z - self.limbs[10].joint.z).abs().max(0.01);
        let tilt = aero_math::atan2(hind - front, along).clamp(-0.6, 0.6) * rolled * (1.0 - ends);
        let tilt = self.turn * Quat::from_axis_angle(Vec3::X, tilt) * self.turn.conjugate();
        for i in [0, 1, 2, 3, 16] {
            turns[i] = (tilt * turns[i]).normalize();
        }
        let posed = self.joined(&turns);
        let low = self.lowest(&posed, 0..16);
        // It lies where it lay, stands where it will stand, and in between its lowest part is on the ground.
        let flat = soft(t, 0.0, 0.9);
        let (start, end) = (self.from[0].0, self.to[0].0);
        let touching = self.ground.y - low;
        let height = start.y + (touching - start.y) * rolled;
        let height = height + (end.y - height) * ends;
        let root = Vec3::new(start.x + (end.x - start.x) * flat, height, start.z + (end.z - start.z) * flat);
        // What joints had come apart by in the fall closes softly.
        let begins = 1.0 - rolled;
        let lay = if begins > 0.0 { self.joined(&std::array::from_fn(|i| self.from[i].1)) } else { posed };
        for (i, pose) in out.iter_mut().enumerate().take(BEAST_BODIES) {
            let gap = (self.from[i].0 - start - lay[i].0) * begins;
            *pose = (root + posed[i].0 + gap, turns[i]);
        }
    }

    /// Where the bodies are, seen from the first, when they are turned like this and all joints are closed.
    fn joined(&self, turns: &[Quat; BEAST_BODIES]) -> [Pose; BEAST_BODIES] {
        let mut out = [(Vec3::ZERO, Quat::IDENTITY); BEAST_BODIES];
        out[0].1 = turns[0];
        for i in 1..BEAST_BODIES {
            let Some(above) = BeastBuild::above(i) else { continue };
            // From the middle of either body to the joint, as in the standing one.
            let joint = self.ground + self.turn * self.limbs[i].joint;
            let from = |body: usize| turns[body] * (self.to[body].1.conjugate() * (joint - self.to[body].0));
            out[i] = (out[above].0 + from(above) - from(i), turns[i]);
        }
        out
    }

    /// How low the lowest of these bodies reaches.
    fn lowest(&self, poses: &[Pose; BEAST_BODIES], which: std::ops::Range<usize>) -> f32 {
        which.fold(f32::MAX, |low, i| {
            let up = (poses[i].1 * Vec3::Y).y.abs() * self.limbs[i].half + self.limbs[i].radius;
            low.min(poses[i].0.y - up)
        })
    }
}
