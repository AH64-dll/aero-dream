//! Procedural 31-bone humanoid skeleton, high-craft gait synthesis, life, grip, IK, and look-at.
use crate::ik::{solve_look_at, solve_two_bone_ik};
use crate::skeleton::{JointDesc, Pose, Skeleton, NO_PARENT};
use aero_math::{atan2, cos, sin, Affine, Quat, Vec3, PI, TAU};

pub const H_PELVIS: usize = 0;
pub const H_TORSO: usize = 1;
pub const H_CHEST: usize = 2;
pub const H_NECK: usize = 3;
pub const H_HEAD: usize = 4;
pub const H_COLLAR_L: usize = 5;
pub const H_UPPER_ARM_L: usize = 6;
pub const H_FOREARM_L: usize = 7;
pub const H_HAND_L: usize = 8;
pub const H_COLLAR_R: usize = 9;
pub const H_UPPER_ARM_R: usize = 10;
pub const H_FOREARM_R: usize = 11;
pub const H_HAND_R: usize = 12;
pub const H_THIGH_L: usize = 13;
pub const H_SHIN_L: usize = 14;
pub const H_FOOT_L: usize = 15;
pub const H_TOE_L: usize = 16;
pub const H_THIGH_R: usize = 17;
pub const H_SHIN_R: usize = 18;
pub const H_FOOT_R: usize = 19;
pub const H_TOE_R: usize = 20;
pub const H_JAW: usize = 21;
pub const H_EYE_L: usize = 22;
pub const H_EYE_R: usize = 23;
pub const H_EYELID_L: usize = 24;
pub const H_EYELID_R: usize = 25;
pub const H_FINGERS_L: usize = 26;
pub const H_THUMB_L: usize = 27;
pub const H_FINGERS_R: usize = 28;
pub const H_THUMB_R: usize = 29;
pub const H_HAIR: usize = 30;
pub const H_SOLE_L: usize = 31;
pub const H_SOLE_R: usize = 32;
/// The bones that a body's vertices follow. The order is that of `aero_shape::people::BodyAnchors::as_array`.
pub const HUMANOID_BONES: usize = 31;

/// Which bone each of the 11 bodies of `Ragdoll::humanoid_template` moves.
pub const RAGDOLL_BONES: [usize; 11] = [
    H_PELVIS, H_TORSO, H_HEAD, H_UPPER_ARM_L, H_FOREARM_L, H_UPPER_ARM_R, H_FOREARM_R, H_THIGH_L, H_SHIN_L, H_THIGH_R, H_SHIN_R,
];

/// All bones of a body whose 11 large ones are moved by physics. The others go along with what they hang on, and the
/// neck bends halfway. Physics says how each bone is turned, and where the hips are: from there on every joint stays
/// together, for anybody's build.
pub fn body_from_ragdoll(large: &[(Quat, Vec3)], anchors: &[Vec3; HUMANOID_BONES]) -> Vec<(Quat, Vec3)> {
    const HOLDS: [usize; HUMANOID_BONES] = [
        0, 1, 1, 1, 2, 1, 3, 4, 4, 1, 5, 6, 6, 7, 8, 8, 8, 9, 10, 10, 10, 2, 2, 2, 2, 2, 4, 4, 6, 6, 2,
    ];
    /// What each of the 11 hangs on, and the one of all bones whose place is that joint.
    const JOINTS: [(usize, usize); 11] = [
        (0, H_PELVIS), (0, H_TORSO), (1, H_NECK), (1, H_UPPER_ARM_L), (3, H_FOREARM_L), (1, H_UPPER_ARM_R), (5, H_FOREARM_R),
        (0, H_THIGH_L), (7, H_SHIN_L), (0, H_THIGH_R), (9, H_SHIN_R),
    ];
    if large.len() != RAGDOLL_BONES.len() {
        return large.to_vec();
    }
    let mut held = [(Quat::IDENTITY, Vec3::ZERO); 11];
    held[0] = large[0];
    for (i, (above, joint)) in JOINTS.into_iter().enumerate().skip(1) {
        let at = held[above].0 * anchors[joint] + held[above].1;
        held[i] = (large[i].0, at - large[i].0 * anchors[joint]);
    }
    // The neck turns half as far as the head, which sits on its end.
    let turn = held[1].0.slerp(held[2].0, 0.5);
    let foot = held[1].0 * anchors[H_NECK] + held[1].1;
    let neck = (turn, foot - turn * anchors[H_NECK]);
    let top = turn * anchors[H_HEAD] + neck.1;
    held[2].1 = top - held[2].0 * anchors[H_HEAD];
    let mut out: Vec<(Quat, Vec3)> = HOLDS.iter().map(|b| held[*b]).collect();
    out[H_NECK] = neck;
    out
}

/// Rest pose arm spread from vertical (35 deg) and natural elbow flexion (12 deg).
pub const APOSE_ARM_FROM_VERT: f32 = 35.0 * PI / 180.0;
pub const APOSE_ELBOW_BEND: f32 = 12.0 * PI / 180.0;

/// Left/right elbow flexion axis in the 35-deg A-pose frame (positive angle bends forward toward -Z).
#[inline]
pub fn elbow_rot_apose(is_right: bool, bend_rad: f32) -> Quat {
    let s = sin(APOSE_ARM_FROM_VERT);
    let c = cos(APOSE_ARM_FROM_VERT);
    let axis = if is_right { Vec3::new(c, s, 0.0) } else { Vec3::new(c, -s, 0.0) };
    Quat::from_axis_angle(axis, bend_rad - APOSE_ELBOW_BEND)
}

/// Rotates an A-pose upper arm: `side_out` is radians out from straight down (-Y),
/// `pitch_fwd` is radians swinging forward toward -Z (+PI/2 points straight forward).
#[inline]
pub fn arm_rot_apose(is_right: bool, pitch_fwd: f32, side_out: f32) -> Quat {
    let delta_z = if is_right {
        -(APOSE_ARM_FROM_VERT - side_out)
    } else {
        APOSE_ARM_FROM_VERT - side_out
    };
    (Quat::from_axis_angle(Vec3::X, pitch_fwd) * Quat::from_axis_angle(Vec3::Z, delta_z)).normalize()
}

/// Builds a 31-bone humanoid skeleton from explicit rest-pose anchors (in 35-deg A-pose).
pub fn humanoid_skeleton_from_anchors(anchors: [Vec3; HUMANOID_BONES]) -> Skeleton {
    let j = |name: &str, parent: u32, pos: Vec3| JointDesc {
        name: name.into(),
        parent,
        bind_local: Affine::at(pos),
    };
    let sole_l_off = Vec3::new(0.0, (-0.90 - anchors[H_FOOT_L].y).min(-0.04), 0.0);
    let sole_r_off = Vec3::new(0.0, (-0.90 - anchors[H_FOOT_R].y).min(-0.04), 0.0);
    let joints = [
        j("pelvis", NO_PARENT, anchors[H_PELVIS]),
        j("torso", H_PELVIS as u32, anchors[H_TORSO] - anchors[H_PELVIS]),
        j("chest", H_TORSO as u32, anchors[H_CHEST] - anchors[H_TORSO]),
        j("neck", H_CHEST as u32, anchors[H_NECK] - anchors[H_CHEST]),
        j("head", H_NECK as u32, anchors[H_HEAD] - anchors[H_NECK]),
        j("collar_l", H_CHEST as u32, anchors[H_COLLAR_L] - anchors[H_CHEST]),
        j("upper_arm_l", H_COLLAR_L as u32, anchors[H_UPPER_ARM_L] - anchors[H_COLLAR_L]),
        j("forearm_l", H_UPPER_ARM_L as u32, anchors[H_FOREARM_L] - anchors[H_UPPER_ARM_L]),
        j("hand_l", H_FOREARM_L as u32, anchors[H_HAND_L] - anchors[H_FOREARM_L]),
        j("collar_r", H_CHEST as u32, anchors[H_COLLAR_R] - anchors[H_CHEST]),
        j("upper_arm_r", H_COLLAR_R as u32, anchors[H_UPPER_ARM_R] - anchors[H_COLLAR_R]),
        j("forearm_r", H_UPPER_ARM_R as u32, anchors[H_FOREARM_R] - anchors[H_UPPER_ARM_R]),
        j("hand_r", H_FOREARM_R as u32, anchors[H_HAND_R] - anchors[H_FOREARM_R]),
        j("thigh_l", H_PELVIS as u32, anchors[H_THIGH_L] - anchors[H_PELVIS]),
        j("shin_l", H_THIGH_L as u32, anchors[H_SHIN_L] - anchors[H_THIGH_L]),
        j("foot_l", H_SHIN_L as u32, anchors[H_FOOT_L] - anchors[H_SHIN_L]),
        j("toe_l", H_FOOT_L as u32, anchors[H_TOE_L] - anchors[H_FOOT_L]),
        j("thigh_r", H_PELVIS as u32, anchors[H_THIGH_R] - anchors[H_PELVIS]),
        j("shin_r", H_THIGH_R as u32, anchors[H_SHIN_R] - anchors[H_THIGH_R]),
        j("foot_r", H_SHIN_R as u32, anchors[H_FOOT_R] - anchors[H_SHIN_R]),
        j("toe_r", H_FOOT_R as u32, anchors[H_TOE_R] - anchors[H_FOOT_R]),
        j("jaw", H_HEAD as u32, anchors[H_JAW] - anchors[H_HEAD]),
        j("eye_l", H_HEAD as u32, anchors[H_EYE_L] - anchors[H_HEAD]),
        j("eye_r", H_HEAD as u32, anchors[H_EYE_R] - anchors[H_HEAD]),
        j("eyelid_l", H_HEAD as u32, anchors[H_EYELID_L] - anchors[H_HEAD]),
        j("eyelid_r", H_HEAD as u32, anchors[H_EYELID_R] - anchors[H_HEAD]),
        j("fingers_l", H_HAND_L as u32, anchors[H_FINGERS_L] - anchors[H_HAND_L]),
        j("thumb_l", H_HAND_L as u32, anchors[H_THUMB_L] - anchors[H_HAND_L]),
        j("fingers_r", H_HAND_R as u32, anchors[H_FINGERS_R] - anchors[H_HAND_R]),
        j("thumb_r", H_HAND_R as u32, anchors[H_THUMB_R] - anchors[H_HAND_R]),
        j("hair", H_HEAD as u32, anchors[H_HAIR] - anchors[H_HEAD]),
        j("sole_l", H_FOOT_L as u32, sole_l_off),
        j("sole_r", H_FOOT_R as u32, sole_r_off),
    ];
    Skeleton::new(&joints, Vec::new()).expect("valid humanoid skeleton")
}

/// Builds the default 1.75 m adult male 31-bone humanoid skeleton in 35-deg A-pose.
pub fn humanoid_skeleton() -> (Skeleton, [Vec3; HUMANOID_BONES]) {
    let sa = sin(APOSE_ARM_FROM_VERT);
    let ca = cos(APOSE_ARM_FROM_VERT);
    let bs = sin(APOSE_ELBOW_BEND);
    let bc = cos(APOSE_ELBOW_BEND);
    let dir_ul = Vec3::new(-sa, -ca, 0.0);
    let dir_ur = Vec3::new(sa, -ca, 0.0);
    let dir_fl = (dir_ul * bc + Vec3::new(0.0, 0.0, -bs)).normalize();
    let dir_fr = (dir_ur * bc + Vec3::new(0.0, 0.0, -bs)).normalize();
    let sh_l = Vec3::new(-0.188, 0.503, 0.004);
    let sh_r = Vec3::new(0.188, 0.503, 0.004);
    let el_l = sh_l + dir_ul * 0.309;
    let el_r = sh_r + dir_ur * 0.309;
    let wr_l = el_l + dir_fl * 0.228;
    let wr_r = el_r + dir_fr * 0.228;
    let tip_l = wr_l + dir_fl * 0.177;
    let tip_r = wr_r + dir_fr * 0.177;
    let anchors = [
        Vec3::new(0.0, 0.019, 0.0), // pelvis
        Vec3::new(0.0, 0.194, 0.0), // torso
        Vec3::new(0.0, 0.333, 0.0), // chest
        Vec3::new(0.0, 0.565, 0.006), // neck
        Vec3::new(0.0, 0.635, 0.006), // head
        Vec3::new(-0.026, 0.508, 0.0), // collar_l
        sh_l, // upper_arm_l
        el_l, // forearm_l
        wr_l, // hand_l
        Vec3::new(0.026, 0.508, 0.0), // collar_r
        sh_r, // upper_arm_r
        el_r, // forearm_r
        wr_r, // hand_r
        Vec3::new(-0.084, -0.001, 0.0), // thigh_l
        Vec3::new(-0.084, -0.419, 0.0), // shin_l
        Vec3::new(-0.084, -0.809, 0.0), // foot_l
        Vec3::new(-0.084, -0.872, -0.142), // toe_l
        Vec3::new(0.084, -0.001, 0.0), // thigh_r
        Vec3::new(0.084, -0.419, 0.0), // shin_r
        Vec3::new(0.084, -0.809, 0.0), // foot_r
        Vec3::new(0.084, -0.872, -0.142), // toe_r
        Vec3::new(0.0, 0.673, -0.028), // jaw
        Vec3::new(-0.033, 0.733, -0.084), // eye_l
        Vec3::new(0.033, 0.733, -0.084), // eye_r
        Vec3::new(-0.033, 0.733, -0.084), // eyelid_l
        Vec3::new(0.033, 0.733, -0.084), // eyelid_r
        wr_l + (tip_l - wr_l) * 0.48, // fingers_l
        wr_l + (tip_l - wr_l) * 0.24 + Vec3::new(0.0, 0.0, -0.020), // thumb_l
        wr_r + (tip_r - wr_r) * 0.48, // fingers_r
        wr_r + (tip_r - wr_r) * 0.24 + Vec3::new(0.0, 0.0, -0.020), // thumb_r
        Vec3::new(0.0, 0.747, 0.084), // hair
    ];
    let skel = humanoid_skeleton_from_anchors(anchors);
    (skel, anchors)
}

/// Inputs for procedural humanoid gait, life, glances, and held-item grip (local: -Z fwd, +Y up, +X right).
#[derive(Clone, Copy, Debug, Default)]
pub struct HumanoidGait {
    pub forward_speed: f32,
    pub side_speed: f32,
    pub turn_rate: f32,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub phase: f32,
    pub grounded: bool,
    pub air_time: f32,
    /// Metres in a second upwards.
    pub climb: f32,
    pub land_time: f32,
    pub crouching: bool,
    pub time: f32,
    /// When true (within 25 m), animates blinking, weight shift, breathing, eye gaze, and speech jaw.
    pub life_enabled: bool,
    /// Deterministic per-entity phase seed so crowds don't blink or breathe in unison.
    pub entity_seed: u32,
    /// When true, animates jaw articulation matching speech rhythm.
    pub speaking: bool,
    /// Optional eye look target in model space.
    pub eye_target: Option<Vec3>,
    /// 0..1 grip curl closing fingers and thumb around a held prop.
    pub grip_left: f32,
    pub grip_right: f32,
}

/// Effective stride length (metres per full 2-step cycle) matched to ground-locked stance travel.
pub fn humanoid_stride(speed: f32, walk_speed: f32, run_speed: f32) -> f32 {
    let ws = walk_speed.max(0.2);
    let rs = run_speed.max(ws + 0.5);
    let run_t = ((speed - ws) / (rs - ws)).clamp(0.0, 1.0);
    let move_t = (speed / ws).clamp(0.0, 1.0);
    let max_step = (0.36 + 0.22 * run_t) * move_t.max(0.05);
    (4.0 * max_step).max(0.45)
}

#[inline]
fn set_rot(pose: &mut Pose, joint: usize, q: Quat) {
    let q = q.normalize();
    pose.rx[joint] = q.x;
    pose.ry[joint] = q.y;
    pose.rz[joint] = q.z;
    pose.rw[joint] = q.w;
}

#[inline]
fn quat_yxz(yaw: f32, pitch: f32, roll: f32) -> Quat {
    (Quat::from_axis_angle(Vec3::Y, yaw)
        * Quat::from_axis_angle(Vec3::X, pitch)
        * Quat::from_axis_angle(Vec3::Z, roll))
    .normalize()
}

/// Moves are written with one bone for the trunk, one for the head and none for the collarbones. This spreads each turn
/// over the bones that share it in a body: back and chest, neck and head, and collarbones that rise with the arms.
pub(crate) fn share_spine(pose: &mut Pose) {
    let rot = |p: &Pose, j: usize| Quat::new(p.rx[j], p.ry[j], p.rz[j], p.rw[j]);
    let trunk = Quat::IDENTITY.slerp(rot(pose, H_TORSO), 0.5);
    set_rot(pose, H_TORSO, trunk);
    set_rot(pose, H_CHEST, trunk);
    let head = rot(pose, H_HEAD);
    let neck = Quat::IDENTITY.slerp(head, 0.45);
    set_rot(pose, H_NECK, neck);
    set_rot(pose, H_HEAD, neck.conjugate() * head);
    let (sa, ca) = (sin(APOSE_ARM_FROM_VERT), cos(APOSE_ARM_FROM_VERT));
    for (collar, arm, side) in [(H_COLLAR_L, H_UPPER_ARM_L, -1.0), (H_COLLAR_R, H_UPPER_ARM_R, 1.0)] {
        let q = rot(pose, arm);
        let way = q * Vec3::new(sa * side, -ca, 0.0);
        // From where the arm is 40 degrees from hanging down.
        let rise = (way.y + 0.77).clamp(0.0, 1.6) * 0.26;
        let lift = Quat::from_axis_angle(Vec3::Z, side * rise) * Quat::from_axis_angle(Vec3::Y, -side * way.z * 0.12);
        set_rot(pose, collar, lift);
        set_rot(pose, arm, lift.conjugate() * q);
    }
}

/// Smooth blink envelope in `[0, 1]` (0 open, 1 closed), seeded per entity for natural variety.
pub fn blink_amount(time: f32, seed: u32) -> f32 {
    let period = 3.2 + ((seed.wrapping_mul(1103515245) & 0xFF) as f32 / 255.0) * 1.8;
    let offset = ((seed.wrapping_mul(2654435761) & 0xFFFF) as f32 / 65536.0) * period;
    let t = time + offset;
    let cycle = (t / period).floor();
    // Vary the interval without keeping a random generator in every saved game.
    let hash = (cycle as i32 as u32 ^ seed).wrapping_mul(2654435761);
    let start = 0.15 + (hash >> 16) as f32 * (1.2 / 65536.0);
    let elapsed = t - cycle * period - start;
    if !(0.0..0.19).contains(&elapsed) { return 0.0; }
    // A fast close, one tick fully shut even at 30 Hz, a slower opening.
    let u = (elapsed / 0.055).min((0.19 - elapsed) / 0.10).min(1.0);
    u * u * (3.0 - 2.0 * u)
}

/// How firmly the hands are closed, each from 0 to 1.
pub fn close_hands(out: &mut Pose, left: f32, right: f32) {
    close_hand(out, 0, left);
    close_hand(out, 1, right);
}

pub(crate) fn close_hand(out: &mut Pose, side: usize, part: f32) {
    let part = part.clamp(0.0, 1.0);
    let (curl, thumb) = (0.18 + part * 1.25, part * 0.65);
    let (fingers, sign) = if side == 0 { (H_FINGERS_L, 1.0) } else { (H_FINGERS_R, -1.0) };
    set_rot(out, fingers, Quat::from_axis_angle(Vec3::Z, curl * sign));
    set_rot(out, fingers + 1, Quat::from_axis_angle(Vec3::Y, -thumb * sign));
}

/// Writes a full procedural idle/walk/run/strafe/crouch/jump/land pose into `out`.
/// Features heel-strike/toe-off ankles, pelvis-shoulder counter-rotation, run flight phase,
/// turn banking, loose delayed arms, life (blink/breath/weight-shift/jaw/eyes), and finger grip.
pub fn evaluate_humanoid(skel: &Skeleton, g: &HumanoidGait, out: &mut Pose) {
    out.reset_from(&skel.rest_soa);
    let ws = g.walk_speed.max(0.2);
    let rs = g.run_speed.max(ws + 0.5);
    let speed = (g.forward_speed * g.forward_speed + g.side_speed * g.side_speed).sqrt();
    let move_t = (speed / ws).clamp(0.0, 1.0);
    let run_t = ((speed - ws) / (rs - ws)).clamp(0.0, 1.0);
    let dir_sign = if g.forward_speed < -0.05 { -1.0 } else { 1.0 };
    let strafe_t = if speed > 0.05 { (g.side_speed / speed).clamp(-1.0, 1.0) } else { 0.0 };

    let tau = g.phase * TAU;
    let s = sin(tau);
    let c = cos(tau);
    let b2 = cos(tau * 2.0);
    let idle_t = 1.0 - move_t;

    let seed_phase = ((g.entity_seed.wrapping_mul(2654435761)) & 0xFFFF) as f32 / 65536.0 * TAU;
    let breath_rate = 1.75 + run_t * 2.2;
    let breath = if g.life_enabled { sin(g.time * breath_rate + seed_phase * 0.3) } else { 0.0 };
    let weight_shift = if g.life_enabled { sin(g.time * 0.72 + seed_phase) * idle_t } else { 0.0 };

    let swing_amp = (0.42 + (0.76 - 0.42) * run_t) * move_t;
    let knee_swing = (0.62 + (1.20 - 0.62) * run_t) * move_t;
    let stance_flex = (0.10 + 0.14 * run_t) * move_t;
    let bob_amp = (0.026 + 0.032 * run_t) * move_t;

    let crouch_t = if g.crouching { 1.0 } else { 0.0 };
    let air_t = if !g.grounded { (g.air_time * 4.0).clamp(0.0, 1.0) } else { 0.0 };
    let land_dip = if g.land_time > 0.0 {
        sin((g.land_time / 0.25).clamp(0.0, 1.0) * PI) * 0.14
    } else {
        0.0
    };

    // Real flight phase during running (spring-mass): pelvis dips at mid-stance (0.0, 0.5)
    // and peaks airborne during float arcs (0.25, 0.75), opposite of walking's inverted pendulum.
    let flight_t = ((run_t - 0.25) / 0.75).clamp(0.0, 1.0);
    let flight_lift = flight_t * (0.085 * (-b2).max(0.0) - 0.030 * b2.max(0.0)) * (1.0 - air_t);

    // Banking lean into turns proportional to centripetal acceleration `v * omega / g`.
    let bank_lean = atan2(speed * g.turn_rate, 9.81).clamp(-0.34, 0.34) * move_t;

    // Ground-hugging stance drop when legs scissor while walking so stance foot stays on the floor.
    let eff_hip = 0.42 + (0.76 - 0.42) * run_t;
    let leg_drop = 0.88 * (1.0 - cos(eff_hip * s.abs() * move_t)) * (1.0 - flight_t);

    let mut pelvis_y =
        out.py[H_PELVIS] - leg_drop * 0.42 - bob_amp * (1.0 - b2) * 0.35 * (1.0 - flight_t)
        + flight_lift + breath * 0.004 * idle_t;
    pelvis_y -= crouch_t * 0.26 + land_dip;

    let pelvis_x = -0.022 * s * move_t + weight_shift * 0.026;
    // Strong hip yaw opposite shoulders; subtle pelvic list dropping toward swing leg.
    let pelvis_yaw = -0.14 * s * move_t * dir_sign;
    let pelvis_roll = -0.055 * s * move_t + strafe_t * -0.08 * move_t - bank_lean * 0.45 + weight_shift * 0.032;
    let pelvis_pitch = crouch_t * 0.15 + 0.04 * run_t * move_t;

    out.px[H_PELVIS] += pelvis_x;
    out.py[H_PELVIS] = pelvis_y;
    set_rot(out, H_PELVIS, quat_yxz(pelvis_yaw, pelvis_pitch, pelvis_roll));

    // Upper torso counter-rotates against hips and leans into turns, runs, and breathing.
    let torso_pitch = -(0.05 + 0.19 * run_t) * move_t * dir_sign - crouch_t * 0.20 + breath * 0.024;
    let torso_yaw = -pelvis_yaw * 1.65 + (g.turn_rate * 0.07).clamp(-0.22, 0.22);
    let torso_roll = strafe_t * -0.06 * move_t + 0.042 * s * move_t - bank_lean * 0.55 - weight_shift * 0.028;
    set_rot(out, H_TORSO, quat_yxz(torso_yaw, torso_pitch, torso_roll));

    // Head stabilizes smoothly against torso pitch/roll and counter-yaw.
    let head_idle_drift = if g.life_enabled { sin(g.time * 0.48 + seed_phase * 1.7) * 0.055 * idle_t } else { 0.0 };
    set_rot(
        out,
        H_HEAD,
        quat_yxz(-torso_yaw * 0.55 + head_idle_drift, -torso_pitch * 0.68 - breath * 0.015, -torso_roll * 0.4),
    );

    // Relax arms down near sides from 35-deg A-pose rest (only ~22 deg bend at idle!),
    // swinging opposite legs with gentle delayed elbow flexion and subtle chest-breath shoulder rise.
    let arm_swing = (0.38 + 0.48 * run_t) * move_t * dir_sign;
    let lag_s = sin(tau - 0.35);
    let arm_l_pitch = arm_swing * s;
    let arm_r_pitch = -arm_swing * s;
    let arm_side_out = 0.16 + air_t * 0.45 + crouch_t * 0.08 + breath * 0.015 + run_t * 0.08 * move_t;
    out.py[H_UPPER_ARM_L] += breath * 0.006;
    out.py[H_UPPER_ARM_R] += breath * 0.006;
    set_rot(out, H_UPPER_ARM_L, arm_rot_apose(false, arm_l_pitch, arm_side_out));
    set_rot(out, H_UPPER_ARM_R, arm_rot_apose(true, arm_r_pitch, arm_side_out));

    // Loose elbow follow-through lags behind upper arm swing.
    let elbow_base = 0.24 + 0.72 * run_t * move_t + crouch_t * 0.22;
    let elbow_l = (elbow_base + 0.26 * move_t * lag_s.max(0.0)).clamp(0.12, 1.85);
    let elbow_r = (elbow_base + 0.26 * move_t * (-lag_s).max(0.0)).clamp(0.12, 1.85);
    set_rot(out, H_FOREARM_L, elbow_rot_apose(false, elbow_l));
    set_rot(out, H_FOREARM_R, elbow_rot_apose(true, elbow_r));

    // Subtle relaxed wrist hang/sway unless gripping tightly.
    let wrist_sway = 0.06 * move_t * lag_s;
    set_rot(out, H_HAND_L, Quat::from_axis_angle(Vec3::X, wrist_sway));
    set_rot(out, H_HAND_R, Quat::from_axis_angle(Vec3::X, -wrist_sway));

    // Legs: +X swings leg forward (-Z); -X bends knee backward (+Z).
    let side_hip = strafe_t * 0.22 * move_t * s;
    let mut hip_l = swing_amp * s * dir_sign + crouch_t * 0.65 + air_t * 0.35;
    let mut hip_r = -swing_amp * s * dir_sign + crouch_t * 0.65 + air_t * 0.15;
    let mut knee_l = (knee_swing * c.max(0.0) + stance_flex * (-s).max(0.0)) * (1.0 - air_t);
    let mut knee_r = (knee_swing * (-c).max(0.0) + stance_flex * s.max(0.0)) * (1.0 - air_t);
    knee_l += crouch_t * 1.12 + air_t * 0.52 + land_dip * 2.2;
    knee_r += crouch_t * 1.12 + air_t * 0.35 + land_dip * 2.2;
    if g.forward_speed < -0.05 {
        hip_l = -swing_amp * s + crouch_t * 0.65;
        hip_r = swing_amp * s + crouch_t * 0.65;
        knee_l = knee_swing * (-c).max(0.0) + stance_flex * s.max(0.0);
        knee_r = knee_swing * c.max(0.0) + stance_flex * (-s).max(0.0);
    }
    // Weight-shift knee unlock while standing idle.
    knee_l += (-weight_shift).max(0.0) * 0.09;
    knee_r += weight_shift.max(0.0) * 0.09;

    set_rot(out, H_THIGH_L, Quat::from_axis_angle(Vec3::X, hip_l) * Quat::from_axis_angle(Vec3::Z, side_hip));
    set_rot(out, H_THIGH_R, Quat::from_axis_angle(Vec3::X, hip_r) * Quat::from_axis_angle(Vec3::Z, -side_hip));
    set_rot(out, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -knee_l.max(0.0)));
    set_rot(out, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -knee_r.max(0.0)));

    // Ground-locked stance foot IK computed directly from skeleton leg lengths (0.00 mm slide for all heights!).
    if g.grounded && !g.crouching && move_t > 0.25 && strafe_t.abs() < 0.35 && g.forward_speed > 0.05 {
        let cycle_stride = humanoid_stride(speed, ws, rs);
        let max_step = (0.36 + 0.22 * run_t) * move_t;
        let half_s = (cycle_stride * 0.25).min(max_step);
        let step_h = (0.09 + 0.14 * run_t) * move_t;
        let stance_y = -0.90;
        let hip_off_y = -skel.bind_local[H_THIGH_L].position.y;
        let l1 = skel.bind_local[H_SHIN_L].position.length();
        let l2 = skel.bind_local[H_FOOT_L].position.length();
        let ankle_h = (-skel.bind_local[H_SOLE_L].position.y).max(0.05);
        let foot_x = skel.bind_local[H_THIGH_L].position.x.abs().max(0.06);
        let reach_max = (l1 + l2 - 0.006).max(0.25);
        let p_mod = g.phase - g.phase.floor();
        let u_stance = if p_mod < 0.5 { p_mod * 2.0 } else { (p_mod - 0.5) * 2.0 };
        let stance_z = -half_s + 2.0 * half_s * u_stance;
        let hip_reach_y = (reach_max * reach_max - stance_z * stance_z).max(0.08).sqrt() - 0.012;
        let target_pelvis_y = (stance_y + ankle_h + hip_reach_y + hip_off_y + flight_lift).clamp(-0.28, 0.20);
        out.py[H_PELVIS] = out.py[H_PELVIS] + (target_pelvis_y - out.py[H_PELVIS]) * move_t;

        let mut model_tmp = [Affine::IDENTITY; HUMANOID_BONES + 2];
        let foot_target = |fp: f32, side_x: f32| -> Vec3 {
            let p = fp - fp.floor();
            if p < 0.5 {
                let u = p * 2.0;
                Vec3::new(side_x, stance_y + flight_lift, -half_s + 2.0 * half_s * u)
            } else {
                let u = (p - 0.5) * 2.0;
                let su = u * u * (3.0 - 2.0 * u);
                Vec3::new(side_x, stance_y + flight_lift + sin(u * PI) * step_h, half_s - 2.0 * half_s * su)
            }
        };
        let tl = foot_target(g.phase, -foot_x) + Vec3::Y * ankle_h;
        let tr = foot_target(g.phase + 0.5, foot_x) + Vec3::Y * ankle_h;
        skel.compute_model(out, &mut model_tmp);
        let pl = (model_tmp[H_THIGH_L].position + model_tmp[H_SHIN_L].position) * 0.5 - Vec3::Z * 0.6;
        let pr = (model_tmp[H_THIGH_R].position + model_tmp[H_SHIN_R].position) * 0.5 - Vec3::Z * 0.6;
        solve_two_bone_ik(skel, out, H_THIGH_L, H_SHIN_L, H_FOOT_L, tl, pl, &mut model_tmp);
        solve_two_bone_ik(skel, out, H_THIGH_R, H_SHIN_R, H_FOOT_R, tr, pr, &mut model_tmp);
        // Ensure knees never hyperextend forward relative to thigh.
        if out.rx[H_SHIN_L] > 0.0 {
            out.rx[H_SHIN_L] = -out.rx[H_SHIN_L].abs();
        }
        if out.rx[H_SHIN_R] > 0.0 {
            out.rx[H_SHIN_R] = -out.rx[H_SHIN_R].abs();
        }
    }

    // Ankles: dorsiflex (+) heel-strike (0..0.22), flat mid-stance (0.22..0.72), plantarflex (-) toe-off (0.72..1).
    let ankle_fn = |fp: f32| {
        let p = fp - fp.floor();
        if p < 0.5 {
            let u = p * 2.0;
            let heel = ((0.22 - u) / 0.22).max(0.0) * 0.26;
            let toe = ((u - 0.72) / 0.28).max(0.0) * 0.34;
            (heel - toe) * move_t * dir_sign
        } else {
            let u = (p - 0.5) * 2.0;
            (-0.22 * (1.0 - u) + 0.26 * u) * move_t * dir_sign
        }
    };
    set_rot(out, H_FOOT_L, Quat::from_axis_angle(Vec3::X, ankle_fn(g.phase)));
    set_rot(out, H_FOOT_R, Quat::from_axis_angle(Vec3::X, ankle_fn(g.phase + 0.5)));

    // Finger curls: natural slight relaxation when empty, tight grasp around held items.
    close_hands(out, g.grip_left, g.grip_right);

    // Subtle swinging bounce on long hair / ponytail driven by gait cycle and turn rate.
    let hair_pitch = (-0.06 * run_t * move_t - 0.05 * b2 * move_t + breath * 0.02).clamp(-0.35, 0.35);
    let hair_roll = (-0.08 * s * move_t - g.turn_rate * 0.05).clamp(-0.40, 0.40);
    set_rot(out, H_HAIR, Quat::from_axis_angle(Vec3::X, hair_pitch) * Quat::from_axis_angle(Vec3::Z, hair_roll));

    // Face life: blinking eyelids, eye gaze, speaking jaw (disabled beyond 25 m).
    if g.life_enabled {
        let blink = blink_amount(g.time, g.entity_seed);
        let lid_x = -blink * 1.02;
        set_rot(out, H_EYELID_L, Quat::from_axis_angle(Vec3::X, lid_x));
        set_rot(out, H_EYELID_R, Quat::from_axis_angle(Vec3::X, lid_x));

        if g.speaking {
            let env = (sin(g.time * 14.5 + seed_phase) * 0.55
                + sin(g.time * 23.0 + seed_phase * 2.0) * 0.30
                + 0.45)
                .clamp(0.0, 1.0);
            set_rot(out, H_JAW, Quat::from_axis_angle(Vec3::X, -env * 0.24));
        }
        if let Some(target) = g.eye_target {
            if target.is_finite() {
                let eye_origin = out.position_of_eye(skel);
                let rel = target - eye_origin;
                let dist_xz = (rel.x * rel.x + rel.z * rel.z).sqrt().max(0.05);
                let yaw = atan2(-rel.x, -rel.z).clamp(-0.52, 0.52);
                let pitch = atan2(rel.y, dist_xz).clamp(-0.34, 0.34);
                let q_eye = quat_yxz(yaw, pitch, 0.0);
                set_rot(out, H_EYE_L, q_eye);
                set_rot(out, H_EYE_R, q_eye);
            }
        }
    }
    if !g.grounded {
        fly(g, out);
    }
    share_spine(out);
}

/// Somebody in the air: pushes off with one leg, draws both up, and reaches for the ground. The phase of the walk, which
/// rests meanwhile, says with which leg.
fn fly(g: &HumanoidGait, out: &mut Pose) {
    // Follow vertical velocity so short hops and long falls share the same
    // arc. Begin reaching down before the apex, as the last push wears off.
    let rise = aero_math::smoothstep(0.0, 4.5, g.climb);
    let fall = aero_math::smoothstep(-0.65, 4.3, -g.climb);
    let tuck = 1.0 - rise - fall;
    let run = (g.forward_speed / 4.0).clamp(-0.5, 1.0);
    let mix = |up: f32, top: f32, down: f32| up * rise + top * tuck + down * fall;
    // Who falls for long looks for balance.
    let long = ((g.air_time - 0.7) * 1.5).clamp(0.0, 1.0);
    let wave = sin(g.time * 7.0 + g.entity_seed as f32) * long;
    let is_left = g.phase < 0.5;
    let turn_x = |angle: f32| Quat::from_axis_angle(Vec3::X, angle);
    // Drive one knee, then let the trailing heel come up underneath the
    // hips. The leading shin opens as the arms spread for the landing.
    let lead = (mix(0.76 + 0.28 * run, 1.04 + 0.24 * run, 0.32 + 0.21 * run) + wave * 0.15, mix(1.20, 1.46, 0.43));
    let trail = (mix(-0.20 - 0.40 * run, 0.46 - 0.24 * run, 0.14 - 0.14 * run) - wave * 0.15, mix(0.32, 1.20, 0.54));
    let foot = [mix(-0.20, -0.08, 0.06), mix(-0.55, -0.32, -0.06)];
    let (left, right) = if is_left { ((lead, foot[0]), (trail, foot[1])) } else { ((trail, foot[1]), (lead, foot[0])) };
    for ([thigh, shin, ankle], ((hip, knee), foot), out_by) in [([H_THIGH_L, H_SHIN_L, H_FOOT_L], left, -0.06), ([H_THIGH_R, H_SHIN_R, H_FOOT_R], right, 0.06)] {
        set_rot(out, thigh, turn_x(hip) * Quat::from_axis_angle(Vec3::Z, out_by));
        set_rot(out, shin, turn_x(-knee));
        set_rot(out, ankle, turn_x(foot));
    }
    let lean = mix(-0.10 - 0.12 * run, -0.22, -0.16);
    let twist = if is_left { 0.12 } else { -0.12 } * mix(1.0, 0.7, 0.2);
    set_rot(out, H_PELVIS, quat_yxz(-twist * 0.6, 0.02, 0.0));
    set_rot(out, H_TORSO, quat_yxz(twist * 1.6, lean, 0.0));
    set_rot(out, H_HEAD, quat_yxz(-twist, -lean * 0.6 - fall * 0.22, 0.0));
    // The arm across from the leading leg goes along with it.
    // The arms reverse a little earlier than the legs for balance.
    let swing = aero_math::smoothstep(-3.0, 3.5, -g.climb);
    let (across, beside) = (1.04 - swing * 0.94, -0.70 + swing * 1.12);
    let (arm_l, arm_r) = if is_left { (beside, across) } else { (across, beside) };
    let side = mix(0.28, 0.50, 0.85) + long * 0.35;
    set_rot(out, H_UPPER_ARM_L, arm_rot_apose(false, arm_l + wave * 0.4, side));
    set_rot(out, H_UPPER_ARM_R, arm_rot_apose(true, arm_r - wave * 0.4, side));
    let elbow = mix(1.20, 0.88, 0.55);
    set_rot(out, H_FOREARM_L, elbow_rot_apose(false, elbow));
    set_rot(out, H_FOREARM_R, elbow_rot_apose(true, elbow));
}

trait EyePosHelper {
    fn position_of_eye(&self, skel: &Skeleton) -> Vec3;
}
impl EyePosHelper for Pose {
    fn position_of_eye(&self, skel: &Skeleton) -> Vec3 {
        let p = skel.bind_model[H_EYE_L].position;
        Vec3::new(0.0, p.y, p.z)
    }
}

/// Converts a solved humanoid `Pose` into rigid bone-delta transforms (`model[i] * translate(-rest[i])`).
pub fn bone_deltas_from_pose(
    skel: &Skeleton,
    pose: &Pose,
    rest_anchors: &[Vec3; HUMANOID_BONES],
    model_scratch: &mut [Affine],
    out: &mut Vec<Affine>,
) {
    skel.compute_model(pose, model_scratch);
    out.clear();
    for i in 0..HUMANOID_BONES {
        let m = model_scratch[i];
        let pos = m.position - m.rotation * (m.scale * rest_anchors[i]);
        out.push(Affine { position: pos, rotation: m.rotation, scale: m.scale });
    }
}

/// Measures stance-foot horizontal sliding in millimetres per step at steady forward speed.
pub fn measure_foot_slide_mm(speed: f32, walk_speed: f32, run_speed: f32) -> f32 {
    let (skel, _) = humanoid_skeleton();
    let mut pose = Pose::new(skel.joint_count(), 0);
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];
    let stride = humanoid_stride(speed, walk_speed, run_speed);
    let cycle_s = stride / speed.max(0.05);
    let steps = 120usize;
    let dt = cycle_s / steps as f32;
    // Notice `humanoid_stride = 4 * max_step`, so ankle `tl.z` moves at EXACTLY `+speed`!
    // Check world Z of the locked stance ankle (H_FOOT_L) over [0.02, 0.48].
    let mut prev_z = 0.0f32;
    let mut has_prev = false;
    let mut slide_m = 0.0f32;
    for i in 0..steps {
        let phase = i as f32 / steps as f32;
        let g = HumanoidGait {
            forward_speed: speed,
            walk_speed,
            run_speed,
            phase,
            grounded: true,
            time: i as f32 * dt,
            ..Default::default()
        };
        evaluate_humanoid(&skel, &g, &mut pose);
        skel.compute_model(&pose, &mut model);
        let body_z = -speed * (i as f32 * dt);
        let z_l = body_z + model[H_FOOT_L].position.z;
        if phase >= 0.02 && phase <= 0.48 {
            if has_prev {
                slide_m += (z_l - prev_z).abs();
            }
            prev_z = z_l;
            has_prev = true;
        } else {
            has_prev = false;
        }
    }
    slide_m * 1000.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoClips {
    pub idle: Option<usize>,
    pub walk: Option<usize>,
    pub run: Option<usize>,
    pub strafe_left: Option<usize>,
    pub strafe_right: Option<usize>,
    pub back: Option<usize>,
    pub turn_left: Option<usize>,
    pub turn_right: Option<usize>,
    pub jump: Option<usize>,
    pub fall: Option<usize>,
    pub land: Option<usize>,
    pub crouch: Option<usize>,
}

fn norm_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

pub fn match_locomotion_clips(names: &[&str]) -> AutoClips {
    let normed: Vec<String> = names.iter().map(|s| norm_name(s)).collect();
    let find = |patterns: &[&str], avoid: &[&str]| -> Option<usize> {
        normed.iter().position(|n| {
            patterns.iter().any(|p| n.contains(p)) && !avoid.iter().any(|a| n.contains(a))
        })
    };
    AutoClips {
        idle: find(&["idle", "stand", "breath"], &["crouch"]),
        walk: find(&["walk", "stroll"], &["back", "strafe", "left", "right", "crouch"]),
        run: find(&["run", "sprint", "jog"], &["back", "strafe", "left", "right", "crouch"]),
        strafe_left: find(&["strafeleft", "walkleft", "runleft", "sidestepl"], &[]),
        strafe_right: find(&["straferight", "walkright", "runright", "sidestepr"], &[]),
        back: find(&["walkback", "runback", "backward", "retreat"], &[]),
        turn_left: find(&["turnleft", "turnl"], &[]),
        turn_right: find(&["turnright", "turnr"], &[]),
        jump: find(&["jump", "leap"], &["land"]),
        fall: find(&["fall", "air", "drop"], &[]),
        land: find(&["land", "touchdown"], &[]),
        crouch: find(&["crouch", "sneak"], &[]),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn apply_foot_ik_and_hip_drop(
    skel: &Skeleton,
    pose: &mut Pose,
    root: usize,
    thigh_l: usize,
    shin_l: usize,
    foot_l: usize,
    thigh_r: usize,
    shin_r: usize,
    foot_r: usize,
    delta_l: f32,
    delta_r: f32,
    pole_forward: Vec3,
    scratch: &mut [Affine],
) {
    let dl = if delta_l.is_finite() { delta_l.clamp(-0.35, 0.35) } else { 0.0 };
    let dr = if delta_r.is_finite() { delta_r.clamp(-0.35, 0.35) } else { 0.0 };
    if dl.abs() < 1e-4 && dr.abs() < 1e-4 {
        return;
    }
    let hip_drop = dl.min(dr).min(0.0);
    pose.py[root] += hip_drop;
    skel.compute_model(pose, scratch);
    let fl_base = scratch[foot_l].position;
    let fr_base = scratch[foot_r].position;
    let tl = Vec3::new(fl_base.x, fl_base.y - hip_drop + dl, fl_base.z);
    let tr = Vec3::new(fr_base.x, fr_base.y - hip_drop + dr, fr_base.z);
    let knee_l_pole = (scratch[thigh_l].position + scratch[shin_l].position) * 0.5 + pole_forward;
    let knee_r_pole = (scratch[thigh_r].position + scratch[shin_r].position) * 0.5 + pole_forward;
    solve_two_bone_ik(skel, pose, thigh_l, shin_l, foot_l, tl, knee_l_pole, scratch);
    solve_two_bone_ik(skel, pose, thigh_r, shin_r, foot_r, tr, knee_r_pole, scratch);
}

#[allow(clippy::too_many_arguments)]
pub fn apply_look_at_chain(
    skel: &Skeleton,
    pose: &mut Pose,
    head: usize,
    torso: Option<usize>,
    target_model: Vec3,
    max_yaw: f32,
    max_pitch: f32,
    scratch: &mut [Affine],
) {
    if !target_model.is_finite() {
        return;
    }
    if let Some(t) = torso {
        solve_look_at(skel, pose, t, -Vec3::Z, target_model, max_yaw * 0.5, max_pitch * 0.4, 0.35, scratch);
    }
    solve_look_at(skel, pose, head, -Vec3::Z, target_model, max_yaw, max_pitch, 0.85, scratch);
}

pub fn find_joint_chain(skel: &Skeleton, root_name: &str, count: usize) -> Vec<usize> {
    let want = norm_name(root_name);
    if want.is_empty() || count == 0 {
        return Vec::new();
    }
    let Some(start) = skel.names.iter().position(|n| norm_name(n) == want) else {
        return Vec::new();
    };
    joint_chain_from(skel, start, count)
}

/// A joint, its first child, the first child of that, and so on.
pub fn joint_chain_from(skel: &Skeleton, start: usize, count: usize) -> Vec<usize> {
    let mut chain = vec![start];
    let mut cur = start;
    while chain.len() < count {
        let next = skel.parents.iter().enumerate().find(|(i, p)| *i > cur && **p as usize == cur);
        match next {
            Some((idx, _)) => {
                chain.push(idx);
                cur = idx;
            }
            None => break,
        }
    }
    chain
}

pub fn find_joint_by_name(skel: &Skeleton, name: &str) -> Option<usize> {
    let want = norm_name(name);
    if want.is_empty() {
        return None;
    }
    skel.names.iter().position(|n| norm_name(n) == want)
}
