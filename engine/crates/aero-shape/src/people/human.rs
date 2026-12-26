//! Anatomical 7.5-head humanoid built from smooth-union SDFs, face planes, offset clothes, and skinning.
use crate::mesh::ShapeMesh;
use crate::people::human_details::*;
use crate::people::sdf::{
    assign_sdf_normals, polygonize_mt, project_to_sdf, sd_capsule, sd_ellipsoid, sd_round_cone,
    sd_vertical_loft, smax, smin, taubin_smooth, SdfGrid,
};
use crate::people::skin::{compute_bone_weights, smooth_weights_surface, BoneSeg, SkinnedBody};
use crate::people::spec::HumanoidSpec;
use aero_math::{Vec3, Vec4};

/// Evaluates the bare anatomical body SDF and garment offset surfaces at `p`.
/// Feet soles rest strictly at `y = -0.90`; adult height `1.75` spans `[-0.90, +0.85]`.
pub fn eval_humanoid_sdf(p: Vec3, spec: &HumanoidSpec) -> (f32, u8) {
    let k = spec.height / 1.75;
    let b = spec.build.clamp(0.0, 1.0);
    let age = spec.age.clamp(0.0, 1.0);
    let fem = if spec.female { 1.0f32 } else { 0.0f32 };

    // Transform into normalized 1.75 m adult local coordinates anchored at soles (-0.90).
    let y0 = -0.90;
    let ly = (p.y - y0) / k - 0.90;
    let lx = p.x / k;
    let lz = p.z / k;
    let pl = Vec3::new(lx, ly, lz);

    let w_hip = 0.148 + b * 0.032 + fem * 0.022;
    let w_waist = 0.126 + b * 0.038 - fem * 0.018 + age * 0.016;
    let w_chest = 0.168 + b * 0.036 - fem * 0.014;
    let shoulder_x = w_chest + 0.022;
    let arm_y = 0.562;
    let wrist_x = 0.720;

    // 1. Torso loft with subtle spinal S-curve, broader shoulders on male, narrower waist on female.
    let belly = age * 0.022 + b * 0.018;
    let d_torso = sd_vertical_loft(
        pl,
        &[
            (-0.01, 0.012, w_hip * 0.92, 0.105 + b * 0.022),
            (0.09, 0.006, w_hip, 0.114 + b * 0.026),
            (0.24, -0.005 - belly * 0.35, w_waist, 0.098 + belly),
            (0.42, -0.006, w_chest * 0.96, 0.114 + b * 0.022),
            (0.55, 0.002, shoulder_x, 0.100 + b * 0.020),
            (0.615, 0.005, 0.095 + b * 0.012, 0.070 + b * 0.008),
        ],
        0.022,
    );

    // Pectorals / bust & glutes for natural front/back anatomy.
    let pec_z = -0.088 - fem * 0.026 - b * 0.012;
    let pec_rx = 0.068 + fem * 0.005;
    let pec_ry = 0.052 + fem * 0.018;
    let pec_rz = 0.044 + fem * 0.024;
    let d_chest_l = sd_ellipsoid(pl, Vec3::new(-0.072, 0.415 - fem * 0.018, pec_z), Vec3::new(pec_rx, pec_ry, pec_rz));
    let d_chest_r = sd_ellipsoid(pl, Vec3::new(0.072, 0.415 - fem * 0.018, pec_z), Vec3::new(pec_rx, pec_ry, pec_rz));
    let d_glute_l = sd_ellipsoid(pl, Vec3::new(-0.076, 0.032, 0.072), Vec3::new(0.082 + b * 0.016, 0.084, 0.074 + fem * 0.014));
    let d_glute_r = sd_ellipsoid(pl, Vec3::new(0.076, 0.032, 0.072), Vec3::new(0.082 + b * 0.016, 0.084, 0.074 + fem * 0.014));
    let mut d = smin(d_torso, smin(d_chest_l, d_chest_r, 0.045), 0.038);
    d = smin(d, smin(d_glute_l, d_glute_r, 0.035), 0.036);

    // 2. Neck blending smoothly from trapezius into base of skull.
    let d_neck = sd_round_cone(pl, Vec3::new(0.0, 0.575, 0.008), Vec3::new(0.0, 0.695, -0.004), 0.058 + b * 0.01, 0.049 + b * 0.008);
    d = smin(d, d_neck, 0.030);

    // 3. Head with real face planes: cranium, jaw/chin, brow, nose, cheekbones, lips, ears, sockets.
    let head_y = 0.748;
    let d_cranium = sd_ellipsoid(pl, Vec3::new(0.0, head_y + 0.018, 0.008), Vec3::new(0.078, 0.095, 0.096));
    let jaw_w = 0.056 - fem * 0.007;
    let d_jaw = sd_round_cone(pl, Vec3::new(0.0, head_y - 0.020, -0.026), Vec3::new(0.0, head_y - 0.112, -0.068), jaw_w, 0.029 - fem * 0.003);
    let d_cheek_l = sd_ellipsoid(pl, Vec3::new(-0.048, head_y - 0.024, -0.058), Vec3::new(0.026, 0.022, 0.030));
    let d_cheek_r = sd_ellipsoid(pl, Vec3::new(0.048, head_y - 0.024, -0.058), Vec3::new(0.026, 0.022, 0.030));
    let d_brow = sd_capsule(pl, Vec3::new(-0.046, head_y + 0.022, -0.080), Vec3::new(0.046, head_y + 0.022, -0.080), 0.015);
    let d_nose_bridge = sd_round_cone(pl, Vec3::new(0.0, head_y + 0.014, -0.082), Vec3::new(0.0, head_y - 0.036, -0.106), 0.011, 0.013);
    let d_nostril_l = sd_ellipsoid(pl, Vec3::new(-0.011, head_y - 0.038, -0.093), Vec3::new(0.009, 0.008, 0.010));
    let d_nostril_r = sd_ellipsoid(pl, Vec3::new(0.011, head_y - 0.038, -0.093), Vec3::new(0.009, 0.008, 0.010));
    let d_lips_u = sd_capsule(pl, Vec3::new(-0.019, head_y - 0.060, -0.085), Vec3::new(0.019, head_y - 0.060, -0.085), 0.0075);
    let d_lips_l = sd_capsule(pl, Vec3::new(-0.017, head_y - 0.072, -0.083), Vec3::new(0.017, head_y - 0.072, -0.083), 0.0080);
    let d_ear_l = sd_ellipsoid(pl, Vec3::new(-0.080, head_y - 0.008, 0.008), Vec3::new(0.012, 0.031, 0.019));
    let d_ear_r = sd_ellipsoid(pl, Vec3::new(0.080, head_y - 0.008, 0.008), Vec3::new(0.012, 0.031, 0.019));

    let mut d_head = smin(d_cranium, d_jaw, 0.028);
    d_head = smin(d_head, smin(d_cheek_l, d_cheek_r, 0.020), 0.020);
    d_head = smin(d_head, d_brow, 0.012);
    let d_nose = smin(d_nose_bridge, smin(d_nostril_l, d_nostril_r, 0.008), 0.008);
    d_head = smin(d_head, d_nose, 0.009);
    let d_lips = smin(d_lips_u, d_lips_l, 0.005);
    d_head = smin(d_head, d_lips, 0.007);
    // Carve eye sockets softly so eyeballs sit naturally under the brow ridge.
    let sock_l = (pl - Vec3::new(-0.031, head_y - 0.004, -0.090)).length() - 0.021;
    let sock_r = (pl - Vec3::new(0.031, head_y - 0.004, -0.090)).length() - 0.021;
    d_head = smax(d_head, -sock_l.min(sock_r), 0.008);
    d_head = smin(d_head, d_ear_l.min(d_ear_r), 0.008);
    d = smin(d, d_head, 0.020);

    // 4. Rounded deltoids + tapered arms blending smoothly into the ribcage.
    let r_delt = 0.064 + b * 0.015;
    let r_elb = 0.044 + b * 0.011;
    let r_wrist = 0.030 + b * 0.007;
    for sx in [-1.0f32, 1.0f32] {
        let d_delt = sd_ellipsoid(pl, Vec3::new(sx * (shoulder_x + 0.010), arm_y + 0.005, 0.0), Vec3::new(r_delt * 1.15, r_delt * 0.98, r_delt * 0.95));
        let d_uarm = sd_round_cone(pl, Vec3::new(sx * shoulder_x, arm_y, 0.0), Vec3::new(sx * 0.47, arm_y, 0.006), r_delt * 0.85, r_elb);
        let d_farm = sd_round_cone(pl, Vec3::new(sx * 0.47, arm_y, 0.006), Vec3::new(sx * wrist_x, arm_y, 0.0), r_elb * 0.96, r_wrist);
        d = smin(d, smin(d_delt, smin(d_uarm, d_farm, 0.020), 0.024), 0.032);
    }

    // 5. Legs (thighs, knees, sculpted calf swell, ankles) and shoes resting strictly at y = -0.90.
    let r_thigh = 0.088 + b * 0.022 + fem * 0.010;
    let r_knee = 0.056 + b * 0.012;
    let r_calf = 0.060 + b * 0.012;
    let r_ankle = 0.039 + b * 0.008;
    let mut d_shoes = 1e4f32;
    for sx in [-1.0f32, 1.0f32] {
        let hip_x = sx * (0.095 + fem * 0.006);
        let d_thigh = sd_round_cone(pl, Vec3::new(hip_x, 0.03, 0.004), Vec3::new(sx * 0.10, -0.43, -0.004), r_thigh, r_knee);
        let d_pat = sd_ellipsoid(pl, Vec3::new(sx * 0.10, -0.425, -0.034), Vec3::new(0.038, 0.036, 0.028));
        let d_shin = sd_round_cone(pl, Vec3::new(sx * 0.10, -0.43, 0.0), Vec3::new(sx * 0.10, -0.82, 0.0), r_knee * 0.95, r_ankle);
        let d_calf = sd_ellipsoid(pl, Vec3::new(sx * 0.10, -0.57, 0.028), Vec3::new(r_calf * 0.92, 0.115, r_calf * 0.96));
        let d_leg = smin(d_thigh, smin(d_pat, smin(d_shin, d_calf, 0.024), 0.020), 0.025);
        d = smin(d, d_leg, 0.030);

        // Shoe: sculpted rounded foot with flat sole at ly = -0.90.
        let heel = Vec3::new(sx * 0.10, -0.855, 0.025);
        let toe = Vec3::new(sx * 0.10, -0.862, -0.150);
        let raw_shoe = sd_round_cone(pl, heel, toe, 0.050 + b * 0.006, 0.045 + b * 0.006);
        let flat_bottom = -0.90 - ly;
        let flat_collar = ly - (-0.790);
        let shoe = raw_shoe.max(flat_bottom).max(flat_collar);
        d_shoes = d_shoes.min(shoe);
    }

    let body_d = d * k;
    let shoes_d = d_shoes * k;
    let (garment_d, garment_reg) = eval_garments(p, k, spec, body_d, w_hip, w_waist, w_chest, b);

    let mut out_d = body_d;
    let mut out_reg = REG_SKIN;
    if shoes_d < out_d {
        out_d = shoes_d;
        out_reg = if ly < -0.880 { REG_SOLE } else { REG_SHOES };
    }
    if garment_d < out_d {
        out_d = garment_d;
        out_reg = garment_reg;
    }
    if out_reg == REG_SKIN {
        if d_lips * k <= body_d + 0.003 * k && ly > 0.665 && ly < 0.700 && lz < -0.075 {
            out_reg = REG_LIPS;
        } else if ly > 0.764 && ly < 0.780 && lz < -0.072 && lx.abs() > 0.012 && lx.abs() < 0.052 {
            out_reg = REG_BROW;
        }
    }
    (out_d, out_reg)
}

/// Builds a complete watertight, skinned, shaded `HumanoidSpec` mesh at LOD `0`, `1`, or `2`.
pub fn build_humanoid_body(spec: &HumanoidSpec, lod: u8) -> SkinnedBody {
    let k = spec.height / 1.75;
    let y0 = -0.90;
    let base_step = match lod {
        0 => 0.022 * k,
        1 => 0.032 * k,
        _ => 0.044 * k,
    };
    let (xs, ys, zs) = if lod == 0 {
        (
            SdfGrid::adaptive_axis(-0.84 * k, 0.84 * k, base_step * 1.15, &[(-0.14 * k, 0.14 * k, 0.012 * k)]),
            SdfGrid::adaptive_axis(
                y0 - 0.04 * k,
                y0 + 1.88 * k,
                base_step,
                &[(y0 + 1.50 * k, y0 + 1.82 * k, 0.011 * k), (y0 - 0.02 * k, y0 + 0.16 * k, 0.016 * k)],
            ),
            SdfGrid::adaptive_axis(-0.24 * k, 0.24 * k, base_step * 0.90, &[(-0.14 * k, 0.13 * k, 0.012 * k)]),
        )
    } else {
        let g = SdfGrid::uniform(
            Vec3::new(-0.84 * k, y0 - 0.04 * k, -0.24 * k),
            Vec3::new(0.84 * k, y0 + 1.88 * k, 0.24 * k),
            base_step,
        );
        (g.xs, g.ys, g.zs)
    };
    let grid = SdfGrid { xs, ys, zs };
    let sdf_fn = |p: Vec3| eval_humanoid_sdf(p, spec).0;

    let mut mesh = polygonize_mt(&grid, sdf_fn);
    project_to_sdf(&mut mesh, sdf_fn, 0.0025 * k, if lod == 0 { 2 } else { 1 });
    taubin_smooth(&mut mesh, if lod == 0 { 2 } else { 1 }, 0.45, -0.48);
    assign_sdf_normals(&mut mesh, sdf_fn, 0.003 * k);

    let nv = mesh.positions.len();
    let mut region_tags = Vec::with_capacity(nv);
    let mut ao = Vec::with_capacity(nv);
    let mut colors = Vec::with_capacity(nv);
    for i in 0..nv {
        let p = mesh.positions[i];
        let (_, tag) = eval_humanoid_sdf(p, spec);
        let n = apply_surface_detail_normal(p, mesh.normals[i], k, tag);
        mesh.normals[i] = n;
        // Cheap 2-tap SDF ambient occlusion darkens eye sockets, armpits, groin, and hems.
        let d1 = sdf_fn(p + n * (0.032 * k));
        let d2 = sdf_fn(p + n * (0.075 * k));
        let occ = ((d1 / (0.032 * k)) * 0.55 + (d2 / (0.075 * k)) * 0.45).clamp(0.45, 1.0);
        let c = region_color(spec, tag);
        colors.push(Vec4::new(c.x * occ, c.y * occ, c.z * occ, 1.0));
        region_tags.push(tag);
        ao.push(occ);
    }
    mesh.apply_box_uvs(0.45);
    mesh.recompute_tangents();

    // Distance-to-bone skin weights matching `aero_anim::character::humanoid_skeleton()`.
    let to_w = |lx: f32, ly: f32, lz: f32| Vec3::new(lx * k, y0 + (ly + 0.90) * k, lz * k);
    let segs = [
        BoneSeg { bone: B_PELVIS, a: to_w(0.0, 0.02, 0.0), b: to_w(0.0, 0.16, 0.0), scale: 1.05 * k },
        BoneSeg { bone: B_TORSO, a: to_w(0.0, 0.22, 0.0), b: to_w(0.0, 0.58, 0.0), scale: 1.20 * k },
        BoneSeg { bone: B_HEAD, a: to_w(0.0, 0.66, 0.0), b: to_w(0.0, 0.85, 0.0), scale: 0.95 * k },
        BoneSeg { bone: B_UPPER_ARM_L, a: to_w(-0.20, 0.562, 0.0), b: to_w(-0.46, 0.562, 0.0), scale: 0.90 * k },
        BoneSeg { bone: B_FOREARM_L, a: to_w(-0.48, 0.562, 0.0), b: to_w(-0.72, 0.562, 0.0), scale: 0.85 * k },
        BoneSeg { bone: B_UPPER_ARM_R, a: to_w(0.20, 0.562, 0.0), b: to_w(0.46, 0.562, 0.0), scale: 0.90 * k },
        BoneSeg { bone: B_FOREARM_R, a: to_w(0.48, 0.562, 0.0), b: to_w(0.72, 0.562, 0.0), scale: 0.85 * k },
        BoneSeg { bone: B_THIGH_L, a: to_w(-0.10, -0.02, 0.0), b: to_w(-0.10, -0.41, 0.0), scale: 0.92 * k },
        BoneSeg { bone: B_SHIN_L, a: to_w(-0.10, -0.45, 0.0), b: to_w(-0.10, -0.80, 0.0), scale: 0.88 * k },
        BoneSeg { bone: B_THIGH_R, a: to_w(0.10, -0.02, 0.0), b: to_w(0.10, -0.41, 0.0), scale: 0.92 * k },
        BoneSeg { bone: B_SHIN_R, a: to_w(0.10, -0.45, 0.0), b: to_w(0.10, -0.80, 0.0), scale: 0.88 * k },
        BoneSeg { bone: B_FOOT_L, a: to_w(-0.10, -0.85, 0.02), b: to_w(-0.10, -0.87, -0.15), scale: 0.80 * k },
        BoneSeg { bone: B_FOOT_R, a: to_w(0.10, -0.85, 0.02), b: to_w(0.10, -0.87, -0.15), scale: 0.80 * k },
    ];
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    compute_bone_weights(&mesh.positions, &segs, 3.0, &mut joints, &mut weights);

    // Pin lower jaw/chin skin vertices slightly to `B_JAW` so speech animates the mouth/jaw.
    let mut locked = vec![false; nv];
    for i in 0..nv {
        let p = mesh.positions[i];
        let ly = (p.y - y0) / k - 0.90;
        let lz = p.z / k;
        let lx = p.x / k;
        if region_tags[i] == REG_SHOES || region_tags[i] == REG_SOLE {
            let foot = if lx < 0.0 { B_FOOT_L } else { B_FOOT_R };
            joints[i] = [foot, 0, 0, 0];
            weights[i] = Vec4::new(1.0, 0.0, 0.0, 0.0);
            locked[i] = true;
        } else if (region_tags[i] == REG_SKIN || region_tags[i] == REG_LIPS)
            && ly > 0.62 && ly < 0.682 && lz < -0.045 && lx.abs() < 0.045
        {
            let jaw_w = ((0.682 - ly) / 0.04).clamp(0.0, 0.85);
            joints[i] = [B_JAW, B_HEAD, 0, 0];
            weights[i] = Vec4::new(jaw_w, 1.0 - jaw_w, 0.0, 0.0);
            locked[i] = true;
        }
    }
    smooth_weights_surface(&mesh.indices, &mut joints, &mut weights, &locked, HUMANOID_BONE_COUNT as usize, 3, 0.45);

    let mut body = SkinnedBody {
        mesh,
        colors,
        joints,
        weights,
        bone_count: HUMANOID_BONE_COUNT,
        region_tags,
        ao,
    };

    // Append articulated eyeballs, upper eyelids, and fingers/hands.
    append_eyes_and_lids(&mut body, k, spec, lod);
    let arm_y = y0 + (0.562 + 0.90) * k;
    let wrist_x = 0.720;
    append_hands(&mut body, k, spec, lod, wrist_x, arm_y);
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
        Vec3::new(-0.84 * k, y0 - 0.04 * k, -0.24 * k),
        Vec3::new(0.84 * k, y0 + 1.88 * k, 0.24 * k),
        step,
    );
    let sdf_fn = |p: Vec3| eval_humanoid_sdf(p, spec).0;
    let mut mesh = polygonize_mt(&grid, sdf_fn);
    project_to_sdf(&mut mesh, sdf_fn, 0.0025 * k, 1);
    mesh
}
