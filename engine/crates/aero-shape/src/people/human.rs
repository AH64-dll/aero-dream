//! Anatomical 7.5-head humanoid SDF with sculpted faces, collarbones, elbows, calves, and multi-material clothes/hair.
use crate::mesh::ShapeMesh;
use crate::people::clothes::append_clothes_and_armour;
use crate::people::hair_cards::append_hair_and_beard;
use crate::people::head_mesh::append_parametric_head;
use crate::people::human_details::*;
use crate::people::sdf::{
    polygonize_mt, project_to_sdf, sd_capsule, sd_ellipsoid, sd_round_cone, smin,
    taubin_smooth, SdfGrid,
};
use crate::people::skin::{compute_bone_weights, smooth_weights_surface, BoneSeg, SkinnedBody};
use crate::people::spec::{BeardStyle, HumanoidSpec};
use crate::people::tex_head::head_uv;
use aero_math::{Vec2, Vec3, Vec4};

/// Evaluates the clean bare anatomical humanoid SDF (clothes & hair are crisp separate meshes!).
/// Feet soles rest strictly at `y = -0.90`; adult height `1.75` spans `[-0.90, +0.85]`.
pub fn eval_humanoid_sdf(p: Vec3, spec: &HumanoidSpec) -> (f32, u8) {
    let k = spec.height / 1.75;
    let b = spec.build.clamp(0.0, 1.0);
    let age = spec.age.clamp(0.0, 1.0);
    let fem = if spec.female { 1.0f32 } else { 0.0f32 };
    let fp = spec.face_params();

    let y0 = -0.90;
    let pl = Vec3::new(p.x / k, (p.y - y0) / k - 0.90, p.z / k);

    // Realistic proportions (narrower shoulders, smoother hips — NO riding-breeches shelf!).
    let w_hip = 0.132 + b * 0.022 + fem * 0.014;
    let w_waist = 0.114 + b * 0.026 - fem * 0.014 + age * 0.012;
    let w_chest = 0.144 + b * 0.024 - fem * 0.014;
    let shoulder_x = 0.172 + b * 0.020 - fem * 0.018;
    let arm_y = 0.556;
    let elbow_x = 0.455;
    let wrist_x = 0.705;

    // 1. Torso with smooth iliac/waist/ribcage transitions, sloping trapezius, and visible clavicles.
    let belly = age * 0.016 + b * 0.014;
    let d_pelvis = sd_ellipsoid(pl, Vec3::new(0.0, 0.068, 0.006), Vec3::new(w_hip, 0.118, 0.098 + b * 0.018));
    let d_waist = sd_ellipsoid(pl, Vec3::new(0.0, 0.240, -0.003 - belly * 0.3), Vec3::new(w_waist, 0.134, 0.090 + belly));
    let d_rib = sd_ellipsoid(pl, Vec3::new(0.0, 0.440, 0.004), Vec3::new(w_chest, 0.156, 0.104 + b * 0.018));
    let d_trap_l = sd_round_cone(pl, Vec3::new(-0.044, 0.608, 0.014), Vec3::new(-shoulder_x * 0.96, arm_y + 0.010, 0.004), 0.040, 0.036 + b * 0.006);
    let d_trap_r = sd_round_cone(pl, Vec3::new(0.044, 0.608, 0.014), Vec3::new(shoulder_x * 0.96, arm_y + 0.010, 0.004), 0.040, 0.036 + b * 0.006);
    // Subtle collarbones (clavicles) framing the suprasternal notch.
    let d_clav_l = sd_capsule(pl, Vec3::new(-0.018, 0.562, -0.064), Vec3::new(-shoulder_x * 0.88, 0.568, -0.030), 0.012);
    let d_clav_r = sd_capsule(pl, Vec3::new(0.018, 0.562, -0.064), Vec3::new(shoulder_x * 0.88, 0.568, -0.030), 0.012);
    let mut d = smin(d_pelvis, smin(d_waist, d_rib, 0.072), 0.068);
    d = smin(d, smin(d_trap_l, d_trap_r, 0.022), 0.030);
    d = smin(d, d_clav_l.min(d_clav_r), 0.010);

    // Pectorals / bust & glutes.
    let pec_z = -0.076 - fem * 0.020 - b * 0.008;
    let d_chest_l = sd_ellipsoid(pl, Vec3::new(-0.064, 0.420 - fem * 0.014, pec_z), Vec3::new(0.060 + fem * 0.005, 0.046 + fem * 0.016, 0.038 + fem * 0.020));
    let d_chest_r = sd_ellipsoid(pl, Vec3::new(0.064, 0.420 - fem * 0.014, pec_z), Vec3::new(0.060 + fem * 0.005, 0.046 + fem * 0.016, 0.038 + fem * 0.020));
    let d_glute_l = sd_ellipsoid(pl, Vec3::new(-0.068, 0.038, 0.056), Vec3::new(0.072 + b * 0.012, 0.076, 0.062 + fem * 0.012));
    let d_glute_r = sd_ellipsoid(pl, Vec3::new(0.068, 0.038, 0.056), Vec3::new(0.072 + b * 0.012, 0.076, 0.062 + fem * 0.012));
    d = smin(d, smin(d_chest_l, d_chest_r, 0.038), 0.034);
    d = smin(d, smin(d_glute_l, d_glute_r, 0.028), 0.030);

    // 2. Graceful neck cleanly meeting `head_mesh::append_parametric_head` inside the collar!
    let d_neck = sd_round_cone(pl, Vec3::new(0.0, 0.578, 0.008), Vec3::new(0.0, 0.640, 0.002), 0.043 + b * 0.005, 0.040 + b * 0.004);
    d = smin(d, d_neck, 0.020);
    let _ = fp;

    // 4. Sculpted arms: subtle teardrop deltoid, bicep fullness, narrow elbow + olecranon, forearm flare, oval wrist!
    let r_delt = 0.044 + b * 0.009;
    let r_bicep = 0.041 + b * 0.009;
    let r_elb = 0.032 + b * 0.006;
    let r_farm_hi = 0.038 + b * 0.007;
    let r_wrist = 0.023 + b * 0.004;
    for sx in [-1.0f32, 1.0f32] {
        let d_delt = sd_ellipsoid(pl, Vec3::new(sx * (shoulder_x + 0.008), arm_y + 0.004, 0.002), Vec3::new(r_delt * 1.15, r_delt * 0.90, r_delt * 0.90));
        let d_uarm = sd_round_cone(pl, Vec3::new(sx * (shoulder_x + 0.01), arm_y, 0.0), Vec3::new(sx * elbow_x, arm_y, 0.006), r_bicep, r_elb);
        let d_olec = sd_ellipsoid(pl, Vec3::new(sx * elbow_x, arm_y - 0.002, 0.020), Vec3::new(0.018, 0.020, 0.018));
        let d_farm_bulge = sd_ellipsoid(pl, Vec3::new(sx * (elbow_x + 0.068), arm_y, -0.002), Vec3::new(0.062, r_farm_hi * 0.90, r_farm_hi * 0.92));
        let d_farm = sd_round_cone(pl, Vec3::new(sx * elbow_x, arm_y, 0.004), Vec3::new(sx * wrist_x, arm_y, 0.0), r_elb * 0.94, r_wrist);
        d = smin(d, smin(d_delt, smin(d_uarm, smin(d_olec, smin(d_farm_bulge, d_farm, 0.024), 0.014), 0.018), 0.018), 0.020);
    }

    // 5. Sculpted legs: smooth quadriceps taper, distinct patella/kneecap, asymmetrical gastrocnemius calf, slim ankle!
    let r_thigh = 0.072 + b * 0.014 + fem * 0.008;
    let r_knee = 0.048 + b * 0.008;
    let r_calf = 0.052 + b * 0.009;
    let r_ankle = 0.032 + b * 0.005;
    let mut d_shoes = 1e4f32;
    for sx in [-1.0f32, 1.0f32] {
        let hip_x = sx * (0.088 + fem * 0.006);
        let d_thigh = sd_round_cone(pl, Vec3::new(hip_x, 0.025, 0.004), Vec3::new(sx * 0.095, -0.43, -0.004), r_thigh, r_knee);
        let d_pat = sd_ellipsoid(pl, Vec3::new(sx * 0.095, -0.422, -0.034), Vec3::new(0.030, 0.028, 0.022));
        let d_shin = sd_round_cone(pl, Vec3::new(sx * 0.095, -0.43, 0.0), Vec3::new(sx * 0.095, -0.82, 0.0), r_knee * 0.92, r_ankle);
        let d_calf = sd_ellipsoid(pl, Vec3::new(sx * 0.095, -0.555, 0.018), Vec3::new(r_calf * 0.72, 0.112, r_calf * 0.74));
        let d_leg = smin(d_thigh, smin(d_pat, smin(d_shin, d_calf, 0.034), 0.018), 0.022);
        d = smin(d, d_leg, 0.024);

        let raw_shoe = sd_round_cone(pl, Vec3::new(sx * 0.095, -0.855, 0.024), Vec3::new(sx * 0.095, -0.862, -0.148), 0.046 + b * 0.004, 0.040 + b * 0.004);
        d_shoes = d_shoes.min(raw_shoe.max(-0.90 - ly_of(pl)).max(ly_of(pl) + 0.790));
    }
    let _ = BeardStyle::None;
    (d.min(d_shoes) * k, REG_SKIN)
}

#[inline]
fn ly_of(pl: Vec3) -> f32 { pl.y }

/// Builds a complete multi-material skinned `HumanoidSpec` mesh with painted UVs, crisp 3D clothes, hair cards, eyes, and hands.
pub fn build_humanoid_body(spec: &HumanoidSpec, lod: u8) -> SkinnedBody {
    let k = spec.height / 1.75;
    let y0 = -0.90;
    let base_step = match lod {
        0 => 0.030 * k,
        1 => 0.042 * k,
        _ => 0.056 * k,
    };
    let (xs, ys, zs) = if lod == 0 {
        (
            SdfGrid::adaptive_axis(-0.82 * k, 0.82 * k, base_step * 1.15, &[(-0.12 * k, 0.12 * k, 0.015 * k)]),
            SdfGrid::adaptive_axis(
                y0 - 0.04 * k,
                y0 + 1.84 * k,
                base_step,
                &[(y0 + 1.50 * k, y0 + 1.82 * k, 0.014 * k), (y0 - 0.02 * k, y0 + 0.14 * k, 0.024 * k)],
            ),
            SdfGrid::adaptive_axis(-0.22 * k, 0.22 * k, base_step * 0.92, &[(-0.13 * k, 0.11 * k, 0.015 * k)]),
        )
    } else {
        let g = SdfGrid::uniform(
            Vec3::new(-0.82 * k, y0 - 0.04 * k, -0.22 * k),
            Vec3::new(0.82 * k, y0 + 1.84 * k, 0.22 * k),
            base_step,
        );
        (g.xs, g.ys, g.zs)
    };
    let grid = SdfGrid { xs, ys, zs };
    let sdf_fn = |p: Vec3| eval_humanoid_sdf(p, spec).0;

    let mut mesh = polygonize_mt(&grid, sdf_fn);
    project_to_sdf(&mut mesh, sdf_fn, 0.0020 * k, if lod == 0 { 2 } else { 1 });
    taubin_smooth(&mut mesh, if lod == 0 { 2 } else { 1 }, 0.45, -0.47);
    mesh.recompute_normals();

    let core_nv = mesh.positions.len();
    let core_nt = mesh.indices.len() / 3;
    let mut region_tags = Vec::with_capacity(core_nv);
    let mut ao = Vec::with_capacity(core_nv);
    let mut colors = Vec::with_capacity(core_nv);
    mesh.uvs = Vec::with_capacity(core_nv);

    // Assign crisp UVs (`head_uv` on head/neck!) and subtle fallback vertex color for stand-in LODs.
    for i in 0..core_nv {
        let p = mesh.positions[i];
        let lx = p.x / k;
        let ly = (p.y - y0) / k - 0.90;
        let lz = p.z / k;
        let n = mesh.normals[i];
        let d1 = sdf_fn(p + n * (0.036 * k));
        let occ = (d1 / (0.036 * k)).clamp(0.80, 1.0);
        let tag = if ly < -0.880 { REG_SOLE } else if ly < -0.785 { REG_SHOES } else { REG_SKIN };
        let (u, v) = if ly > 0.585 {
            head_uv(lx, ly, lz)
        } else {
            // Clean tileable cylindrical body UVs.
            ((aero_math::atan2(lx, -lz) / aero_math::TAU + 0.5) * 2.0, (ly + 0.90) * 1.4)
        };
        mesh.uvs.push(Vec2::new(u, v));
        let c = region_color(spec, tag);
        colors.push(Vec4::new(c.x * occ, c.y * occ, c.z * occ, 1.0));
        region_tags.push(tag);
        ao.push(occ);
    }
    mesh.recompute_tangents();

    // Assign material part ID per core triangle, culling skin strictly hidden under garments to prevent ALL clipping!
    let mut kept_indices = Vec::with_capacity(mesh.indices.len());
    let mut part_ids = Vec::with_capacity(core_nt);
    let has_shirt = spec.shirt.is_some();
    let has_coat = spec.coat.is_some();
    let has_trousers = spec.trousers.is_some();
    let has_armour = spec.armour.is_some();
    for t in 0..core_nt {
        let [a, b, c] = [mesh.indices[t * 3], mesh.indices[t * 3 + 1], mesh.indices[t * 3 + 2]];
        let center = (mesh.positions[a as usize] + mesh.positions[b as usize] + mesh.positions[c as usize]) * (1.0 / 3.0);
        let lx = (center.x / k).abs();
        let ly = (center.y - y0) / k - 0.90;
        let under_shirt = (has_shirt || has_coat) && ly > 0.14 && ly < 0.565 && lx < 0.58;
        let under_trousers = has_trousers && ly > -0.75 && ly < 0.105 && lx < 0.24;
        let under_armour = has_armour && ly > 0.22 && ly < 0.54 && lx < 0.19;
        if under_shirt || under_trousers || under_armour {
            continue;
        }
        let mid = if ly < -0.785 { PMAT_LEATHER as u32 } else { PMAT_SKIN as u32 };
        kept_indices.push(a);
        kept_indices.push(b);
        kept_indices.push(c);
        part_ids.push(mid);
    }
    mesh.indices = kept_indices;

    let mut body = SkinnedBody {
        mesh,
        colors,
        joints: vec![[0, 0, 0, 0]; core_nv],
        weights: vec![Vec4::new(1.0, 0.0, 0.0, 0.0); core_nv],
        bone_count: HUMANOID_BONE_COUNT,
        region_tags,
        ao,
        part_ids,
    };

    // Append crisp 3D garments & shiny metallic armour plates (projected tightly onto bare SDF!).
    let clothes_start = append_clothes_and_armour(&mut body, k, spec, &sdf_fn, lod);
    let clothes_end = body.mesh.positions.len();

    // Compute bone weights across bare body + crisp clothes (keeps clothes tightly coupled to skeleton!).
    let to_w = |lx: f32, ly: f32, lz: f32| Vec3::new(lx * k, y0 + (ly + 0.90) * k, lz * k);
    let segs = [
        BoneSeg { bone: B_PELVIS, a: to_w(0.0, 0.02, 0.0), b: to_w(0.0, 0.16, 0.0), scale: 1.05 * k },
        BoneSeg { bone: B_TORSO, a: to_w(0.0, 0.22, 0.0), b: to_w(0.0, 0.58, 0.0), scale: 1.25 * k },
        BoneSeg { bone: B_HEAD, a: to_w(0.0, 0.66, 0.0), b: to_w(0.0, 0.85, 0.0), scale: 0.95 * k },
        BoneSeg { bone: B_UPPER_ARM_L, a: to_w(-0.18, 0.556, 0.0), b: to_w(-0.45, 0.556, 0.0), scale: 0.88 * k },
        BoneSeg { bone: B_FOREARM_L, a: to_w(-0.46, 0.556, 0.0), b: to_w(-0.70, 0.556, 0.0), scale: 0.82 * k },
        BoneSeg { bone: B_UPPER_ARM_R, a: to_w(0.18, 0.556, 0.0), b: to_w(0.45, 0.556, 0.0), scale: 0.88 * k },
        BoneSeg { bone: B_FOREARM_R, a: to_w(0.46, 0.556, 0.0), b: to_w(0.70, 0.556, 0.0), scale: 0.82 * k },
        BoneSeg { bone: B_THIGH_L, a: to_w(-0.095, -0.02, 0.0), b: to_w(-0.095, -0.41, 0.0), scale: 0.90 * k },
        BoneSeg { bone: B_SHIN_L, a: to_w(-0.095, -0.45, 0.0), b: to_w(-0.095, -0.80, 0.0), scale: 0.86 * k },
        BoneSeg { bone: B_THIGH_R, a: to_w(0.095, -0.02, 0.0), b: to_w(0.095, -0.41, 0.0), scale: 0.90 * k },
        BoneSeg { bone: B_SHIN_R, a: to_w(0.095, -0.45, 0.0), b: to_w(0.095, -0.80, 0.0), scale: 0.86 * k },
        BoneSeg { bone: B_FOOT_L, a: to_w(-0.095, -0.85, 0.02), b: to_w(-0.095, -0.87, -0.15), scale: 0.80 * k },
        BoneSeg { bone: B_FOOT_R, a: to_w(0.095, -0.85, 0.02), b: to_w(0.095, -0.87, -0.15), scale: 0.80 * k },
    ];
    let mut core_j = Vec::new();
    let mut core_w = Vec::new();
    compute_bone_weights(&body.mesh.positions[..clothes_end], &segs, 2.5, &mut core_j, &mut core_w);
    body.joints[..clothes_end].copy_from_slice(&core_j);
    body.weights[..clothes_end].copy_from_slice(&core_w);

    let mut locked = vec![false; clothes_end];
    for i in 0..clothes_end {
        let p = body.mesh.positions[i];
        let ly = (p.y - y0) / k - 0.90;
        let lz = p.z / k;
        let lx = p.x / k;
        let tag = body.region_tags[i];
        if tag == REG_SHOES || tag == REG_SOLE {
            body.joints[i] = [if lx < 0.0 { B_FOOT_L } else { B_FOOT_R }, 0, 0, 0];
            body.weights[i] = Vec4::new(1.0, 0.0, 0.0, 0.0);
            locked[i] = true;
        } else if tag == REG_HELMET || tag == REG_HAT {
            body.joints[i] = [B_HEAD, 0, 0, 0];
            body.weights[i] = Vec4::new(1.0, 0.0, 0.0, 0.0);
            locked[i] = true;
        } else if i < clothes_start && ly > 0.625 && ly < 0.684 && lz < -0.042 && lx.abs() < 0.040 {
            let jaw_w = ((0.684 - ly) / 0.04).clamp(0.0, 0.78);
            body.joints[i] = [B_JAW, B_HEAD, 0, 0];
            body.weights[i] = Vec4::new(jaw_w, 1.0 - jaw_w, 0.0, 0.0);
            locked[i] = true;
        }
    }
    smooth_weights_surface(&body.mesh.indices, &mut body.joints[..clothes_end], &mut body.weights[..clothes_end], &locked, HUMANOID_BONE_COUNT as usize, 3, 0.45);

    // Append clean parametric sculpted head (`PMAT_HEAD`), glossy textured eyes/lids, hands, and hair/beard cards.
    append_parametric_head(&mut body, k, spec, lod);
    append_eyes_and_lids(&mut body, k, spec, lod);
    append_hands(&mut body, k, spec, lod, 0.705, y0 + (0.556 + 0.90) * k);
    append_hair_and_beard(&mut body, k, spec, lod);
    body
}

/// Evaluates just the watertight core SDF mesh (for topology checks like `is_closed_manifold()`).
pub fn build_humanoid_core_mesh(spec: &HumanoidSpec, lod: u8) -> ShapeMesh {
    let k = spec.height / 1.75;
    let y0 = -0.90;
    let step = match lod {
        0 => 0.025 * k,
        1 => 0.034 * k,
        _ => 0.046 * k,
    };
    let grid = SdfGrid::uniform(
        Vec3::new(-0.82 * k, y0 - 0.04 * k, -0.22 * k),
        Vec3::new(0.82 * k, y0 + 1.62 * k, 0.22 * k),
        step,
    );
    let sdf_fn = |p: Vec3| eval_humanoid_sdf(p, spec).0;
    let mut mesh = polygonize_mt(&grid, sdf_fn);
    project_to_sdf(&mut mesh, sdf_fn, 0.0025 * k, 1);
    mesh
}
