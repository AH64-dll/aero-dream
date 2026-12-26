//! Garment offset surfaces, cloth-fold normal perturbation, hair, eyes, eyelids, and articulated hands.
use crate::mesh::ShapeMesh;
use crate::people::sdf::{sd_capsule, sd_ellipsoid, sd_round_cone, sd_vertical_loft, smin};
use crate::people::skin::{append_blended_capsule, append_rigid_part, SkinnedBody};
use crate::people::spec::{srgb_hex, HairStyle, HumanoidSpec};
use aero_math::{cos, sin, Vec2, Vec3, Vec4, PI, TAU};

pub const REG_SKIN: u8 = 0;
pub const REG_SHIRT: u8 = 1;
pub const REG_TROUSERS: u8 = 2;
pub const REG_SKIRT: u8 = 3;
pub const REG_COAT: u8 = 4;
pub const REG_SHOES: u8 = 5;
pub const REG_HAIR: u8 = 6;
pub const REG_HAT: u8 = 7;
pub const REG_HELMET: u8 = 8;
pub const REG_ARMOUR: u8 = 9;
pub const REG_LIPS: u8 = 10;
pub const REG_BROW: u8 = 11;
pub const REG_EYE_SCLERA: u8 = 12;
pub const REG_EYE_IRIS: u8 = 13;
pub const REG_EYE_PUPIL: u8 = 14;
pub const REG_EYELID: u8 = 15;
pub const REG_SOLE: u8 = 16;

// Bone indices matching `aero_anim::character::humanoid_skeleton()`.
pub const B_PELVIS: u16 = 0;
pub const B_TORSO: u16 = 1;
pub const B_HEAD: u16 = 2;
pub const B_UPPER_ARM_L: u16 = 3;
pub const B_FOREARM_L: u16 = 4;
pub const B_UPPER_ARM_R: u16 = 5;
pub const B_FOREARM_R: u16 = 6;
pub const B_THIGH_L: u16 = 7;
pub const B_SHIN_L: u16 = 8;
pub const B_THIGH_R: u16 = 9;
pub const B_SHIN_R: u16 = 10;
pub const B_HAND_L: u16 = 11;
pub const B_HAND_R: u16 = 12;
pub const B_FOOT_L: u16 = 13;
pub const B_FOOT_R: u16 = 14;
pub const B_JAW: u16 = 15;
pub const B_EYE_L: u16 = 16;
pub const B_EYE_R: u16 = 17;
pub const B_EYELID_L: u16 = 18;
pub const B_EYELID_R: u16 = 19;
pub const B_FINGERS_L: u16 = 20;
pub const B_THUMB_L: u16 = 21;
pub const B_FINGERS_R: u16 = 22;
pub const B_THUMB_R: u16 = 23;
pub const HUMANOID_BONE_COUNT: u16 = 24;

/// Evaluates offset garment, hair, hat, helmet, and armour SDFs around the bare body.
/// Returns `(min_dist, region_tag)`.
pub fn eval_garments(
    p: Vec3,
    k: f32,
    spec: &HumanoidSpec,
    body_d: f32,
    w_hip: f32,
    w_waist: f32,
    w_chest: f32,
    b: f32,
) -> (f32, u8) {
    let mut best_d = 1e4f32;
    let mut best_reg = REG_SKIN;
    let mut take = |d: f32, reg: u8| {
        if d < best_d {
            best_d = d;
            best_reg = reg;
        }
    };
    let y0 = -0.90;
    let ly = (p.y - y0) / k - 0.90; // normalized adult Y in [-0.90, +0.85]
    let lx = p.x / k;
    let lz = p.z / k;
    let pl = Vec3::new(lx, ly, lz);

    // Shirt: offset shell over torso, shoulders, and upper/half-lower arms with collar cutout.
    if spec.shirt.is_some() {
        let in_torso = ly > 0.08 && ly < 0.625 && lx.abs() < (w_chest + 0.055);
        let in_sleeve = ly > 0.44 && ly < 0.66 && lx.abs() > 0.12 && lx.abs() < 0.66;
        if in_torso || in_sleeve {
            let cut_lo = (0.10 - ly).max(0.0);
            let cut_neck = if lx.abs() < 0.085 && lz < 0.04 { (ly - 0.605).max(0.0) } else { (ly - 0.625).max(0.0) };
            let cut_cuff = (lx.abs() - 0.64).max(0.0);
            let offset = 0.0075 * k;
            let raw = (body_d - offset).max(cut_lo * k).max(cut_neck * k).max(cut_cuff * k);
            take(raw, REG_SHIRT);
        }
    }

    // Trousers: offset shell from pelvis/waist down to shoe collar.
    if spec.trousers.is_some() {
        if ly > -0.78 && ly < 0.16 && lx.abs() < (w_hip + 0.08) {
            let cut_hi = (ly - 0.145).max(0.0);
            let cut_lo = (-0.77 - ly).max(0.0);
            let offset = 0.0085 * k;
            let raw = (body_d - offset).max(cut_hi * k).max(cut_lo * k);
            take(raw, REG_TROUSERS);
        }
    }

    // Skirt: flared pleated bell shell over waist, hips, and thighs.
    if spec.skirt.is_some() {
        let pleats = sin(aero_math::atan2(lz, lx) * 14.0) * 0.006;
        let d_skirt = sd_vertical_loft(
            pl,
            &[
                (-0.34, 0.010, w_hip + 0.085 + pleats, 0.170 + b * 0.03 + pleats),
                (-0.12, 0.012, w_hip + 0.042 + pleats * 0.6, 0.145 + b * 0.025),
                (0.08, 0.010, w_hip + 0.014, 0.122 + b * 0.02),
                (0.19, 0.000, w_waist + 0.010, 0.108 + b * 0.02),
            ],
            0.008,
        ) * k;
        take(d_skirt, REG_SKIRT);
    }

    // Coat: longer offset outer jacket wrapping shoulders, arms, torso, and upper thighs.
    if spec.coat.is_some() {
        let in_coat = ly > -0.22 && ly < 0.635 && (lx.abs() < w_chest + 0.08 || (ly > 0.43 && lx.abs() < 0.68));
        if in_coat {
            let cut_lo = (-0.20 - ly).max(0.0);
            let cut_hi = (ly - 0.625).max(0.0);
            let cut_cuff = (lx.abs() - 0.66).max(0.0);
            let front_gap = if ly < 0.48 && lz < -0.04 && lx.abs() < 0.022 { 0.018 } else { 0.0 };
            let flare = if ly < 0.12 { (0.12 - ly) * 0.045 } else { 0.0 };
            let offset = (0.016 + flare) * k;
            let raw = (body_d - offset).max(cut_lo * k).max(cut_hi * k).max(cut_cuff * k) + front_gap * k;
            take(raw, REG_COAT);
        }
    }

    // Armour: sculpted cuirass, rounded shoulder pauldrons, and shin greaves.
    if spec.armour.is_some() {
        let cuirass = sd_vertical_loft(
            pl,
            &[
                (0.18, 0.000, w_waist + 0.026, 0.118 + b * 0.025),
                (0.36, -0.006, w_chest + 0.028, 0.132 + b * 0.025),
                (0.55, 0.002, w_chest + 0.024, 0.120 + b * 0.02),
            ],
            0.012,
        ) * k;
        let paul_l = sd_ellipsoid(pl, Vec3::new(-(w_chest + 0.032), 0.568, 0.0), Vec3::new(0.082, 0.068, 0.088)) * k;
        let paul_r = sd_ellipsoid(pl, Vec3::new(w_chest + 0.032, 0.568, 0.0), Vec3::new(0.082, 0.068, 0.088)) * k;
        let greave_l = sd_round_cone(pl, Vec3::new(-0.10, -0.45, -0.015), Vec3::new(-0.10, -0.77, -0.012), 0.068, 0.052) * k;
        let greave_r = sd_round_cone(pl, Vec3::new(0.10, -0.45, -0.015), Vec3::new(0.10, -0.77, -0.012), 0.068, 0.052) * k;
        let arm_d = smin(cuirass, smin(paul_l, paul_r, 0.02 * k), 0.02 * k).min(greave_l.min(greave_r));
        take(arm_d, REG_ARMOUR);
    }

    // Hair (skipped under helmet to avoid clipping).
    if spec.helmet.is_none() {
        match spec.hair {
            HairStyle::Bald => {}
            HairStyle::Short => {
                let cap = sd_ellipsoid(pl, Vec3::new(0.0, 0.770, 0.016), Vec3::new(0.086, 0.095, 0.102));
                let back = sd_ellipsoid(pl, Vec3::new(0.0, 0.735, 0.045), Vec3::new(0.078, 0.068, 0.072));
                let hairline = (0.768 - (ly + lz * 0.42)).max(0.0);
                let cut_face = if lz < -0.03 { hairline } else { 0.0 };
                let d_hair = smin(cap, back, 0.018).max(cut_face - 0.008) * k;
                take(d_hair, REG_HAIR);
            }
            HairStyle::Long => {
                let cap = sd_ellipsoid(pl, Vec3::new(0.0, 0.772, 0.016), Vec3::new(0.090, 0.098, 0.106));
                let drape = sd_vertical_loft(
                    pl,
                    &[
                        (0.49, 0.072, 0.092, 0.046),
                        (0.60, 0.064, 0.095, 0.056),
                        (0.71, 0.042, 0.092, 0.078),
                        (0.78, 0.018, 0.088, 0.096),
                    ],
                    0.014,
                );
                let front_cut = (-0.018 - lz).max(0.0);
                let face_cut = if ly < 0.765 && lz < 0.01 { (0.04 - lz).max(0.0) } else { 0.0 };
                let d_hair = smin(cap, drape.max(front_cut * 0.5), 0.025).max(face_cut * 0.4) * k;
                take(d_hair, REG_HAIR);
            }
        }
    }

    // Hat: crown + wide brim perched atop the head.
    if spec.hat.is_some() {
        let brim = sd_vertical_loft(
            pl,
            &[(0.785, 0.005, 0.155, 0.168), (0.800, 0.005, 0.152, 0.164)],
            0.006,
        );
        let crown = sd_vertical_loft(
            pl,
            &[(0.798, 0.008, 0.096, 0.108), (0.875, 0.010, 0.086, 0.098), (0.905, 0.010, 0.062, 0.072)],
            0.010,
        );
        take(smin(brim, crown, 0.012) * k, REG_HAT);
    }

    // Helmet: protective domed shell with brow visor and neck skirt.
    if spec.helmet.is_some() {
        let dome = sd_ellipsoid(pl, Vec3::new(0.0, 0.772, 0.008), Vec3::new(0.096, 0.104, 0.114));
        let guard = sd_capsule(pl, Vec3::new(-0.068, 0.71, 0.055), Vec3::new(0.068, 0.71, 0.055), 0.042);
        let brow_cut = if lz < -0.02 { (0.752 - ly).max(0.0) } else { (0.675 - ly).max(0.0) };
        take(smin(dome, guard, 0.018).max(brow_cut) * k, REG_HELMET);
    }

    (best_d, best_reg)
}

/// Perturbs vertex normals for cloth drape folds, seams, and hair grooves.
pub fn apply_surface_detail_normal(p: Vec3, n: Vec3, k: f32, region: u8) -> Vec3 {
    let lx = p.x / k;
    let ly = (p.y + 0.90) / k - 0.90;
    let lz = p.z / k;
    let mut dn = Vec3::ZERO;
    match region {
        REG_SHIRT => {
            let chest_fold = sin(ly * 72.0 + sin(lx * 24.0) * 1.4) * 0.07;
            let sleeve_fold = if lx.abs() > 0.25 { cos(lx * 85.0 + ly * 18.0) * 0.09 } else { 0.0 };
            dn = Vec3::new(sleeve_fold, chest_fold, chest_fold * 0.5);
        }
        REG_TROUSERS => {
            let knee_mask = (1.0 - ((ly + 0.43).abs() / 0.14)).clamp(0.0, 1.0);
            let crease = sin(ly * 92.0 + sin(lx * 30.0)) * (0.04 + 0.16 * knee_mask);
            let seam = if (lx.abs() - 0.10).abs() > 0.062 { 0.06 } else { 0.0 };
            dn = Vec3::new(seam, crease, crease * 0.6);
        }
        REG_SKIRT => {
            let ang = aero_math::atan2(lz, lx);
            let pleat = cos(ang * 14.0) * 0.28;
            dn = Vec3::new(-sin(ang) * pleat, 0.02 * sin(ly * 40.0), cos(ang) * pleat);
        }
        REG_COAT => {
            let ang = aero_math::atan2(lz, lx);
            let drape = cos(ang * 9.0) * 0.16 + sin(ly * 58.0) * 0.06;
            dn = Vec3::new(-sin(ang) * drape, drape * 0.3, cos(ang) * drape);
        }
        REG_HAIR => {
            let ang = aero_math::atan2(lz, lx);
            let groove = sin(ang * 36.0 + ly * 22.0) * 0.18;
            dn = Vec3::new(-sin(ang) * groove, 0.04 * cos(ly * 50.0), cos(ang) * groove);
        }
        _ => {}
    }
    (n + dn).normalize_or(n)
}

/// Maps a vertex region tag to its linear base color.
pub fn region_color(spec: &HumanoidSpec, tag: u8) -> Vec3 {
    match tag {
        REG_SKIN => spec.skin_color,
        REG_SHIRT => spec.shirt.unwrap_or(spec.skin_color),
        REG_TROUSERS => spec.trousers.unwrap_or(spec.skin_color),
        REG_SKIRT => spec.skirt.unwrap_or(spec.skin_color),
        REG_COAT => spec.coat.unwrap_or(spec.skin_color),
        REG_SHOES => spec.shoes,
        REG_SOLE => srgb_hex(0x14, 0x12, 0x12),
        REG_HAIR => spec.hair_color,
        REG_HAT => spec.hat.unwrap_or(srgb_hex(0x3a, 0x2c, 0x20)),
        REG_HELMET => spec.helmet.unwrap_or(srgb_hex(0x60, 0x64, 0x6c)),
        REG_ARMOUR => spec.armour.unwrap_or(srgb_hex(0x7c, 0x80, 0x88)),
        REG_LIPS => spec.skin_color * Vec3::new(0.92, 0.56, 0.56),
        REG_BROW => spec.hair_color * 0.85,
        REG_EYE_SCLERA => srgb_hex(0xe8, 0xe4, 0xde),
        REG_EYE_IRIS => spec.eye_color,
        REG_EYE_PUPIL => Vec3::new(0.015, 0.015, 0.018),
        REG_EYELID => spec.skin_color * 0.86,
        _ => spec.skin_color,
    }
}

/// Appends watertight eyeballs (sclera + iris + pupil) and upper eyelids into recessed eye sockets.
pub fn append_eyes_and_lids(body: &mut SkinnedBody, k: f32, spec: &HumanoidSpec, lod: u8) {
    let segs = if lod == 0 { 14 } else { 8 };
    let rings = if lod == 0 { 10 } else { 6 };
    let r_eye = 0.0145 * k;
    for &(sx, eye_bone, lid_bone) in &[(-1.0f32, B_EYE_L, B_EYELID_L), (1.0f32, B_EYE_R, B_EYELID_R)] {
        let center = Vec3::new(sx * 0.031 * k, -0.90 + 1.644 * k, -0.078 * k);
        let mut eye = ShapeMesh::new();
        let mut reg_per_v = Vec::new();
        for ri in 0..=rings {
            let phi = -PI * 0.5 + PI * (ri as f32 / rings as f32);
            let cp = cos(phi);
            let sp = sin(phi);
            for si in 0..segs {
                let theta = TAU * (si as f32 / segs as f32);
                let n = Vec3::new(sin(theta) * cp, sp, -cos(theta) * cp);
                let p = center + n * r_eye;
                eye.positions.push(p);
                eye.normals.push(n);
                eye.uvs.push(Vec2::new(si as f32 / segs as f32, ri as f32 / rings as f32));
                eye.tangents.push(Vec4::new(cos(theta), 0.0, sin(theta), 1.0));
                let front = -n.z;
                let tag = if front > 0.96 {
                    REG_EYE_PUPIL
                } else if front > 0.85 {
                    REG_EYE_IRIS
                } else {
                    REG_EYE_SCLERA
                };
                reg_per_v.push(tag);
            }
        }
        let sc = segs as u32;
        for ri in 0..rings as u32 {
            for si in 0..sc {
                let ns = (si + 1) % sc;
                let a = ri * sc + si;
                let b = ri * sc + ns;
                let c = (ri + 1) * sc + si;
                let d = (ri + 1) * sc + ns;
                eye.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        let base_v = body.mesh.positions.len();
        body.mesh.merge(&eye);
        for tag in reg_per_v {
            let col = region_color(spec, tag);
            body.colors.push(Vec4::new(col.x, col.y, col.z, 1.0));
            body.joints.push([eye_bone, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(tag);
            body.ao.push(1.0);
        }
        let _ = base_v;

        // Upper eyelid cap (rotates down around X on `eyelid_l/r` to blink smoothly).
        let mut lid = ShapeMesh::new();
        let lr = r_eye * 1.14;
        let l_segs = if lod == 0 { 10 } else { 6 };
        let l_rings = 4usize;
        for ri in 0..=l_rings {
            let phi = 0.25 + (PI * 0.5 - 0.25) * (ri as f32 / l_rings as f32);
            let cp = cos(phi);
            let sp = sin(phi);
            for si in 0..=l_segs {
                let theta = -PI * 0.45 + PI * 0.90 * (si as f32 / l_segs as f32);
                let n = Vec3::new(sin(theta) * cp, sp, -cos(theta) * cp);
                lid.positions.push(center + n * lr);
                lid.normals.push(n);
                lid.uvs.push(Vec2::new(si as f32 / l_segs as f32, ri as f32 / l_rings as f32));
                lid.tangents.push(Vec4::new(1.0, 0.0, 0.0, 1.0));
            }
        }
        let row = (l_segs + 1) as u32;
        for ri in 0..l_rings as u32 {
            for si in 0..l_segs as u32 {
                let a = ri * row + si;
                let b = a + 1;
                let c = a + row;
                let d = c + 1;
                lid.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        append_rigid_part(body, lid, lid_bone, REG_EYELID, spec.skin_color, 0.86);
    }
}

/// Appends articulated palm + 5 fingers at LOD 0, or mitten + thumb + index at LOD >= 1.
pub fn append_hands(body: &mut SkinnedBody, k: f32, spec: &HumanoidSpec, lod: u8, wrist_x: f32, arm_y: f32) {
    let skin = spec.skin_color;
    let sides = if lod == 0 { 8 } else { 6 };
    let rings = if lod == 0 { 2 } else { 1 };
    for &(sx, hand_b, finger_b, thumb_b) in &[
        (-1.0f32, B_HAND_L, B_FINGERS_L, B_THUMB_L),
        (1.0f32, B_HAND_R, B_FINGERS_R, B_THUMB_R),
    ] {
        let wrist = Vec3::new(sx * wrist_x * k, arm_y, 0.0);
        // Rounded palm wedge facing palm-down in T-pose.
        let palm_end = wrist + Vec3::new(sx * 0.088 * k, -0.004 * k, 0.0);
        append_blended_capsule(body, wrist, palm_end, 0.024 * k, 0.032 * k, sides, rings, hand_b, finger_b, REG_SKIN, skin, 0.96);

        // Opposable thumb angled slightly forward (-Z) and down.
        let th0 = wrist + Vec3::new(sx * 0.028 * k, -0.010 * k, -0.024 * k);
        let th1 = th0 + Vec3::new(sx * 0.048 * k, -0.014 * k, -0.026 * k);
        append_blended_capsule(body, th0, th1, 0.011 * k, 0.0085 * k, sides, rings, hand_b, thumb_b, REG_SKIN, skin, 0.94);

        if lod == 0 {
            // Five distinct fingers: index, middle, ring, pinky.
            let specs = [
                (-0.026f32, 0.072f32, 0.0095f32, 0.0070f32),
                (-0.008f32, 0.080f32, 0.0098f32, 0.0072f32),
                (0.010f32,  0.074f32, 0.0092f32, 0.0068f32),
                (0.026f32,  0.058f32, 0.0080f32, 0.0058f32),
            ];
            for (zf, len, r0, r1) in specs {
                let f0 = palm_end + Vec3::new(sx * -0.006 * k, -0.002 * k, zf * k);
                let f1 = f0 + Vec3::new(sx * len * k, -0.006 * k, zf * 0.14 * k);
                append_blended_capsule(body, f0, f1, r0 * k, r1 * k, 7, 2, hand_b, finger_b, REG_SKIN, skin, 0.95);
            }
        } else {
            // LOD 1+: index finger + rounded mitten mass.
            let i0 = palm_end + Vec3::new(sx * -0.005 * k, -0.002 * k, -0.022 * k);
            let i1 = i0 + Vec3::new(sx * 0.070 * k, -0.005 * k, -0.010 * k);
            append_blended_capsule(body, i0, i1, 0.010 * k, 0.0075 * k, 6, 1, hand_b, finger_b, REG_SKIN, skin, 0.95);
            let m0 = palm_end + Vec3::new(sx * -0.006 * k, -0.002 * k, 0.010 * k);
            let m1 = m0 + Vec3::new(sx * 0.068 * k, -0.006 * k, 0.006 * k);
            append_blended_capsule(body, m0, m1, 0.022 * k, 0.016 * k, 6, 1, hand_b, finger_b, REG_SKIN, skin, 0.94);
        }
    }
}
