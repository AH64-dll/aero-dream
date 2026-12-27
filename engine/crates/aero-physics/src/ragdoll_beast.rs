//! The bodies that an animal on four legs falls with.
use crate::ragdoll::{Build, Ragdoll, RagdollBone};
use crate::shape::Shape;
use aero_math::{Quat, Vec3, PI};

/// Rump, ribs, neck and head, then `upper lower cannon` of the front left, front right, hind left and hind right leg,
/// and the tail.
pub const BEAST_BODIES: usize = 17;

const DENSITY: f32 = 800.0;

/// How an animal is built that stands on y = 0 and looks along -Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeastBuild {
    /// Where each body hangs on the one before it.
    pub joints: [Vec3; BEAST_BODIES],
    /// From where to where each body goes, and how thick it is.
    pub ends: [[Vec3; 2]; BEAST_BODIES],
    pub radii: [f32; BEAST_BODIES],
    /// From 0 for a horse to 1 for a cat.
    pub limber: f32,
}

/// Whoever can fall.
#[derive(Clone, Copy, Debug)]
pub enum Frame {
    Person(Build),
    Beast(BeastBuild),
}

impl Default for Frame {
    fn default() -> Frame {
        Frame::Person(Build::default())
    }
}

impl Frame {
    /// The bodies, times `scale`.
    pub fn bodies(&self, scale: f32) -> Vec<RagdollBone> {
        match self {
            Frame::Person(build) => Ragdoll::humanoid(build, scale),
            Frame::Beast(build) => build.bodies(scale),
        }
    }
}

impl BeastBuild {
    /// What body `i` hangs on.
    pub fn above(i: usize) -> Option<usize> {
        match i {
            0 => None,
            1..=3 => Some(i - 1),
            16 => Some(0),
            _ if (i - 4) % 3 > 0 => Some(i - 1),
            _ => Some(if i < 10 { 1 } else { 0 }),
        }
    }

    fn bodies(&self, scale: f32) -> Vec<RagdollBone> {
        const NAMES: [&str; BEAST_BODIES] = [
            "rump", "ribs", "neck", "head", "fl_upper", "fl_lower", "fl_cannon", "fr_upper", "fr_lower", "fr_cannon", "bl_upper", "bl_lower",
            "bl_cannon", "br_upper", "br_lower", "br_cannon", "tail",
        ];
        let s = scale.max(0.1);
        let mut masses = [0.0f32; BEAST_BODIES];
        (0..BEAST_BODIES).map(|i| {
            let ([from, to], radius) = (self.ends[i], self.radii[i]);
            let along = to - from;
            let long = along.length();
            // Never so thick that nothing is left between the round ends.
            let radius = radius.min(long * 0.48).max(0.004);
            // Under a heavy trunk the joints of thin legs would come apart. Each has a share of what it hangs on.
            let volume = PI * radius * radius * (long - radius * 2.0 / 3.0);
            masses[i] = (DENSITY * volume).max(Self::above(i).map_or(0.0, |a| masses[a] * 0.3));
            let rest = ((from + to) * 0.5 - self.joints[i]).normalize_or(-Vec3::Y);
            // How far the middle of what a joint may do is from how it stands, forward, and how far it goes from there.
            let (forward, cone, twist, is_hinge) = match i {
                0 | 1 => (0.0, 0.16 + 0.40 * self.limber, 0.18 + 0.3 * self.limber, false),
                2 => (-0.35, 0.90 + 0.1 * self.limber, 0.5, false),
                3 => (0.0, 0.65, 0.5, false),
                16 => (0.0, 1.0, 0.6, false),
                _ => match (i >= 10, (i - 4) % 3) {
                    // Shoulder, elbow and wrist.
                    (false, 0) => (0.15, 0.70, 0.25, false),
                    (false, 1) => (0.62, 0.78, 0.12, true),
                    (false, _) => (-0.90, 1.00, 0.12, true),
                    // Hip, knee and heel.
                    (true, 0) => (0.20, 0.75, 0.25, false),
                    (true, 1) => (-0.45, 0.75, 0.12, true),
                    (true, _) => (0.45, 0.70, 0.12, true),
                },
            };
            RagdollBone {
                name: NAMES[i],
                parent: Self::above(i),
                shape: Shape::Capsule { half_height: (long * 0.5 - radius).max(0.004) * s, radius: radius * s },
                position: (from + to) * 0.5 * s,
                rotation: Quat::from_to(Vec3::Y, -along.normalize_or(-Vec3::Y)),
                joint_anchor: self.joints[i] * s,
                density: masses[i] / volume,
                middle: Quat::from_axis_angle(Vec3::X, forward) * rest,
                cone_limit: cone,
                twist_limit: twist,
                hinge: is_hinge.then_some(Vec3::X),
            }
        }).collect()
    }
}
