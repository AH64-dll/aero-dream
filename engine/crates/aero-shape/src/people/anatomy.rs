//! Published anthropometric body measures (ANSUR II 2012 & 8-year-old pediatric ratios).
//! All dimensions in metres; model Y has feet soles at `-0.90` and crown at `-0.90 + height`.
use crate::people::spec::HumanoidSpec;
use aero_math::{cos, sin, Vec3};

/// Arms rest 35 degrees out from the vertical torso, elbows slightly bent forward.
pub const ARM_REST_FROM_VERT: f32 = 35.0 * aero_math::PI / 180.0;
pub const ELBOW_REST_BEND: f32 = 12.0 * aero_math::PI / 180.0;
/// Anchor Y of feet soles in model space (matches `Ragdoll::humanoid_template(1.0)`).
pub const SOLE_Y: f32 = -0.90;

/// Full width (`w`, X) and depth (`d`, Z) table plus vertical landmarks for one person.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyMeasures {
    pub height: f32,
    pub heads_tall: f32,
    pub is_child: bool,
    pub female: bool,
    pub muscle: f32,
    pub fat: f32,
    pub age: f32,

    // Vertical heights measured from the soles (`0.0` .. `height`).
    pub h_crown: f32,
    pub h_chin: f32,
    pub h_neck_base: f32,
    pub h_shoulder: f32,
    pub h_chest: f32,
    pub h_waist: f32,
    pub h_hip: f32,
    pub h_crotch: f32,
    pub h_knee: f32,
    pub h_calf: f32,
    pub h_ankle: f32,

    // Breadths (X) and depths (Z) in metres.
    pub head_h: f32,
    pub head_w: f32,
    pub head_d: f32,
    pub neck_h: f32,
    pub neck_w: f32,
    pub neck_d: f32,
    /// Full bideltoid width including arms hanging straight down at the sides.
    pub bideltoid_w: f32,
    /// Joint-center-to-joint-center shoulder span (glenohumeral pivot).
    pub shoulder_joint_w: f32,
    pub chest_w: f32,
    pub chest_d: f32,
    pub bust_proj: f32,
    pub waist_w: f32,
    pub waist_d: f32,
    pub hip_w: f32,
    pub hip_d: f32,
    pub thigh_w: f32,
    pub thigh_d: f32,
    pub knee_w: f32,
    pub knee_d: f32,
    pub calf_w: f32,
    pub calf_d: f32,
    pub ankle_w: f32,
    pub ankle_d: f32,
    pub upper_arm_w: f32,
    pub upper_arm_d: f32,
    pub elbow_w: f32,
    pub elbow_d: f32,
    pub forearm_w: f32,
    pub forearm_d: f32,
    pub wrist_w: f32,
    pub wrist_d: f32,

    // Segment lengths derived so idle elbows sit at waist and wrists sit at crotch.
    pub hip_joint_x: f32,
    pub upper_arm_len: f32,
    pub forearm_len: f32,
    pub hand_len: f32,
    pub foot_len: f32,
    pub foot_w: f32,
}

/// Base table rows expressed as fractions of stature (or absolute ratios from ANSUR II).
/// Sources: ANSUR II (2012) male mean (175.6 cm) & female mean (162.6 cm), scaled to
/// the 7.5-head canon (`shoulder = 2.0 heads` men, `1.7 heads` women *with* arms,
/// visible neck = `1/3 head`, crotch = `0.50 H`, elbow = waist, wrist = crotch).
#[derive(Clone, Copy)]
struct BaseRow {
    heads_tall: f32,
    crotch_frac: f32,
    waist_frac: f32,
    hip_frac: f32,
    chest_frac: f32,
    knee_frac: f32,
    calf_frac: f32,
    ankle_frac: f32,
    head_w_of_h: f32,
    head_d_of_h: f32,
    neck_w_of_h: f32,
    neck_d_of_h: f32,
    bideltoid_heads: f32,
    chest_w: f32,
    chest_d: f32,
    bust_proj: f32,
    waist_w: f32,
    waist_d: f32,
    hip_w: f32,
    hip_d: f32,
    thigh_w: f32,
    thigh_d: f32,
    knee_w: f32,
    knee_d: f32,
    calf_w: f32,
    calf_d: f32,
    ankle_w: f32,
    ankle_d: f32,
    uarm_w: f32,
    uarm_d: f32,
    elbow_w: f32,
    elbow_d: f32,
    farm_w: f32,
    farm_d: f32,
    wrist_w: f32,
    wrist_d: f32,
    hip_jx: f32,
}

// Male adult (ANSUR II 2012 ref 1.75 m, 7.5 heads, 2.0 heads bideltoid w/ arms).
const MALE_ROW: BaseRow = BaseRow {
    heads_tall: 7.5,
    crotch_frac: 0.495,
    waist_frac: 0.625,
    hip_frac: 0.525,
    chest_frac: 0.725,
    knee_frac: 0.275,
    calf_frac: 0.195,
    ankle_frac: 0.052,
    head_w_of_h: 0.70,   // breadth = 0.70 * head_h (~16.3 cm at 1.75 m)
    head_d_of_h: 0.86,   // length  = 0.86 * head_h (~20.0 cm at 1.75 m)
    neck_w_of_h: 0.455,  // ~10.6 cm wide (balanced masculine neck)
    neck_d_of_h: 0.465,  // ~10.8 cm deep
    bideltoid_heads: 2.00,
    chest_w: 0.304,
    chest_d: 0.228,
    bust_proj: 0.0,      // zero bust on men!
    waist_w: 0.282,
    waist_d: 0.214,
    hip_w: 0.326,
    hip_d: 0.224,
    thigh_w: 0.168,
    thigh_d: 0.176,
    knee_w: 0.106,
    knee_d: 0.112,
    calf_w: 0.114,
    calf_d: 0.118,
    ankle_w: 0.068,
    ankle_d: 0.074,
    uarm_w: 0.098,
    uarm_d: 0.102,
    elbow_w: 0.078,
    elbow_d: 0.080,
    farm_w: 0.088,
    farm_d: 0.084,
    wrist_w: 0.056,
    wrist_d: 0.046,
    hip_jx: 0.084,
};

// Female adult (ANSUR II 2012 ref 1.63 m, scaled to 1.75 m slot, 7.5 heads, 1.7 heads bideltoid).
const FEMALE_ROW: BaseRow = BaseRow {
    heads_tall: 7.5,
    crotch_frac: 0.490,
    waist_frac: 0.625,
    hip_frac: 0.515,
    chest_frac: 0.720,
    knee_frac: 0.275,
    calf_frac: 0.195,
    ankle_frac: 0.052,
    head_w_of_h: 0.68,
    head_d_of_h: 0.84,
    neck_w_of_h: 0.365,  // ~8.0 cm wide (slender graceful female neck)
    neck_d_of_h: 0.375,
    bideltoid_heads: 1.70,
    chest_w: 0.264,
    chest_d: 0.204,
    bust_proj: 0.036,    // natural subtle bust, NOT exaggerated spheres
    waist_w: 0.236,
    waist_d: 0.176,
    hip_w: 0.354,
    hip_d: 0.236,
    thigh_w: 0.168,
    thigh_d: 0.172,
    knee_w: 0.098,
    knee_d: 0.104,
    calf_w: 0.108,
    calf_d: 0.112,
    ankle_w: 0.062,
    ankle_d: 0.068,
    uarm_w: 0.082,
    uarm_d: 0.084,
    elbow_w: 0.064,
    elbow_d: 0.066,
    farm_w: 0.070,
    farm_d: 0.068,
    wrist_w: 0.048,
    wrist_d: 0.040,
    hip_jx: 0.088,
};

// 8-year-old child (scaled to 1.75 m slot, 6.0 heads tall, tubular torso, narrow shoulders/hips).
const CHILD_ROW: BaseRow = BaseRow {
    heads_tall: 6.0,
    crotch_frac: 0.460,
    waist_frac: 0.595,
    hip_frac: 0.505,
    chest_frac: 0.695,
    knee_frac: 0.255,
    calf_frac: 0.185,
    ankle_frac: 0.052,
    head_w_of_h: 0.74,
    head_d_of_h: 0.88,
    neck_w_of_h: 0.370,  // slender child neck
    neck_d_of_h: 0.380,
    bideltoid_heads: 1.56,
    chest_w: 0.296,
    chest_d: 0.244,
    bust_proj: 0.0,
    waist_w: 0.278,
    waist_d: 0.236,
    hip_w: 0.298,
    hip_d: 0.240,
    thigh_w: 0.156,
    thigh_d: 0.160,
    knee_w: 0.100,
    knee_d: 0.104,
    calf_w: 0.100,
    calf_d: 0.104,
    ankle_w: 0.062,
    ankle_d: 0.066,
    uarm_w: 0.086,
    uarm_d: 0.088,
    elbow_w: 0.070,
    elbow_d: 0.072,
    farm_w: 0.074,
    farm_d: 0.074,
    wrist_w: 0.052,
    wrist_d: 0.044,
    hip_jx: 0.088,
};

/// Computes the exact anthropometric measures table for any `HumanoidSpec`.
pub fn measures_for(spec: &HumanoidSpec) -> BodyMeasures {
    let row = if spec.is_child {
        CHILD_ROW
    } else if spec.female {
        FEMALE_ROW
    } else {
        MALE_ROW
    };
    let h = spec.height.clamp(0.95, 2.25);
    let k = h / 1.75;
    // Decompose `build` (0..1, 0.45 avg) + explicit `muscle` (0..1) into fat/slim and muscle deltas.
    let fat = (spec.build.clamp(0.0, 1.0) - 0.45) * 1.45 * (1.0 - spec.muscle * 0.65);
    let mus = spec.muscle.clamp(0.0, 1.0) * if spec.is_child { 0.0 } else { 1.0 };
    let age = if spec.is_child { 0.0 } else { spec.age.clamp(0.0, 1.0) };

    let head_h = h / row.heads_tall;
    let neck_h = head_h * (1.0 / 3.0);
    let h_crown = h;
    let h_chin = h - head_h;
    let h_neck_base = h_chin - neck_h;
    // Natural human trapezius slope from neck base down to rounded acromion/deltoid (clears chest slice!).
    let h_shoulder = h_neck_base - head_h * 0.31;
    let h_chest = h * row.chest_frac;
    let h_waist = h * row.waist_frac;
    let h_hip = h * row.hip_frac;
    let h_crotch = h * row.crotch_frac;
    let h_knee = h * row.knee_frac;
    let h_calf = h * row.calf_frac;
    let h_ankle = h * row.ankle_frac;

    let head_w = head_h * row.head_w_of_h * (1.0 + fat * 0.04);
    let head_d = head_h * row.head_d_of_h;
    let neck_w = head_h * row.neck_w_of_h * (1.0 + fat * 0.14 + mus * 0.12);
    let neck_d = head_h * row.neck_d_of_h * (1.0 + fat * 0.12 + mus * 0.10);

    let chest_w = row.chest_w * k * (1.0 + fat * 0.18 + mus * 0.14);
    let chest_d = row.chest_d * k * (1.0 + fat * 0.20 + mus * 0.12);
    let bust_proj = row.bust_proj * k * (1.0 + fat.max(-0.2) * 0.35) * (1.0 - mus * 0.22);
    let waist_w = row.waist_w * k * (1.0 + fat * 0.34 + age * 0.12 - mus * 0.06);
    let waist_d = row.waist_d * k * (1.0 + fat * 0.38 + age * 0.18 - mus * 0.05);
    let hip_w = row.hip_w * k * (1.0 + fat * 0.22 + mus * 0.05);
    let hip_d = row.hip_d * k * (1.0 + fat * 0.22 + mus * 0.08);

    let uarm_w = row.uarm_w * k * (1.0 + fat * 0.20 + mus * 0.24);
    let uarm_d = row.uarm_d * k * (1.0 + fat * 0.20 + mus * 0.24);
    let elbow_w = row.elbow_w * k * (1.0 + fat * 0.08 + mus * 0.08);
    let elbow_d = row.elbow_d * k * (1.0 + fat * 0.08 + mus * 0.08);
    let farm_w = row.farm_w * k * (1.0 + fat * 0.14 + mus * 0.18);
    let farm_d = row.farm_d * k * (1.0 + fat * 0.14 + mus * 0.18);
    let wrist_w = row.wrist_w * k * (1.0 + fat * 0.08 + mus * 0.05);
    let wrist_d = row.wrist_d * k * (1.0 + fat * 0.08 + mus * 0.05);

    let thigh_w = row.thigh_w * k * (1.0 + fat * 0.24 + mus * 0.18);
    let thigh_d = row.thigh_d * k * (1.0 + fat * 0.24 + mus * 0.18);
    let knee_w = row.knee_w * k * (1.0 + fat * 0.08 + mus * 0.06);
    let knee_d = row.knee_d * k * (1.0 + fat * 0.08 + mus * 0.06);
    let calf_w = row.calf_w * k * (1.0 + fat * 0.16 + mus * 0.20);
    let calf_d = row.calf_d * k * (1.0 + fat * 0.16 + mus * 0.20);
    let ankle_w = row.ankle_w * k * (1.0 + fat * 0.08);
    let ankle_d = row.ankle_d * k * (1.0 + fat * 0.08);

    // Full bideltoid width with arms hanging at the sides matches the canon:
    // 2.0 heads for average men, 1.7 heads for average women.
    let bideltoid_w = row.bideltoid_heads * head_h * (1.0 + fat * 0.06 + mus * 0.10);
    // Glenohumeral shoulder joint X: bideltoid outer edge minus 1 arm width.
    let shoulder_joint_w = (bideltoid_w - uarm_w * 0.92).max(chest_w + 0.02 * k);

    // Segment lengths derived directly so hanging elbow sits at waist & wrist sits at crotch!
    let upper_arm_len = (h_shoulder - h_waist).max(0.14);
    let forearm_len = (h_waist - h_crotch).max(0.11);
    let hand_len = (head_h * 0.76).max(0.11);
    let hip_joint_x = row.hip_jx * k * (1.0 + fat * 0.08);

    BodyMeasures {
        height: h,
        heads_tall: row.heads_tall,
        is_child: spec.is_child,
        female: spec.female,
        muscle: mus,
        fat,
        age,
        h_crown,
        h_chin,
        h_neck_base,
        h_shoulder,
        h_chest,
        h_waist,
        h_hip,
        h_crotch,
        h_knee,
        h_calf,
        h_ankle,
        head_h,
        head_w,
        head_d,
        neck_h,
        neck_w,
        neck_d,
        bideltoid_w,
        shoulder_joint_w,
        chest_w,
        chest_d,
        bust_proj,
        waist_w,
        waist_d,
        hip_w,
        hip_d,
        thigh_w,
        thigh_d,
        knee_w,
        knee_d,
        calf_w,
        calf_d,
        ankle_w,
        ankle_d,
        upper_arm_w: uarm_w,
        upper_arm_d: uarm_d,
        elbow_w,
        elbow_d,
        forearm_w: farm_w,
        forearm_d: farm_d,
        wrist_w,
        wrist_d,
        hip_joint_x,
        upper_arm_len,
        forearm_len,
        hand_len,
        foot_len: head_h * 1.00,
        foot_w: head_h * 0.39,
    }
}

/// Converts height-above-soles (`0..height`) to model-space Y (`-0.90 .. -0.90 + height`).
#[inline]
pub fn y_at(h_from_sole: f32) -> f32 {
    SOLE_Y + h_from_sole
}

/// Exact 25-bone rest-pose world anchors in model space (arms 35° from vertical, elbows bent 12°).
#[derive(Clone, Copy, Debug)]
pub struct BodyAnchors {
    pub pelvis: Vec3,
    pub torso: Vec3,
    pub chest: Vec3,
    pub neck: Vec3,
    pub collar_l: Vec3,
    pub collar_r: Vec3,
    pub ball_l: Vec3,
    pub ball_r: Vec3,
    pub head: Vec3,
    pub shoulder_l: Vec3,
    pub elbow_l: Vec3,
    pub wrist_l: Vec3,
    pub shoulder_r: Vec3,
    pub elbow_r: Vec3,
    pub wrist_r: Vec3,
    pub hip_l: Vec3,
    pub knee_l: Vec3,
    pub ankle_l: Vec3,
    pub hip_r: Vec3,
    pub knee_r: Vec3,
    pub ankle_r: Vec3,
    pub jaw: Vec3,
    pub eye_l: Vec3,
    pub eye_r: Vec3,
    pub hair: Vec3,
    pub hand_tip_l: Vec3,
    pub hand_tip_r: Vec3,
    pub foot_sole_y: f32,
}

impl BodyAnchors {
    /// Returns the 25-bone anchor array matching `aero_anim::character::HUMANOID_BONES`.
    pub fn as_array(&self) -> [Vec3; 31] {
        let finger_l = self.wrist_l + (self.hand_tip_l - self.wrist_l) * 0.48;
        let finger_r = self.wrist_r + (self.hand_tip_r - self.wrist_r) * 0.48;
        let thumb_l = self.wrist_l + (self.hand_tip_l - self.wrist_l) * 0.24 + Vec3::new(0.0, 0.0, -0.020);
        let thumb_r = self.wrist_r + (self.hand_tip_r - self.wrist_r) * 0.24 + Vec3::new(0.0, 0.0, -0.020);
        [
            self.pelvis,
            self.torso,
            self.chest,
            self.neck,
            self.head,
            self.collar_l,
            self.shoulder_l,
            self.elbow_l,
            self.wrist_l,
            self.collar_r,
            self.shoulder_r,
            self.elbow_r,
            self.wrist_r,
            self.hip_l,
            self.knee_l,
            self.ankle_l,
            self.ball_l,
            self.hip_r,
            self.knee_r,
            self.ankle_r,
            self.ball_r,
            self.jaw,
            self.eye_l,
            self.eye_r,
            self.eye_l,
            self.eye_r,
            finger_l,
            thumb_l,
            finger_r,
            thumb_r,
            self.hair,
        ]
    }
}

/// Computes exact rest-pose joint pivots from `BodyMeasures` (arms 35° from vertical, elbows bent 12°).
pub fn anchors_for(m: &BodyMeasures) -> BodyAnchors {
    let sa = sin(ARM_REST_FROM_VERT);
    let ca = cos(ARM_REST_FROM_VERT);
    // Upper arm hangs 35° outward from vertical (-Y).
    let dir_u_l = Vec3::new(-sa, -ca, 0.0).normalize();
    let dir_u_r = Vec3::new(sa, -ca, 0.0).normalize();
    // Forearm bends slightly forward (-Z) by `ELBOW_REST_BEND` (12°) around anatomical flexion axis.
    let bend_s = sin(ELBOW_REST_BEND);
    let bend_c = cos(ELBOW_REST_BEND);
    let dir_f_l = (dir_u_l * bend_c + Vec3::new(0.0, 0.0, -bend_s)).normalize();
    let dir_f_r = (dir_u_r * bend_c + Vec3::new(0.0, 0.0, -bend_s)).normalize();

    let sh_x = m.shoulder_joint_w * 0.5;
    let sh_y = y_at(m.h_shoulder);
    let sh_l = Vec3::new(-sh_x, sh_y, 0.004);
    let sh_r = Vec3::new(sh_x, sh_y, 0.004);
    let el_l = sh_l + dir_u_l * m.upper_arm_len;
    let el_r = sh_r + dir_u_r * m.upper_arm_len;
    let wr_l = el_l + dir_f_l * m.forearm_len;
    let wr_r = el_r + dir_f_r * m.forearm_len;
    let ht_l = wr_l + dir_f_l * m.hand_len;
    let ht_r = wr_r + dir_f_r * m.hand_len;

    let hip_y = y_at(m.h_crotch + m.head_h * 0.14);
    let knee_y = y_at(m.h_knee);
    let ankle_y = y_at(m.h_ankle);
    let hx = m.hip_joint_x;


    BodyAnchors {
        pelvis: Vec3::new(0.0, y_at(m.h_hip), 0.0),
        torso: Vec3::new(0.0, y_at(m.h_waist), 0.0),
        chest: Vec3::new(0.0, y_at(m.h_waist + (m.h_shoulder - m.h_waist) * 0.45), 0.004),
        neck: Vec3::new(0.0, y_at(m.h_neck_base - m.head_h * 0.04), 0.008),
        collar_l: Vec3::new(-m.neck_w * 0.24, sh_y + m.head_h * 0.02, 0.004),
        collar_r: Vec3::new(m.neck_w * 0.24, sh_y + m.head_h * 0.02, 0.004),
        ball_l: Vec3::new(-hx, SOLE_Y + 0.028, 0.020 - m.foot_len * 0.62),
        ball_r: Vec3::new(hx, SOLE_Y + 0.028, 0.020 - m.foot_len * 0.62),
        head: Vec3::new(0.0, y_at(m.h_chin + m.head_h * 0.08), 0.006),
        shoulder_l: sh_l,
        elbow_l: el_l,
        wrist_l: wr_l,
        shoulder_r: sh_r,
        elbow_r: el_r,
        wrist_r: wr_r,
        hip_l: Vec3::new(-hx, hip_y, 0.0),
        knee_l: Vec3::new(-hx, knee_y, 0.0),
        ankle_l: Vec3::new(-hx, ankle_y, 0.0),
        hip_r: Vec3::new(hx, hip_y, 0.0),
        knee_r: Vec3::new(hx, knee_y, 0.0),
        ankle_r: Vec3::new(hx, ankle_y, 0.0),
        jaw: Vec3::new(0.0, y_at(m.h_chin + m.head_h * 0.24), -m.head_d * 0.14),
        eye_l: crate::people::head_mesh::eye_center(-1.0, m),
        eye_r: crate::people::head_mesh::eye_center(1.0, m),
        hair: Vec3::new(0.0, y_at(m.h_chin + m.head_h * 0.56), m.head_d * 0.42),
        hand_tip_l: ht_l,
        hand_tip_r: ht_r,
        foot_sole_y: SOLE_Y,
    }
}

/// Measures width (X) and depth (Z) of a mesh slice around `y` within `±half_band` metres,
/// optionally restricting `|x| <= max_abs_x` (to isolate torso from hanging arms or one leg).
pub fn slice_bounds(
    positions: &[Vec3],
    y: f32,
    half_band: f32,
    x_min: f32,
    x_max: f32,
) -> Option<(f32, f32)> {
    let mut lo_x = f32::MAX;
    let mut hi_x = f32::MIN;
    let mut lo_z = f32::MAX;
    let mut hi_z = f32::MIN;
    let mut count = 0usize;
    for &p in positions {
        if (p.y - y).abs() <= half_band && p.x >= x_min && p.x <= x_max {
            lo_x = lo_x.min(p.x);
            hi_x = hi_x.max(p.x);
            lo_z = lo_z.min(p.z);
            hi_z = hi_z.max(p.z);
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some((hi_x - lo_x, hi_z - lo_z))
    }
}
