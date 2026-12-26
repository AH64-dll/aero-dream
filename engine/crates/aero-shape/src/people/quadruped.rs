//! Procedural quadrupeds (dog, horse) from the same smooth-union SDF + Marching Tetrahedra builder.
use crate::people::sdf::{
    assign_sdf_normals, polygonize_mt, project_to_sdf, sd_capsule, sd_ellipsoid, sd_round_cone, smin,
    taubin_smooth, SdfGrid,
};
use crate::people::skin::{
    append_rigid_part, compute_bone_weights, smooth_weights_surface, BoneSeg, SkinnedBody,
};
use crate::people::spec::{srgb_hex, QuadKind, QuadrupedSpec};
use crate::primitives::icosphere;
use aero_math::{Vec3, Vec4};

// Quadruped bone indices matching `aero_anim::quadruped::quadruped_skeleton()`.
pub const Q_PELVIS: u16 = 0;
pub const Q_SPINE: u16 = 1;
pub const Q_CHEST: u16 = 2;
pub const Q_NECK: u16 = 3;
pub const Q_HEAD: u16 = 4;
pub const Q_TAIL_0: u16 = 5;
pub const Q_TAIL_1: u16 = 6;
pub const Q_FL_UPPER: u16 = 7;
pub const Q_FL_LOWER: u16 = 8;
pub const Q_FR_UPPER: u16 = 9;
pub const Q_FR_LOWER: u16 = 10;
pub const Q_BL_UPPER: u16 = 11;
pub const Q_BL_LOWER: u16 = 12;
pub const Q_BR_UPPER: u16 = 13;
pub const Q_BR_LOWER: u16 = 14;
pub const QUADRUPED_BONE_COUNT: u16 = 15;

pub const QREG_COAT: u8 = 0;
pub const QREG_MANE: u8 = 1;
pub const QREG_HOOF: u8 = 2;
pub const QREG_NOSE: u8 = 3;
pub const QREG_EYE: u8 = 4;

/// Proportion constants derived from `QuadrupedSpec` (facing `-Z`, `+Y` up, feet at `y = 0`).
#[derive(Clone, Copy, Debug)]
pub struct QuadDims {
    pub shoulder_y: f32,
    pub hip_y: f32,
    pub front_z: f32,
    pub back_z: f32,
    pub leg_x: f32,
    pub neck_top: Vec3,
    pub head_tip: Vec3,
    pub knee_y: f32,
    pub r_body: f32,
    pub r_leg_u: f32,
    pub r_leg_l: f32,
    pub is_horse: bool,
}

impl QuadDims {
    pub fn from_spec(spec: &QuadrupedSpec) -> Self {
        let h = spec.height;
        let b = spec.build.clamp(0.0, 1.0);
        match spec.kind {
            QuadKind::Dog => Self {
                shoulder_y: h * 0.62,
                hip_y: h * 0.60,
                front_z: -h * 0.34,
                back_z: h * 0.36,
                leg_x: h * 0.145,
                neck_top: Vec3::new(0.0, h * 0.84, -h * 0.56),
                head_tip: Vec3::new(0.0, h * 0.82, -h * 0.82),
                knee_y: h * 0.30,
                r_body: h * (0.175 + b * 0.045),
                r_leg_u: h * (0.068 + b * 0.015),
                r_leg_l: h * (0.040 + b * 0.010),
                is_horse: false,
            },
            QuadKind::Horse => Self {
                shoulder_y: h * 0.66,
                hip_y: h * 0.65,
                front_z: -h * 0.35,
                back_z: h * 0.36,
                leg_x: h * 0.125,
                neck_top: Vec3::new(0.0, h * 0.94, -h * 0.62),
                head_tip: Vec3::new(0.0, h * 0.78, -h * 0.90),
                knee_y: h * 0.34,
                r_body: h * (0.180 + b * 0.040),
                r_leg_u: h * (0.072 + b * 0.014),
                r_leg_l: h * (0.032 + b * 0.008),
                is_horse: true,
            },
        }
    }
}

/// Evaluates the quadruped SDF and material region tag at `p`.
pub fn eval_quadruped_sdf(p: Vec3, spec: &QuadrupedSpec) -> (f32, u8) {
    let d = QuadDims::from_spec(spec);
    let h = spec.height;

    // Spine / barrel / chest / haunches.
    let chest_c = Vec3::new(0.0, d.shoulder_y * 0.92, d.front_z);
    let pelvis_c = Vec3::new(0.0, d.hip_y * 0.96, d.back_z);
    let d_barrel = sd_round_cone(p, chest_c, pelvis_c, d.r_body * 1.02, d.r_body * 0.94);
    let d_chest = sd_ellipsoid(
        p,
        Vec3::new(0.0, d.shoulder_y * 0.88, d.front_z - h * 0.04),
        Vec3::new(d.r_body * 0.90, d.r_body * 1.08, d.r_body * 0.92),
    );
    let d_rump = sd_ellipsoid(
        p,
        Vec3::new(0.0, d.hip_y * 0.96, d.back_z + h * 0.04),
        Vec3::new(d.r_body * 0.92, d.r_body * 0.98, d.r_body * 0.95),
    );
    let mut dist = smin(d_barrel, smin(d_chest, d_rump, h * 0.05), h * 0.05);

    // Arched neck & refined head/jaw/snout/muzzle.
    let neck_base = Vec3::new(0.0, d.shoulder_y * 1.00, d.front_z - h * 0.03);
    let d_neck = sd_round_cone(
        p,
        neck_base,
        d.neck_top,
        d.r_body * if d.is_horse { 0.56 } else { 0.54 },
        h * if d.is_horse { 0.072 } else { 0.090 },
    );
    let head_back = d.neck_top + Vec3::new(0.0, h * 0.03, h * 0.02);
    let d_skull = sd_ellipsoid(
        p,
        head_back,
        Vec3::new(h * if d.is_horse { 0.068 } else { 0.088 }, h * 0.080, h * 0.090),
    );
    let d_cheek = sd_ellipsoid(
        p,
        head_back + Vec3::new(0.0, -h * 0.035, -h * 0.015),
        Vec3::new(h * if d.is_horse { 0.070 } else { 0.084 }, h * 0.056, h * 0.062),
    );
    let d_snout = sd_round_cone(
        p,
        head_back + Vec3::new(0.0, -h * 0.025, -h * 0.04),
        d.head_tip,
        h * if d.is_horse { 0.056 } else { 0.058 },
        h * if d.is_horse { 0.038 } else { 0.032 },
    );
    let d_head = smin(smin(d_skull, d_cheek, h * 0.025), d_snout, h * 0.024);
    dist = smin(dist, smin(d_neck, d_head, h * 0.03), h * 0.035);

    // Ears.
    for sx in [-1.0f32, 1.0f32] {
        let eb = head_back + Vec3::new(sx * h * 0.055, h * 0.06, h * 0.02);
        let et = if d.is_horse {
            eb + Vec3::new(sx * h * 0.018, h * 0.095, h * 0.01)
        } else {
            eb + Vec3::new(sx * h * 0.045, h * 0.072, h * 0.025)
        };
        let d_ear = sd_round_cone(p, eb, et, h * 0.026, h * 0.010);
        dist = smin(dist, d_ear, h * 0.012);
    }

    // Tail + mane (horse gets crest mane along upper neck).
    let tail_base = Vec3::new(0.0, d.hip_y * 0.98, d.back_z + d.r_body * 0.85);
    let tail_mid = tail_base + Vec3::new(0.0, -h * if d.is_horse { 0.14 } else { -0.08 }, h * 0.16);
    let tail_end = tail_mid + Vec3::new(0.0, -h * if d.is_horse { 0.30 } else { -0.10 }, h * 0.09);
    let d_tail = smin(
        sd_round_cone(p, tail_base, tail_mid, h * 0.032, h * 0.028),
        sd_round_cone(p, tail_mid, tail_end, h * 0.028, h * if d.is_horse { 0.022 } else { 0.016 }),
        h * 0.018,
    );
    dist = smin(dist, d_tail, h * 0.02);

    let mut d_mane = 1e4f32;
    if d.is_horse {
        let m0 = neck_base + Vec3::new(0.0, h * 0.10, -h * 0.02);
        let m1 = d.neck_top + Vec3::new(0.0, h * 0.09, h * 0.02);
        d_mane = sd_round_cone(p, m0, m1, h * 0.028, h * 0.024);
        dist = smin(dist, d_mane, h * 0.012);
    }

    // Four legs with upper muscle, joint bulge, slim lower leg, and hoof/paw flush on `y = 0`.
    let mut d_hooves = 1e4f32;
    for sx in [-1.0f32, 1.0f32] {
        // Front leg
        let fl_top = Vec3::new(sx * d.leg_x, d.shoulder_y * 0.86, d.front_z);
        let fl_knee = Vec3::new(sx * d.leg_x, d.knee_y, d.front_z + h * 0.015);
        let fl_foot = Vec3::new(sx * d.leg_x, h * 0.032, d.front_z - h * 0.01);
        let dl_fu = sd_round_cone(p, fl_top, fl_knee, d.r_leg_u, d.r_leg_l * 1.15);
        let dl_fl = sd_round_cone(p, fl_knee, fl_foot, d.r_leg_l, d.r_leg_l * 0.88);
        let paw_f = sd_capsule(p, fl_foot, fl_foot + Vec3::new(0.0, 0.0, -h * 0.045), h * 0.034).max(-p.y);
        dist = smin(dist, smin(dl_fu, dl_fl, h * 0.018), h * 0.03);
        d_hooves = d_hooves.min(paw_f);

        // Hind leg (slight hock bend back toward +Z)
        let bl_top = Vec3::new(sx * d.leg_x, d.hip_y * 0.90, d.back_z);
        let bl_hock = Vec3::new(sx * d.leg_x, d.knee_y * 1.08, d.back_z + h * 0.085);
        let bl_foot = Vec3::new(sx * d.leg_x, h * 0.032, d.back_z + h * 0.015);
        let dl_bu = sd_round_cone(p, bl_top, bl_hock, d.r_leg_u * 1.16, d.r_leg_l * 1.2);
        let dl_bl = sd_round_cone(p, bl_hock, bl_foot, d.r_leg_l, d.r_leg_l * 0.88);
        let paw_b = sd_capsule(p, bl_foot, bl_foot + Vec3::new(0.0, 0.0, -h * 0.045), h * 0.034).max(-p.y);
        dist = smin(dist, smin(dl_bu, dl_bl, h * 0.018), h * 0.032);
        d_hooves = d_hooves.min(paw_b);
    }

    let mut reg = QREG_COAT;
    if d_hooves < dist {
        dist = d_hooves;
        reg = QREG_HOOF;
    } else if p.y < h * 0.055 {
        reg = QREG_HOOF;
    } else if d_mane <= dist + h * 0.015 || d_tail <= dist + h * 0.015 {
        reg = QREG_MANE;
    } else if (p - d.head_tip).length() < h * 0.048 {
        reg = QREG_NOSE;
    }
    (dist, reg)
}

/// Builds a complete watertight, skinned quadruped mesh resting flush on `y = 0`.
pub fn build_quadruped_body(spec: &QuadrupedSpec, lod: u8) -> SkinnedBody {
    let h = spec.height;
    let d = QuadDims::from_spec(spec);
    let step = match lod {
        0 => h * 0.038,
        1 => h * 0.052,
        _ => h * 0.068,
    };
    let lo = Vec3::new(-h * 0.34, -h * 0.05, -h * 1.02);
    let hi = Vec3::new(h * 0.34, h * 1.15, h * 0.90);
    let grid = SdfGrid::uniform(lo, hi, step);
    let sdf_fn = |p: Vec3| eval_quadruped_sdf(p, spec).0;

    let mut mesh = polygonize_mt(&grid, sdf_fn);
    project_to_sdf(&mut mesh, sdf_fn, h * 0.003, if lod == 0 { 2 } else { 1 });
    taubin_smooth(&mut mesh, if lod == 0 { 2 } else { 1 }, 0.45, -0.48);
    assign_sdf_normals(&mut mesh, sdf_fn, h * 0.004);

    let nv = mesh.positions.len();
    let mut region_tags = Vec::with_capacity(nv);
    let mut ao = Vec::with_capacity(nv);
    let mut colors = Vec::with_capacity(nv);
    let hoof_col = srgb_hex(0x18, 0x16, 0x14);
    let nose_col = srgb_hex(0x1a, 0x14, 0x14);
    for i in 0..nv {
        let p = mesh.positions[i];
        let (_, tag) = eval_quadruped_sdf(p, spec);
        let n = mesh.normals[i];
        let d1 = sdf_fn(p + n * (h * 0.035));
        let occ = (d1 / (h * 0.035)).clamp(0.50, 1.0);
        let c = match tag {
            QREG_MANE => spec.mane,
            QREG_HOOF => hoof_col,
            QREG_NOSE => nose_col,
            _ => spec.coat,
        };
        colors.push(Vec4::new(c.x * occ, c.y * occ, c.z * occ, 1.0));
        region_tags.push(tag);
        ao.push(occ);
    }
    mesh.apply_box_uvs(0.45);
    mesh.recompute_tangents();

    let tail_base = Vec3::new(0.0, d.hip_y * 0.98, d.back_z + d.r_body * 0.85);
    let tail_mid = tail_base + Vec3::new(0.0, -h * if d.is_horse { 0.14 } else { -0.08 }, h * 0.16);
    let tail_end = tail_mid + Vec3::new(0.0, -h * if d.is_horse { 0.30 } else { -0.10 }, h * 0.09);
    let neck_base = Vec3::new(0.0, d.shoulder_y * 1.02, d.front_z - h * 0.04);

    let segs = [
        BoneSeg { bone: Q_PELVIS, a: Vec3::new(0.0, d.hip_y * 0.95, d.back_z), b: Vec3::new(0.0, d.hip_y * 0.95, d.back_z * 0.45), scale: 1.05 * h },
        BoneSeg { bone: Q_SPINE, a: Vec3::new(0.0, d.hip_y * 0.95, d.back_z * 0.35), b: Vec3::new(0.0, d.shoulder_y * 0.92, d.front_z * 0.35), scale: 1.05 * h },
        BoneSeg { bone: Q_CHEST, a: Vec3::new(0.0, d.shoulder_y * 0.92, d.front_z * 0.45), b: Vec3::new(0.0, d.shoulder_y * 0.92, d.front_z), scale: 1.05 * h },
        BoneSeg { bone: Q_NECK, a: neck_base, b: d.neck_top, scale: 0.92 * h },
        BoneSeg { bone: Q_HEAD, a: d.neck_top, b: d.head_tip, scale: 0.95 * h },
        BoneSeg { bone: Q_TAIL_0, a: tail_base, b: tail_mid, scale: 0.72 * h },
        BoneSeg { bone: Q_TAIL_1, a: tail_mid, b: tail_end, scale: 0.72 * h },
        BoneSeg { bone: Q_FL_UPPER, a: Vec3::new(-d.leg_x, d.shoulder_y * 0.86, d.front_z), b: Vec3::new(-d.leg_x, d.knee_y, d.front_z), scale: 0.78 * h },
        BoneSeg { bone: Q_FL_LOWER, a: Vec3::new(-d.leg_x, d.knee_y, d.front_z), b: Vec3::new(-d.leg_x, 0.02, d.front_z), scale: 0.72 * h },
        BoneSeg { bone: Q_FR_UPPER, a: Vec3::new(d.leg_x, d.shoulder_y * 0.86, d.front_z), b: Vec3::new(d.leg_x, d.knee_y, d.front_z), scale: 0.78 * h },
        BoneSeg { bone: Q_FR_LOWER, a: Vec3::new(d.leg_x, d.knee_y, d.front_z), b: Vec3::new(d.leg_x, 0.02, d.front_z), scale: 0.72 * h },
        BoneSeg { bone: Q_BL_UPPER, a: Vec3::new(-d.leg_x, d.hip_y * 0.90, d.back_z), b: Vec3::new(-d.leg_x, d.knee_y, d.back_z + h * 0.08), scale: 0.78 * h },
        BoneSeg { bone: Q_BL_LOWER, a: Vec3::new(-d.leg_x, d.knee_y, d.back_z + h * 0.08), b: Vec3::new(-d.leg_x, 0.02, d.back_z), scale: 0.72 * h },
        BoneSeg { bone: Q_BR_UPPER, a: Vec3::new(d.leg_x, d.hip_y * 0.90, d.back_z), b: Vec3::new(d.leg_x, d.knee_y, d.back_z + h * 0.08), scale: 0.78 * h },
        BoneSeg { bone: Q_BR_LOWER, a: Vec3::new(d.leg_x, d.knee_y, d.back_z + h * 0.08), b: Vec3::new(d.leg_x, 0.02, d.back_z), scale: 0.72 * h },
    ];
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    compute_bone_weights(&mesh.positions, &segs, 3.0, &mut joints, &mut weights);
    let locked = vec![false; nv];
    smooth_weights_surface(&mesh.indices, &mut joints, &mut weights, &locked, QUADRUPED_BONE_COUNT as usize, 3, 0.45);

    let mut body = SkinnedBody {
        mesh,
        colors,
        joints,
        weights,
        bone_count: QUADRUPED_BONE_COUNT,
        region_tags,
        ao,
        part_ids: Vec::new(),
    };

    // Add glossy eyes tucked naturally inside skull sockets, bound to `Q_HEAD`.
    let head_back = d.neck_top + Vec3::new(0.0, h * 0.03, h * 0.02);
    for sx in [-1.0f32, 1.0f32] {
        let mut eye = icosphere(h * (if d.is_horse { 0.015 } else { 0.016 }), 1);
        let pos = head_back + Vec3::new(sx * h * (if d.is_horse { 0.050 } else { 0.052 }), h * 0.022, -h * 0.050);
        for p in &mut eye.positions {
            *p += pos;
        }
        append_rigid_part(&mut body, eye, Q_HEAD, QREG_EYE, spec.eye_color, 1.0);
    }
    body
}
