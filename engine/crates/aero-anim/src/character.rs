//! Procedural humanoid skeleton, gait synthesis, clip auto-discovery, foot IK, and look-at helpers.
use crate::ik::{solve_look_at, solve_two_bone_ik};
use crate::skeleton::{JointDesc, Pose, Skeleton, NO_PARENT};
use aero_math::{cos, sin, Affine, Quat, Vec3, PI, TAU};

pub const H_PELVIS: usize = 0;
pub const H_TORSO: usize = 1;
pub const H_HEAD: usize = 2;
pub const H_UPPER_ARM_L: usize = 3;
pub const H_FOREARM_L: usize = 4;
pub const H_UPPER_ARM_R: usize = 5;
pub const H_FOREARM_R: usize = 6;
pub const H_THIGH_L: usize = 7;
pub const H_SHIN_L: usize = 8;
pub const H_THIGH_R: usize = 9;
pub const H_SHIN_R: usize = 10;
pub const H_HAND_L: usize = 11;
pub const H_HAND_R: usize = 12;
pub const H_FOOT_L: usize = 13;
pub const H_FOOT_R: usize = 14;
pub const HUMANOID_BONES: usize = 11;

/// Builds the 11-bone humanoid matching `Ragdoll::humanoid_template(1.0)` (shifted -0.9 Y),
/// plus 4 virtual tip joints (`hand_l`, `hand_r`, `foot_l`, `foot_r`) for IK and sockets.
pub fn humanoid_skeleton() -> (Skeleton, [Vec3; HUMANOID_BONES]) {
    let anchors = [
        Vec3::new(0.0, 0.10, 0.0),   // pelvis
        Vec3::new(0.0, 0.22, 0.0),   // torso
        Vec3::new(0.0, 0.68, 0.0),   // head
        Vec3::new(-0.20, 0.58, 0.0), // upper_arm_l
        Vec3::new(-0.48, 0.58, 0.0), // forearm_l
        Vec3::new(0.20, 0.58, 0.0),  // upper_arm_r
        Vec3::new(0.48, 0.58, 0.0),  // forearm_r
        Vec3::new(-0.10, 0.00, 0.0), // thigh_l
        Vec3::new(-0.10, -0.43, 0.0),// shin_l
        Vec3::new(0.10, 0.00, 0.0),  // thigh_r
        Vec3::new(0.10, -0.43, 0.0), // shin_r
    ];
    let j = |name: &str, parent: u32, pos: Vec3| JointDesc {
        name: name.into(),
        parent,
        bind_local: Affine::at(pos),
    };
    let joints = [
        j("pelvis", NO_PARENT, anchors[0]),
        j("torso", 0, anchors[1] - anchors[0]),
        j("head", 1, anchors[2] - anchors[1]),
        j("upper_arm_l", 1, anchors[3] - anchors[1]),
        j("forearm_l", 3, anchors[4] - anchors[3]),
        j("upper_arm_r", 1, anchors[5] - anchors[1]),
        j("forearm_r", 5, anchors[6] - anchors[5]),
        j("thigh_l", 0, anchors[7] - anchors[0]),
        j("shin_l", 7, anchors[8] - anchors[7]),
        j("thigh_r", 0, anchors[9] - anchors[0]),
        j("shin_r", 9, anchors[10] - anchors[9]),
        j("hand_l", 4, Vec3::new(-0.28, 0.0, 0.0)),
        j("hand_r", 6, Vec3::new(0.28, 0.0, 0.0)),
        j("foot_l", 8, Vec3::new(0.0, -0.47, 0.0)),
        j("foot_r", 10, Vec3::new(0.0, -0.47, 0.0)),
    ];
    let skel = Skeleton::new(&joints, Vec::new()).expect("valid humanoid skeleton");
    (skel, anchors)
}

/// Inputs for procedural humanoid gait synthesis (local character space: -Z forward, +Y up, +X right).
#[derive(Clone, Copy, Debug, Default)]
pub struct HumanoidGait {
    /// Forward ground speed in m/s (negative walks backward).
    pub forward_speed: f32,
    /// Rightward strafe speed in m/s.
    pub side_speed: f32,
    /// Yaw angular rate in rad/s (for subtle lean/twist).
    pub turn_rate: f32,
    /// Reference walk and run speeds in m/s.
    pub walk_speed: f32,
    pub run_speed: f32,
    /// Normalized gait cycle in [0, 1).
    pub phase: f32,
    pub grounded: bool,
    pub air_time: f32,
    pub land_time: f32,
    pub crouching: bool,
    /// Monotonic time in seconds for idle breathing.
    pub time: f32,
}

/// Effective stride length (metres per full 2-step cycle) matching the procedural leg swing angle.
pub fn humanoid_stride(speed: f32, walk_speed: f32, run_speed: f32) -> f32 {
    let ws = walk_speed.max(0.2);
    let rs = run_speed.max(ws + 0.5);
    let run_t = ((speed - ws) / (rs - ws)).clamp(0.0, 1.0);
    let swing = 0.45 + (0.80 - 0.45) * run_t;
    // Leg length = 0.43 + 0.47 = 0.90 m; two steps per cycle cover 4 * L * sin(swing).
    (4.0 * 0.90 * sin(swing)).max(0.45)
}

/// Writes a full procedural idle/walk/run/strafe/crouch/jump/land pose into `out`.
/// Uses right-hand rule: +X pitches legs forward toward -Z; -X bends knees backward toward +Z.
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
    let breath = sin(g.time * 2.1);

    let swing_amp = (0.45 + (0.80 - 0.45) * run_t) * move_t;
    let knee_swing = (0.65 + (1.18 - 0.65) * run_t) * move_t;
    let stance_flex = (0.12 + 0.14 * run_t) * move_t;
    let bob_amp = (0.032 + 0.038 * run_t) * move_t;

    let crouch_t = if g.crouching { 1.0 } else { 0.0 };
    let air_t = if !g.grounded { (g.air_time * 4.0).clamp(0.0, 1.0) } else { 0.0 };
    let land_dip = if g.land_time > 0.0 { sin((g.land_time / 0.25).clamp(0.0, 1.0) * PI) * 0.14 } else { 0.0 };

    let mut pelvis_y =
        out.py[H_PELVIS] - bob_amp * (1.0 - b2) * 0.5 + breath * 0.006 * (1.0 - move_t);
    pelvis_y -= crouch_t * 0.26 + land_dip;
    let pelvis_x = -0.025 * s * move_t;
    let pelvis_yaw = -0.10 * s * move_t * dir_sign;
    let pelvis_roll = -0.045 * s * move_t + strafe_t * -0.08 * move_t;
    let pelvis_pitch = crouch_t * 0.16;

    out.px[H_PELVIS] += pelvis_x;
    out.py[H_PELVIS] = pelvis_y;
    set_rot(out, H_PELVIS, quat_yxz(pelvis_yaw, pelvis_pitch, pelvis_roll));

    // Counter-twist torso and lean forward into a run or crouch.
    let torso_pitch = -(0.06 + 0.18 * run_t) * move_t * dir_sign - crouch_t * 0.22 + breath * 0.02;
    let torso_yaw = -pelvis_yaw * 1.4 + (g.turn_rate * 0.08).clamp(-0.25, 0.25);
    let torso_roll = strafe_t * -0.07 * move_t + 0.02 * s * move_t;
    set_rot(out, H_TORSO, quat_yxz(torso_yaw, torso_pitch, torso_roll));

    // Head stabilizes against torso pitch and subtly tracks breathing.
    set_rot(out, H_HEAD, quat_yxz(-torso_yaw * 0.5, -torso_pitch * 0.65 - breath * 0.015, 0.0));

    // Relax T-pose arms down along sides (+Z lowers left arm, -Z lowers right arm).
    let arm_swing = (0.38 + 0.42 * run_t) * move_t * dir_sign;
    let arm_l_pitch = -arm_swing * s;
    let arm_r_pitch = arm_swing * s;
    let arm_spread = 1.38 - air_t * 0.55 - crouch_t * 0.12 + breath * 0.02;
    // Lower arms first around Z, then swing forward/back around X in character space.
    let q_arm_l = Quat::from_axis_angle(Vec3::X, arm_l_pitch) * Quat::from_axis_angle(Vec3::Z, arm_spread);
    let q_arm_r = Quat::from_axis_angle(Vec3::X, arm_r_pitch) * Quat::from_axis_angle(Vec3::Z, -arm_spread);
    set_rot(out, H_UPPER_ARM_L, q_arm_l);
    set_rot(out, H_UPPER_ARM_R, q_arm_r);

    // Slight elbow flexion forward toward -Z. In left arm local space, -Y bends -X -> -Z.
    let elbow_base = 0.25 + 0.60 * run_t * move_t + crouch_t * 0.25;
    let elbow_l = (elbow_base + 0.20 * move_t * (-s).max(0.0)).clamp(0.1, 1.8);
    let elbow_r = (elbow_base + 0.20 * move_t * s.max(0.0)).clamp(0.1, 1.8);
    set_rot(out, H_FOREARM_L, Quat::from_axis_angle(Vec3::Y, -elbow_l));
    set_rot(out, H_FOREARM_R, Quat::from_axis_angle(Vec3::Y, elbow_r));

    // Legs: +X swings leg forward (-Z), -X bends knee backward (+Z).
    let side_hip = strafe_t * 0.22 * move_t * s;
    let mut hip_l = swing_amp * s * dir_sign + crouch_t * 0.68 + air_t * 0.35;
    let mut hip_r = -swing_amp * s * dir_sign + crouch_t * 0.68 + air_t * 0.15;
    let mut knee_l = (knee_swing * c.max(0.0) + stance_flex * (-s).max(0.0)) * (1.0 - air_t);
    let mut knee_r = (knee_swing * (-c).max(0.0) + stance_flex * s.max(0.0)) * (1.0 - air_t);
    knee_l += crouch_t * 1.15 + air_t * 0.55 + land_dip * 2.4;
    knee_r += crouch_t * 1.15 + air_t * 0.35 + land_dip * 2.4;
    if g.forward_speed < -0.05 {
        hip_l = -swing_amp * s + crouch_t * 0.68;
        hip_r = swing_amp * s + crouch_t * 0.68;
        knee_l = knee_swing * (-c).max(0.0) + stance_flex * s.max(0.0);
        knee_r = knee_swing * c.max(0.0) + stance_flex * (-s).max(0.0);
    }
    set_rot(
        out,
        H_THIGH_L,
        Quat::from_axis_angle(Vec3::X, hip_l) * Quat::from_axis_angle(Vec3::Z, side_hip),
    );
    set_rot(out, H_THIGH_R, Quat::from_axis_angle(Vec3::X, hip_r) * Quat::from_axis_angle(Vec3::Z, -side_hip));
    set_rot(out, H_SHIN_L, Quat::from_axis_angle(Vec3::X, -knee_l.max(0.0)));
    set_rot(out, H_SHIN_R, Quat::from_axis_angle(Vec3::X, -knee_r.max(0.0)));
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

/// Converts a solved humanoid `Pose` into 11 rigid bone-delta transforms (`model[i] * translate(-rest[i])`).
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

/// Clip indices discovered automatically by name for a locomotion rig.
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

/// Auto-discovers locomotion clip indices by case/punctuation-insensitive name matching.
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

/// Lowers the pelvis to reach the lower foot hit and applies two-bone IK with a forward knee pole.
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

/// Turns head (and optional partial torso share) toward `target_model`, respecting yaw/pitch limits.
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

/// Finds a named joint (case-insensitive) and follows its first child up to `count` joints.
pub fn find_joint_chain(skel: &Skeleton, root_name: &str, count: usize) -> Vec<usize> {
    let want = norm_name(root_name);
    if want.is_empty() || count == 0 {
        return Vec::new();
    }
    let Some(start) = skel.names.iter().position(|n| norm_name(n) == want) else {
        return Vec::new();
    };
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

/// Finds a joint index by name (case/punctuation-insensitive).
pub fn find_joint_by_name(skel: &Skeleton, name: &str) -> Option<usize> {
    let want = norm_name(name);
    if want.is_empty() {
        return None;
    }
    skel.names.iter().position(|n| norm_name(n) == want)
}
