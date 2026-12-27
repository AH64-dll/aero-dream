//! Complete library of 20+ blendable procedural humanoid moves for games.
//! Standing moves plant feet cleanly at `y = -0.90`; one-shot moves report `looping = false`.
use crate::character::*;
use crate::skeleton::Pose;
use aero_math::{cos, sin, Quat, Vec3, PI, TAU};

#[inline]
fn sr(p: &mut Pose, j: usize, q: Quat) {
    let q = q.normalize();
    p.rx[j] = q.x;
    p.ry[j] = q.y;
    p.rz[j] = q.z;
    p.rw[j] = q.w;
}

#[inline]
fn yxz(yaw: f32, pitch: f32, roll: f32) -> Quat {
    (Quat::from_axis_angle(Vec3::Y, yaw)
        * Quat::from_axis_angle(Vec3::X, pitch)
        * Quat::from_axis_angle(Vec3::Z, roll))
    .normalize()
}

#[inline]
fn smooth01(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

#[inline]
fn drop_arms(p: &mut Pose, side_out: f32, elb: f32) {
    sr(p, H_UPPER_ARM_L, arm_rot_apose(false, 0.0, side_out));
    sr(p, H_UPPER_ARM_R, arm_rot_apose(true, 0.0, side_out));
    sr(p, H_FOREARM_L, elbow_rot_apose(false, elb));
    sr(p, H_FOREARM_R, elbow_rot_apose(true, elb));
}

/// Plants knees slightly bent and keeps both feet flat on `y = -0.90` for a given pelvis drop.
fn plant_legs_bent(p: &mut Pose, bend: f32, stance_yaw: f32) {
    let b = bend.clamp(0.0, 1.25);
    let hip = b * 0.52;
    let knee = -b * 1.04;
    let ankle = b * 0.52;
    let drop = 0.84 * (1.0 - cos(hip));
    p.py[H_PELVIS] -= drop;
    sr(p, H_THIGH_L, yxz(stance_yaw, hip, 0.04));
    sr(p, H_THIGH_R, yxz(-stance_yaw, hip, -0.04));
    sr(p, H_SHIN_L, Quat::from_axis_angle(Vec3::X, knee));
    sr(p, H_SHIN_R, Quat::from_axis_angle(Vec3::X, knee));
    sr(p, H_FOOT_L, Quat::from_axis_angle(Vec3::X, ankle));
    sr(p, H_FOOT_R, Quat::from_axis_angle(Vec3::X, ankle));
}

/// All canonical humanoid move names supported by `animator clip=NAME`.
pub const MOVE_NAMES: &[&str] = &[
    "idle", "idle1", "idle2", "idle3", "talk", "wave", "point", "sit", "ride", "crouch",
    "climb", "pickup", "push", "swim", "tread", "slash1", "slash2", "block", "shoot",
    "hit_front", "hit_back", "hit_left", "hit_right", "die1", "die2", "dance", "cheer",
];

fn norm_key(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        }
    }
    s
}

/// Returns `(duration_seconds, loops)` for a built-in humanoid move name, or `None` if unknown.
pub fn move_info(name: &str) -> Option<(f32, bool)> {
    match norm_key(name).as_str() {
        "idle" | "idle1" => Some((3.2, true)),
        "idle2" | "crossed" => Some((4.0, true)),
        "idle3" | "hip" | "relaxed" => Some((3.6, true)),
        "talk" | "speak" => Some((2.8, true)),
        "wave" => Some((1.6, true)),
        "point" => Some((1.8, true)),
        "sit" | "seated" => Some((3.0, true)),
        "ride" => Some((3.0, true)),
        "crouch" => Some((2.0, true)),
        "climb" | "ladder" => Some((1.4, true)),
        "pickup" | "pick" | "grab" => Some((1.3, false)),
        "push" => Some((1.6, true)),
        "swim" => Some((1.8, true)),
        "tread" => Some((2.0, true)),
        "slash1" | "strike" | "attack" | "swing" => Some((0.72, false)),
        "slash2" | "backhand" => Some((0.76, false)),
        "block" | "guard" => Some((1.5, true)),
        "shoot" | "aim" => Some((1.8, true)),
        "hitfront" | "hit" | "flinch" | "hurt" => Some((0.46, false)),
        "hitback" => Some((0.46, false)),
        "hitleft" => Some((0.46, false)),
        "hitright" => Some((0.46, false)),
        "die1" | "die" | "death" => Some((1.35, false)),
        "die2" | "deathforward" => Some((1.45, false)),
        "dance" => Some((2.0, true)),
        "cheer" => Some((1.8, true)),
        _ => None,
    }
}

/// Evaluates any built-in humanoid move into `pose` (starting from `rest_soa` before calling).
pub fn evaluate_move(name: &str, time: f32, pose: &mut Pose) -> bool {
    let is_known = write_move(name, time, pose);
    share_spine(pose);
    is_known
}

fn write_move(name: &str, time: f32, pose: &mut Pose) -> bool {
    let key = norm_key(name);
    let t = time;
    drop_arms(pose, 0.16, 0.24);

    match key.as_str() {
        // --- 3 distinct idles ---
        "idle" | "idle1" => {
            let b = sin(t * TAU / 3.2);
            let s = sin(t * TAU / 6.4);
            pose.px[H_PELVIS] += s * 0.016;
            sr(pose, H_PELVIS, yxz(0.04 * s, 0.0, 0.022 * s));
            sr(pose, H_TORSO, yxz(-0.04 * s, -0.022 * b, -0.02 * s));
            sr(pose, H_HEAD, yxz(0.06 * s, 0.018 * b, 0.0));
            pose.py[H_UPPER_ARM_L] += b * 0.005;
            pose.py[H_UPPER_ARM_R] += b * 0.005;
            drop_arms(pose, 0.15 + 0.018 * b, 0.24);
            sr(pose, H_FINGERS_L, Quat::from_axis_angle(Vec3::Z, 0.22));
            sr(pose, H_FINGERS_R, Quat::from_axis_angle(Vec3::Z, -0.22));
            true
        }
        "idle2" | "crossed" => {
            let scan = sin(t * TAU / 4.0);
            let b = sin(t * TAU / 2.0);
            sr(pose, H_PELVIS, yxz(0.08, 0.0, -0.03));
            sr(pose, H_TORSO, yxz(-0.08, -0.04 + b * 0.02, 0.02));
            sr(pose, H_HEAD, yxz(scan * 0.26, -0.03, 0.03 * scan));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.56, 0.22));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 1.48) * Quat::from_axis_angle(Vec3::Y, -0.65));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.50, 0.20));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 1.52) * Quat::from_axis_angle(Vec3::Y, 0.65));
            plant_legs_bent(pose, 0.12, 0.08);
            true
        }
        "idle3" | "hip" | "relaxed" => {
            let b = sin(t * TAU / 3.6);
            pose.px[H_PELVIS] += 0.038;
            sr(pose, H_PELVIS, yxz(-0.06, 0.0, -0.07));
            sr(pose, H_TORSO, yxz(0.06, -0.024 * b, 0.06));
            sr(pose, H_HEAD, yxz(-0.08, 0.02 * b, -0.05));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.16, 0.56));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 1.32));
            drop_arms_r(pose, 0.16, 0.24);
            sr(pose, H_THIGH_L, yxz(0.12, 0.10, 0.08));
            sr(pose, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -0.20));
            sr(pose, H_FOOT_L, Quat::from_axis_angle(Vec3::X, 0.10));
            true
        }

        // Upright in deep water: the legs go round one after the other, the hands press the water down and out.
        "tread" => {
            let (s, c) = (sin(t * TAU / 2.0), cos(t * TAU / 2.0));
            pose.py[H_PELVIS] += 0.02 * sin(t * TAU);
            sr(pose, H_PELVIS, yxz(0.05 * s, -0.12, 0.0));
            sr(pose, H_TORSO, yxz(-0.07 * s, -0.06, 0.02 * c));
            sr(pose, H_HEAD, yxz(0.03 * c, 0.16, 0.0));
            for (thigh, shin, foot, side, s, c) in [
                (H_THIGH_L, H_SHIN_L, H_FOOT_L, -1.0, s, c),
                (H_THIGH_R, H_SHIN_R, H_FOOT_R, 1.0, -s, -c),
            ] {
                sr(pose, thigh, yxz(-side * 0.25, 0.75 + 0.35 * s, side * (0.28 + 0.12 * c)));
                sr(pose, shin, Quat::from_axis_angle(Vec3::X, -1.05 - 0.55 * c));
                sr(pose, foot, Quat::from_axis_angle(Vec3::X, -0.45 - 0.25 * s));
            }
            let sweep = sin(t * TAU);
            let press = cos(t * TAU);
            for (is_right, arm, forearm, hand, side) in [
                (false, H_UPPER_ARM_L, H_FOREARM_L, H_HAND_L, -1.0),
                (true, H_UPPER_ARM_R, H_FOREARM_R, H_HAND_R, 1.0),
            ] {
                sr(pose, arm, arm_rot_apose(is_right, 0.62 - 0.14 * sweep, 0.62 + 0.24 * sweep));
                sr(pose, forearm, elbow_rot_apose(is_right, 0.95 - 0.25 * sweep));
                sr(pose, hand, Quat::from_axis_angle(Vec3::Z, side * 0.18 * press));
            }
            true
        }

        // --- Social & interaction ---
        "talk" | "speak" => {
            let g1 = sin(t * TAU * 0.72);
            let g2 = sin(t * TAU * 1.44 + 0.8);
            let nod = sin(t * TAU * 1.08);
            let jaw = (sin(t * 13.5) * 0.55 + sin(t * 21.0) * 0.30 + 0.45).clamp(0.0, 1.0);
            sr(pose, H_TORSO, yxz(g1 * 0.08, -0.03 + nod * 0.02, g2 * 0.025));
            sr(pose, H_HEAD, yxz(-g1 * 0.12, nod * 0.06, g2 * 0.04));
            sr(pose, H_JAW, Quat::from_axis_angle(Vec3::X, -jaw * 0.20));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.48 + g1 * 0.12, 0.22));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 1.05 + g2 * 0.20));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.38 - g1 * 0.10, 0.20));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.96 - g1 * 0.18));
            true
        }
        "wave" => {
            let s = sin(t * TAU * 1.9);
            sr(pose, H_TORSO, yxz(0.08, -0.02, -0.04));
            sr(pose, H_HEAD, yxz(-0.08, -0.03, 0.05));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.32, 2.25));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.42) * Quat::from_axis_angle(Vec3::Z, s * 0.42));
            sr(pose, H_HAND_R, Quat::from_axis_angle(Vec3::Z, s * 0.20));
            true
        }
        "point" => {
            let hold = sin(t * TAU / 1.8) * 0.03;
            sr(pose, H_TORSO, yxz(-0.18, -0.04, 0.0));
            sr(pose, H_HEAD, yxz(0.14, -0.02, 0.0));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 1.48 + hold, 0.08));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.08));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.05, 0.18));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.36));
            plant_legs_bent(pose, 0.14, 0.10);
            true
        }
        "sit" | "seated" => {
            let b = sin(t * TAU / 3.0);
            pose.py[H_PELVIS] -= 0.42;
            sr(pose, H_TORSO, yxz(0.0, 0.03 + b * 0.02, 0.0));
            sr(pose, H_HEAD, yxz(0.04 * b, -0.02, 0.0));
            sr(pose, H_THIGH_L, Quat::from_axis_angle(Vec3::X, 1.50));
            sr(pose, H_THIGH_R, Quat::from_axis_angle(Vec3::X, 1.50));
            sr(pose, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -1.50));
            sr(pose, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -1.50));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.52, 0.22));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.52, 0.22));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.85));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.85));
            true
        }
        // Legs on both sides, hands at the reins.
        "ride" => {
            let b = sin(t * TAU / 3.0);
            sr(pose, H_TORSO, yxz(0.0, -0.05 + b * 0.015, 0.0));
            sr(pose, H_HEAD, yxz(0.03 * b, 0.05, 0.0));
            for (side, thigh, shin) in [(-1.0, H_THIGH_L, H_SHIN_L), (1.0, H_THIGH_R, H_SHIN_R)] {
                // The knees are out and in front, and the lower legs hang down.
                let out = Quat::from_axis_angle(Vec3::X, 0.85) * Quat::from_axis_angle(Vec3::Z, side * 0.75);
                sr(pose, thigh, out);
                sr(pose, shin, out.conjugate() * Quat::from_axis_angle(Vec3::X, -0.2) * Quat::from_axis_angle(Vec3::Z, side * 0.06));
            }
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.38, 0.12));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.38, 0.12));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 1.15));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 1.15));
            sr(pose, H_FINGERS_L, Quat::from_axis_angle(Vec3::Z, 1.1));
            sr(pose, H_FINGERS_R, Quat::from_axis_angle(Vec3::Z, -1.1));
            true
        }
        "crouch" => {
            let b = sin(t * TAU / 2.0) * 0.03;
            plant_legs_bent(pose, 1.05 + b, 0.12);
            sr(pose, H_PELVIS, Quat::from_axis_angle(Vec3::X, -0.18));
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::X, -0.34));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::X, 0.36));
            drop_arms(pose, 0.24, 0.65);
            true
        }
        "pickup" | "pick" | "grab" => {
            let u = (t / 1.3).clamp(0.0, 1.0);
            let dip = sin(u * PI);
            plant_legs_bent(pose, dip * 0.95, 0.08);
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::X, -dip * 0.72));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::X, dip * 0.42));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, dip * 0.95, 0.18));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.28 + dip * 0.30));
            let grip = smooth01((u - 0.35) / 0.20) * 1.25;
            sr(pose, H_FINGERS_R, Quat::from_axis_angle(Vec3::Z, -grip));
            true
        }
        "push" => {
            let s = sin(t * TAU / 1.6);
            pose.py[H_PELVIS] -= 0.12;
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::X, -0.44 - s * 0.06));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::X, 0.34));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 1.45 + s * 0.08, 0.14));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 1.45 - s * 0.08, 0.14));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.22));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.22));
            sr(pose, H_THIGH_L, Quat::from_axis_angle(Vec3::X, 0.56));
            sr(pose, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -0.62));
            sr(pose, H_THIGH_R, Quat::from_axis_angle(Vec3::X, -0.42));
            sr(pose, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -0.16));
            true
        }

        // --- Traversal ---
        "climb" | "ladder" => {
            let ph = t * TAU / 1.4;
            let s = sin(ph);
            let c = cos(ph);
            sr(pose, H_TORSO, yxz(s * 0.10, -0.12, -s * 0.06));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::X, 0.28));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 1.75 + s * 0.65, 0.25));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 1.75 - s * 0.65, 0.25));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.65 + c.max(0.0) * 0.45));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.65 + (-c).max(0.0) * 0.45));
            sr(pose, H_THIGH_L, Quat::from_axis_angle(Vec3::X, 0.55 + 0.55 * s));
            sr(pose, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -0.85 - 0.55 * s.max(0.0)));
            sr(pose, H_THIGH_R, Quat::from_axis_angle(Vec3::X, 0.55 - 0.55 * s));
            sr(pose, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -0.85 - 0.55 * (-s).max(0.0)));
            true
        }
        "swim" => {
            let ph = t * TAU / 1.8;
            let s = sin(ph);
            let c = cos(ph);
            sr(pose, H_PELVIS, yxz(0.0, -1.42, 0.16 * s));
            sr(pose, H_TORSO, yxz(-0.18 * s, 0.10, -0.10 * s));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::X, 0.85));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, ph, 0.35));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, ph + PI, 0.35));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.35 + 0.35 * c.max(0.0)));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.35 + 0.35 * (-c).max(0.0)));
            let k2 = sin(ph * 2.0);
            sr(pose, H_THIGH_L, Quat::from_axis_angle(Vec3::X, 0.25 * k2));
            sr(pose, H_THIGH_R, Quat::from_axis_angle(Vec3::X, -0.25 * k2));
            sr(pose, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -0.18 - 0.18 * k2.max(0.0)));
            sr(pose, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -0.18 - 0.18 * (-k2).max(0.0)));
            true
        }

        // --- Combat ---
        "slash1" | "strike" | "attack" | "swing" => {
            let u = (t / 0.72).clamp(0.0, 1.0);
            let swing = if u < 0.35 {
                -smooth01(u / 0.35) * 0.7
            } else if u < 0.65 {
                -0.7 + smooth01((u - 0.35) / 0.30) * 1.9
            } else {
                1.2 * (1.0 - smooth01((u - 0.65) / 0.35))
            };
            plant_legs_bent(pose, 0.28, 0.14);
            sr(pose, H_TORSO, yxz(-0.52 * swing, -0.12 * swing.max(0.0), 0.10 * swing));
            sr(pose, H_HEAD, yxz(0.35 * swing, 0.0, 0.0));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 1.25 - swing * 0.95, 0.70 - swing * 0.35));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.35 + (1.0 - swing.abs()) * 0.25));
            sr(pose, H_FINGERS_R, Quat::from_axis_angle(Vec3::Z, -1.35));
            true
        }
        "slash2" | "backhand" => {
            let u = (t / 0.76).clamp(0.0, 1.0);
            let swing = if u < 0.32 {
                smooth01(u / 0.32) * 0.85
            } else if u < 0.64 {
                0.85 - smooth01((u - 0.32) / 0.32) * 2.15
            } else {
                -1.30 * (1.0 - smooth01((u - 0.64) / 0.36))
            };
            plant_legs_bent(pose, 0.32, -0.14);
            sr(pose, H_TORSO, yxz(-0.58 * swing, -0.08, -0.08 * swing));
            sr(pose, H_HEAD, yxz(0.38 * swing, 0.0, 0.0));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 1.15 - swing * 0.80, 0.85));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.48));
            sr(pose, H_FINGERS_R, Quat::from_axis_angle(Vec3::Z, -1.35));
            true
        }
        "block" | "guard" => {
            let b = sin(t * TAU / 1.5) * 0.025;
            plant_legs_bent(pose, 0.42, 0.16);
            sr(pose, H_TORSO, yxz(0.30, -0.18 + b, 0.0));
            sr(pose, H_HEAD, yxz(-0.26, 0.12, 0.0));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.95, 0.25));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 1.35));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.85, 0.25));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 1.18));
            true
        }
        "shoot" | "aim" => {
            let b = sin(t * TAU / 1.8) * 0.015;
            plant_legs_bent(pose, 0.24, 0.18);
            sr(pose, H_TORSO, yxz(-0.34, -0.06 + b, 0.0));
            sr(pose, H_HEAD, yxz(0.30, 0.04, -0.06));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 1.48, 0.08));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.12));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 1.38, 0.22));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.52));
            true
        }

        // --- Hits from 4 sides ---
        "hitfront" | "hit" | "flinch" | "hurt" => {
            let p = sin((t / 0.46).clamp(0.0, 1.0) * PI);
            plant_legs_bent(pose, 0.18 + p * 0.18, 0.0);
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::X, p * 0.42));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::X, p * 0.50));
            drop_arms(pose, 0.28 + p * 0.35, 0.45);
            true
        }
        "hitback" => {
            let p = sin((t / 0.46).clamp(0.0, 1.0) * PI);
            plant_legs_bent(pose, 0.18 + p * 0.20, 0.0);
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::X, -p * 0.46));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::X, -p * 0.48));
            drop_arms(pose, 0.32 + p * 0.35, 0.38);
            true
        }
        "hitleft" => {
            let p = sin((t / 0.46).clamp(0.0, 1.0) * PI);
            plant_legs_bent(pose, 0.18 + p * 0.16, 0.0);
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::Z, -p * 0.40));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::Z, -p * 0.45));
            drop_arms(pose, 0.28 + p * 0.25, 0.42);
            true
        }
        "hitright" => {
            let p = sin((t / 0.46).clamp(0.0, 1.0) * PI);
            plant_legs_bent(pose, 0.18 + p * 0.16, 0.0);
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::Z, p * 0.40));
            sr(pose, H_HEAD, Quat::from_axis_angle(Vec3::Z, p * 0.45));
            drop_arms(pose, 0.28 + p * 0.25, 0.42);
            true
        }

        // --- 2 Deaths ---
        "die1" | "die" | "death" => {
            let u = smooth01(t / 1.35);
            pose.py[H_PELVIS] -= u * 0.88;
            sr(pose, H_PELVIS, yxz(0.18 * u, u * 1.54, 0.08 * u));
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::X, 0.08 * u));
            sr(pose, H_HEAD, yxz(-0.32 * u, 0.18 * u, 0.0));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.0, 0.20 + u * 0.24));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.0, 0.20 + u * 0.24));
            sr(pose, H_THIGH_L, Quat::from_axis_angle(Vec3::Z, 0.16 * u));
            sr(pose, H_THIGH_R, Quat::from_axis_angle(Vec3::Z, -0.22 * u));
            true
        }
        "die2" | "deathforward" => {
            let k_u = smooth01((t / 0.55).clamp(0.0, 1.0));
            let f_u = smooth01(((t - 0.45) / 0.90).clamp(0.0, 1.0));
            pose.py[H_PELVIS] -= k_u * 0.36 + f_u * 0.52;
            sr(pose, H_PELVIS, Quat::from_axis_angle(Vec3::X, -f_u * 1.54));
            sr(pose, H_TORSO, Quat::from_axis_angle(Vec3::X, -k_u * 0.32 + f_u * 0.25));
            sr(pose, H_HEAD, yxz(0.45 * f_u, -0.15 * f_u, 0.0));
            sr(pose, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -k_u * 1.45 + f_u * 1.25));
            sr(pose, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -k_u * 1.45 + f_u * 1.15));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.0, 0.20 + f_u * 0.22));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.0, 0.20 + f_u * 0.22));
            true
        }

        // --- Fun ---
        "dance" => {
            let ph = t * TAU / 2.0;
            let s = sin(ph);
            let b = sin(ph * 2.0).abs();
            pose.px[H_PELVIS] += s * 0.095;
            pose.py[H_PELVIS] -= b * 0.08;
            sr(pose, H_PELVIS, yxz(s * 0.28, 0.0, -s * 0.14));
            sr(pose, H_TORSO, yxz(-s * 0.34, -0.05 + b * 0.08, s * 0.16));
            sr(pose, H_HEAD, yxz(s * 0.22, -0.04 + sin(ph * 2.0) * 0.08, -s * 0.12));
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.35 * s, 0.90 - s * 0.55));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, -0.35 * s, 0.90 + s * 0.55));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.65 + 0.55 * s.max(0.0)));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.65 + 0.55 * (-s).max(0.0)));
            sr(pose, H_THIGH_L, Quat::from_axis_angle(Vec3::X, 0.16 + 0.20 * s.max(0.0)));
            sr(pose, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -0.26 - 0.34 * s.max(0.0)));
            sr(pose, H_THIGH_R, Quat::from_axis_angle(Vec3::X, 0.16 + 0.20 * (-s).max(0.0)));
            sr(pose, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -0.26 - 0.34 * (-s).max(0.0)));
            true
        }
        "cheer" => {
            let bounce = sin(t * TAU * 1.5).abs() * 0.18;
            pose.py[H_PELVIS] -= bounce * 0.25;
            sr(pose, H_UPPER_ARM_L, arm_rot_apose(false, 0.20, 2.35 + bounce));
            sr(pose, H_UPPER_ARM_R, arm_rot_apose(true, 0.20, 2.35 + bounce));
            sr(pose, H_FOREARM_L, elbow_rot_apose(false, 0.35));
            sr(pose, H_FOREARM_R, elbow_rot_apose(true, 0.35));
            true
        }
        _ => false,
    }
}

#[inline]
fn drop_arms_r(p: &mut Pose, side_out: f32, elb: f32) {
    sr(p, H_UPPER_ARM_R, arm_rot_apose(true, 0.0, side_out));
    sr(p, H_FOREARM_R, elbow_rot_apose(true, elb));
}
