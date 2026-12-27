//! Material part IDs, bone indices, glossy textured eyeballs and eyelids.
use crate::mesh::ShapeMesh;
use crate::people::skin::{append_rigid_part, SkinnedBody};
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
