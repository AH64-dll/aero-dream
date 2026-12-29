//! Hands that lie on things and hold them, wherever the rest of the body is. They go there and let go gradually, and
//! let go of what is too far away.
use crate::character::*;
use crate::matching::bend;
use crate::skeleton::{Pose, Skeleton};
use crate::sway::turned;
use aero_math::{exp, smoothstep, Affine, Quat, Vec3};

/// What a hand is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// Another number is another thing: the hand then goes over to it.
    pub what: u32,
    /// Where the middle of the palm is to be, in the world.
    pub at: Vec3,
    /// Where the palm looks. Nothing leaves the hand turned as it was.
    pub palm: Vec3,
    /// How far the fingers are closed, from 0 to 1.
    pub closed: f32,
}

/// Where a hand is on its way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    what: u32,
    /// From 0 to 1.
    holds: f32,
    at: Vec3,
    palm: Vec3,
    closed: f32,
    /// How far it is from there, since it came from something else.
    off: Vec3,
}

/// How many numbers a hand is in a file.
pub const HAND_WORDS: usize = 12;
/// How much further than an arm is long something may be until the hand has let go.
const TOO_FAR: f32 = 0.25;
const PER_SECOND: f32 = 4.5;
/// From the wrist to the middle of the palm, and from there to the skin.
const PALM: f32 = 0.085;
const THICK: f32 = 0.02;

const ARMS: [[usize; 4]; 2] = [[H_UPPER_ARM_L, H_FOREARM_L, H_HAND_L, H_FINGERS_L], [H_UPPER_ARM_R, H_FOREARM_R, H_HAND_R, H_FINGERS_R]];

impl Hand {
    pub fn is_idle(&self) -> bool {
        self.holds <= 0.0
    }

    pub fn words(&self) -> [f32; HAND_WORDS] {
        let ([ax, ay, az], [px, py, pz], [ox, oy, oz]) = (self.at.to_array(), self.palm.to_array(), self.off.to_array());
        [f32::from_bits(self.what), self.holds, ax, ay, az, px, py, pz, ox, oy, oz, self.closed]
    }

    pub fn from_words(w: [f32; HAND_WORDS]) -> Option<Hand> {
        let v = |i: usize| Vec3::new(w[i], w[i + 1], w[i + 2]);
        w[1..].iter().all(|v| v.is_finite()).then(|| Hand { what: w[0].to_bits(), holds: w[1].clamp(0.0, 1.0), at: v(2), palm: v(5), off: v(8), closed: w[11] })
    }

    /// Goes on by `dt`. `near` says from 0 to 1 how well it can be reached.
    fn go(&mut self, touch: Option<Touch>, near: f32, dt: f32) {
        self.off = self.off * exp(-9.0 * dt);
        if let Some(t) = touch {
            if self.holds <= 0.0 {
                self.off = Vec3::ZERO;
            } else if t.what != self.what {
                self.off += self.at - t.at;
            }
            (self.what, self.at, self.palm, self.closed) = (t.what, t.at, t.palm, t.closed);
        }
        let to = if touch.is_some() { near } else { 0.0 };
        let step = PER_SECOND * dt;
        self.holds += (to - self.holds).clamp(-step, step);
    }
}

// Fingers point up a wall or forward across a table. Both the trunk and
// the wrist need the same direction when judging the reach.
fn fingers_along(away: Vec3, normal: Vec3) -> Vec3 {
    let along = away.normalize_or(-Vec3::Z) * 0.5
        + if normal.y.abs() < 0.7 { Vec3::Y } else { -Vec3::Z };
    (along - normal * along.dot(normal)).normalize_or(Vec3::Y)
}

/// Leans the trunk over to what the arms would hardly reach. `model` has to be that of the pose, and is again afterwards.
pub fn lean_over(skeleton: &Skeleton, pose: &mut Pose, model: &mut [Affine], place: &Affine, hands: &[Hand; 2]) {
    let mut lean = Vec3::ZERO;
    for (hand, arm) in hands.iter().zip(ARMS).filter(|h| !h.0.is_idle()) {
        let away = place.inverse_point(hand.at + hand.off) - model[arm[0]].position;
        let bind = |bone: usize| skeleton.bind_model[bone].position;
        let long = (bind(arm[1]) - bind(arm[0])).length() + (bind(arm[2]) - bind(arm[1])).length();
        let normal = (place.rotation.conjugate() * hand.palm).normalize_or(Vec3::ZERO);
        // A flat palm doesn't extend the arm by a palm length. For a low wall
        // the wrist has to reach even farther down than the contact point.
        let angle = if normal.length_squared() > 0.5 {
            let wrist = away - fingers_along(away, normal) * PALM - normal * THICK;
            (wrist.length() / long - 0.92) * 1.9
        } else {
            (away.length() / (long + PALM) - 0.85) * 2.4
        };
        let angle = angle.clamp(0.0, 0.65) * smoothstep(0.0, 1.0, hand.holds);
        if angle > lean.length() {
            lean = Vec3::new(away.x, 0.0, away.z).normalize_or(Vec3::ZERO) * angle;
        }
    }
    let angle = lean.length();
    if angle < 1e-3 {
        return;
    }
    let part = Quat::from_axis_angle(Vec3::Y.cross(lean * (1.0 / angle)), angle * 0.5);
    let mut above = Quat::new(pose.rx[H_PELVIS], pose.ry[H_PELVIS], pose.rz[H_PELVIS], pose.rw[H_PELVIS]);
    // Whoever leans over still looks ahead.
    for (bone, turn) in [(H_TORSO, part), (H_CHEST, part), (H_NECK, part.conjugate())] {
        above = turned(pose, bone, above, turn);
    }
    skeleton.compute_model(pose, model);
}

/// Brings one hand to what it is on. `place` is that of the body. `model` has to be that of the pose, and is again afterwards.
pub fn lay_hand(skeleton: &Skeleton, pose: &mut Pose, model: &mut [Affine], place: &Affine, side: usize, touch: Option<Touch>, hand: &mut Hand, dt: f32) {
    if touch.is_none() && hand.is_idle() {
        return;
    }
    let arm = ARMS[side];
    let [upper, lower, wrist, fingers] = arm;
    let bind = |bone: usize| skeleton.bind_model[bone].position;
    let long = (bind(lower) - bind(upper)).length() + (bind(wrist) - bind(lower)).length();
    let shoulder = model[upper].position;
    let seen = |at: Vec3| place.inverse_point(at);
    let goal = |at: Vec3| {
        let away = seen(at) - shoulder;
        away - away.normalize_or(-Vec3::Y) * PALM
    };
    let near = touch.map_or(0.0, |t| 1.0 - ((goal(t.at).length() / long - 1.0) / TOO_FAR).clamp(0.0, 1.0));
    hand.go(touch, near, dt);
    let part = smoothstep(0.0, 1.0, hand.holds);
    if part < 1e-3 {
        return;
    }
    let at = seen(hand.at + hand.off);
    // How the hand is made: the way of its fingers, and where its palm looks, which is to the body when the arm hangs.
    let ahead = (bind(fingers) - bind(wrist)).normalize_or(-Vec3::Y);
    let inside = Vec3::X * if side == 0 { 1.0 } else { -1.0 };
    let inside = (inside - ahead * inside.dot(ahead)).normalize_or(Vec3::X);
    let own = model[wrist].rotation;
    let bound = skeleton.bind_model[wrist].rotation.conjugate();
    let (ahead, inside) = (bound * ahead, bound * inside);
    let mut turn = own;
    let look = (place.rotation.conjugate() * hand.palm).normalize_or(Vec3::ZERO);
    if look.length_squared() > 0.5 {
        // The fingers go on as the arm comes, but upwards on a wall and forwards on a table.
        let along = fingers_along(at - shoulder, look);
        let first = Quat::from_to(own * inside, look) * own;
        let now = first * ahead;
        let (c, s) = (now.dot(along), now.cross(along).dot(look));
        turn = (Quat::from_axis_angle(look, aero_math::atan2(s, c)) * first).normalize();
    }
    let turn = own.slerp(turn, part);
    let wrist_to = at - turn * ahead * PALM - look * THICK;
    let wrist_to = model[wrist].position.lerp(wrist_to, part);
    // Elbows hang down and a bit outwards.
    let elbow = Vec3::new(if side == 0 { -0.35 } else { 0.35 }, -1.0, 0.25) * (0.12 * part);
    bend(skeleton, pose, model, arm, Vec3::ZERO, wrist_to, (turn * own.conjugate()).normalize(), 0.0, elbow);
    let curl = |pose: &Pose, bone: usize| Quat::new(pose.rx[bone], pose.ry[bone], pose.rz[bone], pose.rw[bone]);
    let (before, thumb) = (curl(pose, fingers), curl(pose, fingers + 1));
    close_hand(pose, side, hand.closed);
    for (bone, before) in [(fingers, before), (fingers + 1, thumb)] {
        let q = before.slerp(curl(pose, bone), part);
        (pose.rx[bone], pose.ry[bone], pose.rz[bone], pose.rw[bone]) = (q.x, q.y, q.z, q.w);
    }
    skeleton.compute_model(pose, model);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_goes_there_lies_flat_and_lets_go() {
        let (skeleton, _) = humanoid_skeleton();
        let place = Affine { position: Vec3::new(3.0, 0.9, 1.0), rotation: Quat::from_axis_angle(Vec3::Y, 0.7), scale: Vec3::ONE };
        let mut model = vec![Affine::IDENTITY; skeleton.joint_count()];
        let wall = place.point(Vec3::new(0.2, 0.4, -0.45));
        let out = place.rotation * Vec3::Z;
        let touch = Touch { what: 7, at: wall, palm: -out, closed: 0.0 };
        let mut hand = Hand::default();
        let mut palm = |hand: &mut Hand, touch: Option<Touch>| {
            let mut pose = skeleton.rest_soa.clone();
            skeleton.compute_model(&pose, &mut model);
            lay_hand(&skeleton, &mut pose, &mut model, &place, 1, touch, hand, 1.0 / 60.0);
            let (wrist, tip) = (model[H_HAND_R].position, model[H_FINGERS_R].position);
            place.point(wrist + (tip - wrist).normalize_or(Vec3::Y) * PALM)
        };
        let start = palm(&mut hand, None);
        let mut last = start;
        for tick in 0..30 {
            let now = palm(&mut hand, Some(touch));
            assert!((now - last).length() < 0.09, "{} m in tick {tick}", (now - last).length());
            last = now;
        }
        // Its bones are a bit before the wall, or its skin would be inside.
        assert!((last - wall - out * THICK).length() < 0.01, "{last:?} {wall:?}");
        let saved = Hand::from_words(hand.words()).unwrap();
        assert_eq!(saved, hand);
        // Over to something else, without a jump.
        let other = Touch { what: 8, at: wall + Vec3::Y * 0.2, ..touch };
        let now = palm(&mut hand, Some(other));
        assert!((now - last).length() < 0.05, "{}", (now - last).length());
        (0..60).for_each(|_| last = palm(&mut hand, Some(other)));
        assert!((last - other.at - out * THICK).length() < 0.01);
        // What goes away is let go of.
        let far = Touch { at: other.at - out * 0.6, ..other };
        (0..40).for_each(|_| last = palm(&mut hand, Some(far)));
        assert!(hand.is_idle() && (last - start).length() < 1e-3);
    }
}
