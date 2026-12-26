//! Material part IDs, bone indices, glossy textured eyeballs/eyelids, and anatomical hands with knuckles & nails.
use crate::mesh::ShapeMesh;
use crate::people::skin::{append_blended_capsule, append_rigid_part, SkinnedBody};
use crate::people::spec::{srgb_hex, HumanoidSpec};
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
pub const REG_BELT: u8 = 17;
pub const REG_CAPE: u8 = 18;

// Dedicated multi-material part IDs for textured PBR rendering (indices match `tex_set`).
pub const PMAT_SKIN: u8 = 0;
pub const PMAT_HEAD: u8 = 1;
pub const PMAT_EYE: u8 = 2;
pub const PMAT_HAIR: u8 = 3;
pub const PMAT_SHIRT: u8 = 4;
pub const PMAT_TROUSERS: u8 = 5;
pub const PMAT_SKIRT: u8 = 6;
pub const PMAT_COAT: u8 = 7;
pub const PMAT_LEATHER: u8 = 8;
pub const PMAT_METAL: u8 = 9;
pub const PMAT_CAPE: u8 = 10;
pub const PMAT_COUNT: usize = 11;

// Bone indices matching `aero_anim::character::humanoid_skeleton()`.
pub const B_PELVIS: u16 = 0;
pub const B_TORSO: u16 = 1;
pub const B_CHEST: u16 = 2;
pub const B_NECK: u16 = 3;
pub const B_HEAD: u16 = 4;
pub const B_COLLAR_L: u16 = 5;
pub const B_UPPER_ARM_L: u16 = 6;
pub const B_FOREARM_L: u16 = 7;
pub const B_HAND_L: u16 = 8;
pub const B_COLLAR_R: u16 = 9;
pub const B_UPPER_ARM_R: u16 = 10;
pub const B_FOREARM_R: u16 = 11;
pub const B_HAND_R: u16 = 12;
pub const B_THIGH_L: u16 = 13;
pub const B_SHIN_L: u16 = 14;
pub const B_FOOT_L: u16 = 15;
pub const B_TOE_L: u16 = 16;
pub const B_THIGH_R: u16 = 17;
pub const B_SHIN_R: u16 = 18;
pub const B_FOOT_R: u16 = 19;
pub const B_TOE_R: u16 = 20;
pub const B_JAW: u16 = 21;
pub const B_EYE_L: u16 = 22;
pub const B_EYE_R: u16 = 23;
pub const B_EYELID_L: u16 = 24;
pub const B_EYELID_R: u16 = 25;
pub const B_FINGERS_L: u16 = 26;
pub const B_THUMB_L: u16 = 27;
pub const B_FINGERS_R: u16 = 28;
pub const B_THUMB_R: u16 = 29;
pub const B_HAIR: u16 = 30;
pub const HUMANOID_BONE_COUNT: u16 = 31;

/// Maps a vertex region tag to its linear base color (fallback for untextured preview/stand-in).
pub fn region_color(spec: &HumanoidSpec, tag: u8) -> Vec3 {
    match tag {
        REG_SKIN => spec.skin_color,
        REG_SHIRT => spec.shirt.unwrap_or(spec.skin_color),
        REG_TROUSERS => spec.trousers.unwrap_or(spec.skin_color),
        REG_SKIRT => spec.skirt.unwrap_or(spec.skin_color),
        REG_COAT => spec.coat.unwrap_or(spec.skin_color),
        REG_CAPE => spec.cape.unwrap_or(spec.skin_color),
        REG_SHOES => spec.shoes,
        REG_SOLE => srgb_hex(0x14, 0x12, 0x12),
        REG_HAIR => spec.hair_color,
        REG_HAT => spec.hat.unwrap_or(srgb_hex(0x3a, 0x2c, 0x20)),
        REG_HELMET => spec.helmet.unwrap_or(srgb_hex(0x78, 0x7e, 0x86)),
        REG_ARMOUR => spec.armour.unwrap_or(srgb_hex(0x88, 0x8e, 0x96)),
        REG_LIPS => spec.skin_color * 0.65 + srgb_hex(0xb0, 0x5c, 0x58) * 0.35,
        REG_BROW => spec.hair_color * 0.85,
        REG_EYE_SCLERA => srgb_hex(0xe8, 0xe4, 0xde),
        REG_EYE_IRIS => spec.eye_color,
        REG_EYE_PUPIL => Vec3::new(0.015, 0.015, 0.018),
        REG_EYELID => spec.skin_color * 0.90,
        _ => spec.skin_color,
    }
}

/// Appends textured glossy eyeballs seated snugly inside `head_mesh` orbital beds + upper eyelid rims
/// covering the top fifth (20%) of the iris while the lower lid touches its bottom edge.
pub fn append_eyes_and_lids(body: &mut SkinnedBody, spec: &HumanoidSpec, m: &crate::people::anatomy::BodyMeasures, lod: u8) {
    let segs = if lod == 0 { 24 } else { 12 };
    let rings = if lod == 0 { 16 } else { 8 };
    let r_eye = m.head_h * crate::people::head_mesh::EYE_R;

    for &(sx, eye_bone, lid_bone) in &[(-1.0f32, B_EYE_L, B_EYELID_L), (1.0f32, B_EYE_R, B_EYELID_R)] {
        let center = crate::people::head_mesh::eye_center(sx, m);
        let mut eye = ShapeMesh::new();
        for ri in 0..=rings {
            let phi = -PI * 0.5 + PI * (ri as f32 / rings as f32);
            let cp = cos(phi);
            let sp = sin(phi);
            for si in 0..segs {
                let theta = TAU * (si as f32 / segs as f32);
                let n = Vec3::new(sin(theta) * cp, sp, -cos(theta) * cp);
                let p = center + n * r_eye;
                // Slight natural outward convergence alignment so eyes stare straight dead-ahead!
                let u = if n.z < 0.0 { 0.5 + n.x * 0.72 } else { 0.05 };
                let v = if n.z < 0.0 { 0.5 - n.y * 0.72 } else { 0.05 };
                eye.positions.push(p);
                eye.normals.push(n);
                eye.uvs.push(Vec2::new(u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)));
                eye.tangents.push(Vec4::new(1.0, 0.0, 0.0, 1.0));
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
        body.mesh.merge(&eye);
        let nv = eye.positions.len();
        let nt = eye.indices.len() / 3;
        body.colors.resize(body.colors.len() + nv, Vec4::ONE);
        body.joints.resize(body.joints.len() + nv, [eye_bone, 0, 0, 0]);
        body.weights.resize(body.weights.len() + nv, Vec4::new(1.0, 0.0, 0.0, 0.0));
        body.region_tags.resize(body.region_tags.len() + nv, PMAT_EYE);
        body.ao.resize(body.ao.len() + nv, 1.0);
        body.part_ids.resize(body.part_ids.len() + nt, PMAT_EYE as u32);

        // Blinking upper eyelid seated snugly over the eyeball (0.44 covers top ~1/5 of iris cleanly!).
        let mut lid = ShapeMesh::new();
        let lr = r_eye * 1.05;
        let l_segs = if lod == 0 { 16 } else { 10 };
        let l_rings = 6usize;
        for ri in 0..=l_rings {
            let phi = 0.44 + (PI * 0.5 - 0.44) * (ri as f32 / l_rings as f32);
            let cp = cos(phi);
            let sp = sin(phi);
            for si in 0..=l_segs {
                let theta = -PI * 0.48 + PI * 0.96 * (si as f32 / l_segs as f32);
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
        let l_nt = lid.indices.len() / 3;
        append_rigid_part(body, lid, lid_bone, PMAT_SKIN, spec.skin_color, 0.92);
        let cur_tris = body.mesh.indices.len() / 3;
        if body.part_ids.len() < cur_tris {
            body.part_ids.resize(cur_tris - l_nt, PMAT_SKIN as u32);
            body.part_ids.resize(cur_tris, PMAT_SKIN as u32);
        }
    }
}

/// Appends articulated hands oriented along the 35-degree A-pose forearm axis with distinct
/// separated fingers, dorsal knuckles, fingernails, palm vs back shaping, and proper grip weights.
pub fn append_hands_apose(
    body: &mut SkinnedBody,
    spec: &HumanoidSpec,
    m: &crate::people::anatomy::BodyMeasures,
    a: &crate::people::anatomy::BodyAnchors,
    lod: u8,
) {
    let k = m.height / 1.75;
    let skin = spec.skin_color;
    let nail_col = srgb_hex(0xe2, 0xcc, 0xc2);
    let sides = if lod == 0 { 8 } else { 6 };
    let rings = if lod == 0 { 2 } else { 1 };
    for &(sx, hand_b, finger_b, thumb_b, wrist, tip) in &[
        (-1.0f32, B_HAND_L, B_FINGERS_L, B_THUMB_L, a.wrist_l, a.hand_tip_l),
        (1.0f32, B_HAND_R, B_FINGERS_R, B_THUMB_R, a.wrist_r, a.hand_tip_r),
    ] {
        let dir = (tip - wrist).normalize_or(-Vec3::Y);
        let fwd = Vec3::new(0.0, 0.0, -1.0); // thumb side (radial)
        let side_in = Vec3::new(-sx, 0.0, 0.0); // palm normal faces inward toward thigh
        let side_out = -side_in; // dorsal back of hand
        let palm_len = m.hand_len * 0.49;
        let palm_end = wrist + dir * palm_len;

        // Broadened sculpted palm (dorsal flatter, palmar pads raised on thumb & pinky sides).
        for &(zf, r0, r1) in &[
            (0.018f32, 0.014f32, 0.016f32),
            (0.000,    0.016,    0.017),
            (-0.018,   0.014,    0.015),
        ] {
            let p0 = wrist + fwd * (zf * k * 0.72);
            let p1 = palm_end + fwd * (zf * k);
            append_blended_capsule(body, p0, p1, r0 * k, r1 * k, sides, 1, hand_b, hand_b, PMAT_SKIN, skin, 0.97);
        }
        // Thenar (thumb base) & hypothenar (pinky edge) palmar muscle pads (gives real palm shape!).
        append_blended_capsule(
            body,
            wrist + dir * (m.hand_len * 0.08) + fwd * (0.017 * k) + side_in * (0.010 * k),
            wrist + dir * (m.hand_len * 0.30) + fwd * (0.024 * k) + side_in * (0.012 * k),
            0.014 * k, 0.011 * k, sides, 1, hand_b, thumb_b, PMAT_SKIN, skin, 0.95,
        );
        append_blended_capsule(
            body,
            wrist + dir * (m.hand_len * 0.08) - fwd * (0.018 * k) + side_in * (0.008 * k),
            wrist + dir * (m.hand_len * 0.34) - fwd * (0.022 * k) + side_in * (0.009 * k),
            0.012 * k, 0.010 * k, sides, 1, hand_b, hand_b, PMAT_SKIN, skin, 0.95,
        );

        // Opposed articulated thumb (metacarpal + phalanx + dorsal nail).
        let th0 = wrist + dir * (m.hand_len * 0.16) + fwd * (0.024 * k) + side_in * (0.009 * k);
        let th_m = th0 + dir * (m.hand_len * 0.17) + fwd * (0.018 * k) + side_in * (0.004 * k);
        let th1 = th_m + dir * (m.hand_len * 0.16) + fwd * (0.010 * k) + side_in * (0.006 * k);
        append_blended_capsule(body, th0, th_m, 0.0108 * k, 0.0094 * k, sides, rings, hand_b, thumb_b, PMAT_SKIN, skin, 0.96);
        append_blended_capsule(body, th_m, th1, 0.0092 * k, 0.0074 * k, sides, 1, thumb_b, thumb_b, PMAT_SKIN, skin, 0.97);
        if lod == 0 {
            let tn0 = th1 - dir * (0.011 * k) + side_out * (0.0052 * k);
            let tn1 = th1 - dir * (0.002 * k) + side_out * (0.0048 * k);
            append_blended_capsule(body, tn0, tn1, 0.0052 * k, 0.0042 * k, 5, 1, thumb_b, thumb_b, PMAT_SKIN, nail_col, 1.0);
        }

        // Four distinctly separated fingers (visible even at 2-3 m, never fused mittens!).
        if lod < 2 {
            // (z_offset, len_frac, r_base, r_tip, splay_z)
            let specs = [
                (0.028f32,  0.46f32, 0.0094f32, 0.0068f32,  0.005f32), // index
                (0.009,     0.52,    0.0098,    0.0070,     0.001),    // middle (longest)
                (-0.010,    0.47,    0.0092,    0.0066,    -0.002),    // ring
                (-0.027,    0.37,    0.0078,    0.0056,    -0.006),    // pinky
            ];
            let f_sides = if lod == 0 { 7usize } else { 5usize };
            for (zf, lfrac, r0, r1, splay) in specs {
                let f0 = palm_end + fwd * (zf * k) - dir * (0.005 * k);
                // Relaxed natural anatomical pre-curl so closing 1-bone fingers makes a curved grip!
                let f_pip = f0 + dir * (m.hand_len * lfrac * 0.48) + fwd * (splay * 0.5 * k) + side_in * (0.011 * k);
                let f_tip = f0 + dir * (m.hand_len * lfrac * 0.96) + fwd * (splay * k) + side_in * (0.032 * k);
                // Smooth rounded dorsal MCP knuckle bump (no sharp hexagonal spikes!).
                if lod == 0 {
                    let kn = f0 + side_out * (0.0028 * k);
                    append_blended_capsule(body, kn, kn + dir * (0.005 * k), r0 * 1.06 * k, r0 * 0.94 * k, 8, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.93);
                }
                append_blended_capsule(body, f0, f_pip, r0 * k, (r0 * 0.88) * k, f_sides, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.96);
                append_blended_capsule(body, f_pip, f_tip, (r0 * 0.86) * k, r1 * k, f_sides, 1, finger_b, finger_b, PMAT_SKIN, skin, 0.97);
                if lod == 0 {
                    // Thin dorsal fingernail plate aligned to pre-curled fingertip.
                    let n0 = f_tip - dir * (0.010 * k) + side_out * (r1 * 0.72 * k);
                    let n1 = f_tip - dir * (0.0015 * k) + side_out * (r1 * 0.58 * k);
                    append_blended_capsule(body, n0, n1, r1 * 0.64 * k, r1 * 0.50 * k, 5, 1, finger_b, finger_b, PMAT_SKIN, nail_col, 1.0);
                }
            }
        } else {
            let m0 = palm_end - dir * (0.005 * k);
            let m1 = m0 + dir * (m.hand_len * 0.44);
            append_blended_capsule(body, m0, m1, 0.020 * k, 0.015 * k, 5, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.95);
        }
    }
}

/// Appends anatomical hands with knuckle bumps, palm pad, 5 fingers, and subtle nail plates (LOD 0).
pub fn append_hands(body: &mut SkinnedBody, k: f32, spec: &HumanoidSpec, lod: u8, wrist_x: f32, arm_y: f32) {
    let skin = spec.skin_color;
    let sides = if lod == 0 { 8 } else { 6 };
    let rings = if lod == 0 { 2 } else { 1 };
    let nail_col = srgb_hex(0xdf, 0xc8, 0xbf);
    for &(sx, hand_b, finger_b, thumb_b) in &[
        (-1.0f32, B_HAND_L, B_FINGERS_L, B_THUMB_L),
        (1.0f32, B_HAND_R, B_FINGERS_R, B_THUMB_R),
    ] {
        let wrist = Vec3::new(sx * wrist_x * k, arm_y, 0.0);
        let palm_end = wrist + Vec3::new(sx * 0.082 * k, -0.004 * k, 0.0);
        append_blended_capsule(body, wrist, palm_end, 0.021 * k, 0.029 * k, sides, rings, hand_b, finger_b, PMAT_SKIN, skin, 0.98);

        // Thenar thumb muscle pad on palm side.
        let pad_a = wrist + Vec3::new(sx * 0.018 * k, -0.010 * k, -0.018 * k);
        let pad_b = wrist + Vec3::new(sx * 0.048 * k, -0.014 * k, -0.028 * k);
        append_blended_capsule(body, pad_a, pad_b, 0.014 * k, 0.012 * k, sides, 1, hand_b, thumb_b, PMAT_SKIN, skin, 0.96);

        // Opposable thumb + nail plate.
        let th0 = wrist + Vec3::new(sx * 0.032 * k, -0.010 * k, -0.024 * k);
        let th1 = th0 + Vec3::new(sx * 0.046 * k, -0.013 * k, -0.024 * k);
        append_blended_capsule(body, th0, th1, 0.0105 * k, 0.0078 * k, sides, rings, hand_b, thumb_b, PMAT_SKIN, skin, 0.96);

        if lod == 0 {
            let specs = [
                (-0.025f32, 0.072f32, 0.0092f32, 0.0066f32),
                (-0.007f32, 0.080f32, 0.0095f32, 0.0068f32),
                (0.011f32,  0.074f32, 0.0089f32, 0.0064f32),
                (0.026f32,  0.058f32, 0.0078f32, 0.0055f32),
            ];
            for (zf, len, r0, r1) in specs {
                let f0 = palm_end + Vec3::new(sx * -0.006 * k, -0.002 * k, zf * k);
                let f_mid = f0 + Vec3::new(sx * len * 0.52 * k, -0.003 * k, zf * 0.08 * k);
                let f1 = f0 + Vec3::new(sx * len * k, -0.007 * k, zf * 0.14 * k);
                // Knuckle bump at MCP joint (visible at 1 m!).
                let kn = f0 + Vec3::new(0.0, r0 * 0.35 * k, 0.0);
                append_blended_capsule(body, kn, kn + Vec3::new(sx * 0.006 * k, 0.0, 0.0), r0 * 1.16 * k, r0 * 1.04 * k, 6, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.94);
                // Proximal + distal phalanx slight bend taper.
                append_blended_capsule(body, f0, f_mid, r0 * k, (r0 * 0.88) * k, 7, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.96);
                append_blended_capsule(body, f_mid, f1, (r0 * 0.88) * k, r1 * k, 7, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.96);
                // Subtle glossy fingernail plate perched on top of fingertip.
                let n0 = f1 - Vec3::new(sx * 0.012 * k, -r1 * 0.72 * k, 0.0);
                let n1 = f1 - Vec3::new(sx * 0.001 * k, -r1 * 0.68 * k, 0.0);
                append_blended_capsule(body, n0, n1, r1 * 0.72 * k, r1 * 0.58 * k, 6, 1, finger_b, finger_b, PMAT_SKIN, nail_col, 1.0);
            }
            // Thumb nail.
            let tn0 = th1 - Vec3::new(sx * 0.011 * k, -0.0055 * k, -0.002 * k);
            let tn1 = th1 - Vec3::new(sx * 0.001 * k, -0.0052 * k, -0.001 * k);
            append_blended_capsule(body, tn0, tn1, 0.0055 * k, 0.0046 * k, 6, 1, thumb_b, thumb_b, PMAT_SKIN, nail_col, 1.0);
        } else {
            let i0 = palm_end + Vec3::new(sx * -0.005 * k, -0.002 * k, -0.022 * k);
            let i1 = i0 + Vec3::new(sx * 0.070 * k, -0.005 * k, -0.010 * k);
            append_blended_capsule(body, i0, i1, 0.010 * k, 0.0072 * k, 6, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.96);
            let m0 = palm_end + Vec3::new(sx * -0.006 * k, -0.002 * k, 0.010 * k);
            let m1 = m0 + Vec3::new(sx * 0.068 * k, -0.006 * k, 0.006 * k);
            append_blended_capsule(body, m0, m1, 0.021 * k, 0.015 * k, 6, 1, hand_b, finger_b, PMAT_SKIN, skin, 0.95);
        }
    }
}
