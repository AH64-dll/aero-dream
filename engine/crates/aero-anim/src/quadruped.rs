//! Procedural quadruped skeleton and speed-matched walk, trot, and gallop gait synthesis.
use crate::skeleton::{JointDesc, Pose, Skeleton, NO_PARENT};
use aero_math::{cos, sin, Affine, Quat, Vec3, TAU};

pub const Q_PELVIS: usize = 0;
pub const Q_SPINE: usize = 1;
pub const Q_CHEST: usize = 2;
pub const Q_NECK: usize = 3;
pub const Q_HEAD: usize = 4;
pub const Q_TAIL_0: usize = 5;
pub const Q_TAIL_1: usize = 6;
pub const Q_FL_UPPER: usize = 7;
pub const Q_FL_LOWER: usize = 8;
pub const Q_FR_UPPER: usize = 9;
pub const Q_FR_LOWER: usize = 10;
pub const Q_BL_UPPER: usize = 11;
pub const Q_BL_LOWER: usize = 12;
pub const Q_BR_UPPER: usize = 13;
pub const Q_BR_LOWER: usize = 14;
pub const Q_PAW_FL: usize = 15;
pub const Q_PAW_FR: usize = 16;
pub const Q_PAW_BL: usize = 17;
pub const Q_PAW_BR: usize = 18;
pub const QUADRUPED_BONES: usize = 15;

/// Builds the 15-bone quadruped skeleton (plus 4 virtual paw/hoof tips for ground checks & IK).
/// Matches `aero_shape::people::quadruped::QuadDims`.
pub fn quadruped_skeleton(height: f32, is_horse: bool) -> (Skeleton, [Vec3; QUADRUPED_BONES]) {
    let h = height.max(0.25);
    let shoulder_y = h * if is_horse { 0.66 } else { 0.62 };
    let hip_y = h * if is_horse { 0.65 } else { 0.60 };
    let front_z = -h * if is_horse { 0.35 } else { 0.34 };
    let back_z = h * 0.36;
    let leg_x = h * if is_horse { 0.125 } else { 0.145 };
    let knee_y = h * if is_horse { 0.34 } else { 0.30 };
    let r_body = h * if is_horse { 0.20 } else { 0.195 };
    let neck_top = Vec3::new(0.0, h * if is_horse { 0.94 } else { 0.84 }, -h * if is_horse { 0.62 } else { 0.56 });
    let tail_base = Vec3::new(0.0, hip_y * 0.98, back_z + r_body * 0.85);
    let tail_mid = tail_base + Vec3::new(0.0, -h * if is_horse { 0.14 } else { -0.08 }, h * 0.16);
    let hock_z = back_z + h * 0.08;

    let anchors = [
        Vec3::new(0.0, hip_y * 0.95, back_z),                     // pelvis
        Vec3::new(0.0, (hip_y + shoulder_y) * 0.47, 0.0),         // spine
        Vec3::new(0.0, shoulder_y * 0.92, front_z),               // chest
        Vec3::new(0.0, shoulder_y * 1.02, front_z - h * 0.04),    // neck
        neck_top,                                                 // head
        tail_base,                                                // tail_0
        tail_mid,                                                 // tail_1
        Vec3::new(-leg_x, shoulder_y * 0.86, front_z),            // fl_upper
        Vec3::new(-leg_x, knee_y, front_z),                       // fl_lower
        Vec3::new(leg_x, shoulder_y * 0.86, front_z),             // fr_upper
        Vec3::new(leg_x, knee_y, front_z),                        // fr_lower
        Vec3::new(-leg_x, hip_y * 0.90, back_z),                  // bl_upper
        Vec3::new(-leg_x, knee_y, hock_z),                        // bl_lower
        Vec3::new(leg_x, hip_y * 0.90, back_z),                   // br_upper
        Vec3::new(leg_x, knee_y, hock_z),                         // br_lower
    ];
    let j = |name: &str, parent: u32, pos: Vec3| JointDesc {
        name: name.into(),
        parent,
        bind_local: Affine::at(pos),
    };
    let joints = [
        j("pelvis", NO_PARENT, anchors[0]),
        j("spine", 0, anchors[1] - anchors[0]),
        j("chest", 1, anchors[2] - anchors[1]),
        j("neck", 2, anchors[3] - anchors[2]),
        j("head", 3, anchors[4] - anchors[3]),
        j("tail_0", 0, anchors[5] - anchors[0]),
        j("tail_1", 5, anchors[6] - anchors[5]),
        j("fl_upper", 2, anchors[7] - anchors[2]),
        j("fl_lower", 7, anchors[8] - anchors[7]),
        j("fr_upper", 2, anchors[9] - anchors[2]),
        j("fr_lower", 9, anchors[10] - anchors[9]),
        j("bl_upper", 0, anchors[11] - anchors[0]),
        j("bl_lower", 11, anchors[12] - anchors[11]),
        j("br_upper", 0, anchors[13] - anchors[0]),
        j("br_lower", 13, anchors[14] - anchors[13]),
        // Virtual paw/hoof tips resting at y = 0.
        j("paw_fl", 8, Vec3::new(0.0, -knee_y, 0.0)),
        j("paw_fr", 10, Vec3::new(0.0, -knee_y, 0.0)),
        j("paw_bl", 12, Vec3::new(0.0, -knee_y, -h * 0.08)),
        j("paw_br", 14, Vec3::new(0.0, -knee_y, -h * 0.08)),
    ];
    let skel = Skeleton::new(&joints, Vec::new()).expect("valid quadruped skeleton");
    (skel, anchors)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuadGaitKind {
    Idle,
    Walk,
    Trot,
    Gallop,
}

#[derive(Clone, Copy, Debug)]
pub struct QuadrupedGait {
    pub forward_speed: f32,
    pub turn_rate: f32,
    pub phase: f32,
    pub height: f32,
    pub is_horse: bool,
    pub time: f32,
}

/// Classifies walk / trot / gallop from ground speed and creature size.
pub fn quadruped_gait_kind(speed: f32, is_horse: bool) -> QuadGaitKind {
    let s = speed.abs();
    let (walk_max, trot_max) = if is_horse { (2.2, 5.2) } else { (1.5, 3.6) };
    if s < 0.08 {
        QuadGaitKind::Idle
    } else if s <= walk_max {
        QuadGaitKind::Walk
    } else if s <= trot_max {
        QuadGaitKind::Trot
    } else {
        QuadGaitKind::Gallop
    }
}

/// Effective stride length matching limb swing angle for zero-slip contact.
pub fn quadruped_stride(speed: f32, height: f32, is_horse: bool) -> f32 {
    let h = height.max(0.25);
    let leg_len = h * if is_horse { 0.64 } else { 0.60 };
    let swing = match quadruped_gait_kind(speed, is_horse) {
        QuadGaitKind::Idle => 0.35,
        QuadGaitKind::Walk => 0.38,
        QuadGaitKind::Trot => 0.50,
        QuadGaitKind::Gallop => 0.72,
    };
    (4.0 * leg_len * sin(swing)).max(0.25)
}

#[inline]
fn set_q(pose: &mut Pose, j: usize, q: Quat) {
    let q = q.normalize();
    pose.rx[j] = q.x;
    pose.ry[j] = q.y;
    pose.rz[j] = q.z;
    pose.rw[j] = q.w;
}

/// Evaluates a speed-appropriate quadruped walk (4-beat), trot (diagonal 2-beat), or gallop (3-beat bound).
pub fn evaluate_quadruped(skel: &Skeleton, g: &QuadrupedGait, out: &mut Pose) {
    out.reset_from(&skel.rest_soa);
    let spd = g.forward_speed.abs();
    let kind = quadruped_gait_kind(spd, g.is_horse);
    let h = g.height.max(0.25);
    let tau = g.phase * TAU;
    let breath = sin(g.time * (if g.is_horse { 1.4 } else { 2.6 }));

    // Phase offsets per leg: (FL, FR, BL, BR).
    let (offsets, swing_amp, knee_amp, bob_amp, spine_flex, flight_amp) = match kind {
        QuadGaitKind::Idle => ([0.0, 0.0, 0.0, 0.0], 0.0, 0.0, 0.0, 0.0, 0.0),
        QuadGaitKind::Walk => ([0.25, 0.75, 0.0, 0.50], 0.38, 0.45, h * 0.020, 0.03, 0.0),
        QuadGaitKind::Trot => ([0.0, 0.50, 0.50, 0.0], 0.50, 0.62, h * 0.045, 0.05, h * 0.025),
        QuadGaitKind::Gallop => ([0.55, 0.70, 0.0, 0.14], 0.72, 0.90, h * 0.080, 0.22, h * 0.085),
    };

    let move_t = (spd / 0.5).clamp(0.0, 1.0);
    let is_bouncy = matches!(kind, QuadGaitKind::Trot | QuadGaitKind::Gallop);
    let bob = if is_bouncy {
        // Spring-mass bounce: lowest at stance (0, 0.5), airborne peak at float (0.25, 0.75).
        -bob_amp * cos(tau * 2.0) * 0.45
    } else {
        -bob_amp * (1.0 - cos(tau * 2.0)) * 0.5
    };
    let flight = if flight_amp > 0.0 { sin(tau).max(0.0) * flight_amp } else { 0.0 };
    let lean = -(spd * g.turn_rate / 9.81).clamp(-0.28, 0.28);

    out.py[Q_PELVIS] += (bob + flight) * move_t + breath * h * 0.004 * (1.0 - move_t);
    let flex = sin(tau) * spine_flex * move_t;
    set_q(out, Q_PELVIS, Quat::from_axis_angle(Vec3::X, -flex * 0.6) * Quat::from_axis_angle(Vec3::Z, lean));
    set_q(out, Q_SPINE, Quat::from_axis_angle(Vec3::X, flex));
    set_q(out, Q_CHEST, Quat::from_axis_angle(Vec3::X, -flex * 0.5));

    // Neck pumps during walk/gallop, stabilizes eyes on horizon.
    let neck_p = sin(tau) * (if kind == QuadGaitKind::Gallop { 0.22 } else { 0.05 }) * move_t + breath * 0.02;
    set_q(out, Q_NECK, Quat::from_axis_angle(Vec3::X, neck_p));
    set_q(out, Q_HEAD, Quat::from_axis_angle(Vec3::X, -neck_p * 0.7));

    // Lively tail wag (faster for dog, flowing stream for horse).
    let wag_freq = if g.is_horse { 2.0 } else { 6.5 };
    let wag_amp = if g.is_horse { 0.14 } else { 0.42 };
    let wag = sin(g.time * wag_freq) * wag_amp;
    set_q(out, Q_TAIL_0, Quat::from_axis_angle(Vec3::Y, wag));
    set_q(out, Q_TAIL_1, Quat::from_axis_angle(Vec3::Y, wag * 0.7));

    let pairs = [
        (Q_FL_UPPER, Q_FL_LOWER, offsets[0], false),
        (Q_FR_UPPER, Q_FR_LOWER, offsets[1], false),
        (Q_BL_UPPER, Q_BL_LOWER, offsets[2], true),
        (Q_BR_UPPER, Q_BR_LOWER, offsets[3], true),
    ];
    for (upper, lower, off, is_hind) in pairs {
        let lp = (g.phase + off) * TAU;
        let s = sin(lp);
        let c = cos(lp);
        // +X swings leg forward (-Z). Front knees bend back (-X); hind hocks flex forward (+X).
        let hip = s * swing_amp * move_t;
        let swing_lift = c.max(0.0);
        let bend = swing_lift * knee_amp * move_t;
        let lower_x = if is_hind { bend * 0.65 } else { -bend };
        set_q(out, upper, Quat::from_axis_angle(Vec3::X, hip));
        set_q(out, lower, Quat::from_axis_angle(Vec3::X, lower_x));
    }
}

/// Converts a solved quadruped `Pose` into 15 rigid bone-delta transforms.
pub fn quadruped_bone_deltas(
    skel: &Skeleton,
    pose: &Pose,
    rest_anchors: &[Vec3; QUADRUPED_BONES],
    model_scratch: &mut [Affine],
    out: &mut Vec<Affine>,
) {
    skel.compute_model(pose, model_scratch);
    out.clear();
    for i in 0..QUADRUPED_BONES {
        let m = model_scratch[i];
        let pos = m.position - m.rotation * (m.scale * rest_anchors[i]);
        out.push(Affine { position: pos, rotation: m.rotation, scale: m.scale });
    }
}
