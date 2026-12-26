//! Smooth anatomical 7.5-head humanoid built from continuous SDF ellipsoids/cones (no hard cutoffs).
use crate::mesh::ShapeMesh;
use crate::people::human_details::*;
use crate::people::sdf::{
    polygonize_mt, project_to_sdf, sd_capsule, sd_ellipsoid, sd_round_cone, sd_vertical_loft,
    smax, smin, taubin_smooth, SdfGrid,
};
use crate::people::skin::{compute_bone_weights, smooth_weights_surface, BoneSeg, SkinnedBody};
use crate::people::spec::{HairStyle, HumanoidSpec};
use aero_math::{cos, sin, Vec3, Vec4};

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Evaluates a smooth, continuous, artifact-free anatomical humanoid SDF.
/// Feet soles rest strictly at `y = -0.90`; adult height `1.75` spans `[-0.90, +0.85]`.
pub fn eval_humanoid_sdf(p: Vec3, spec: &HumanoidSpec) -> (f32, u8) {
    let k = spec.height / 1.75;
    let b = spec.build.clamp(0.0, 1.0);
    let age = spec.age.clamp(0.0, 1.0);
    let fem = if spec.female { 1.0f32 } else { 0.0f32 };

    let y0 = -0.90;
    let ly = (p.y - y0) / k - 0.90;
    let lx = p.x / k;
    let lz = p.z / k;
    let pl = Vec3::new(lx, ly, lz);

    let w_hip = 0.146 + b * 0.028 + fem * 0.020;
    let w_waist = 0.124 + b * 0.032 - fem * 0.016 + age * 0.014;
    let w_chest = 0.162 + b * 0.028 - fem * 0.014;
    let shoulder_x = w_chest + 0.012;
    let arm_y = 0.556;
    let wrist_x = 0.720;

    // 1. Torso from smooth overlapping ellipsoids with graceful sloped shoulders.
    let belly = age * 0.020 + b * 0.016;
    let d_pelvis = sd_ellipsoid(pl, Vec3::new(0.0, 0.068, 0.008), Vec3::new(w_hip, 0.122, 0.110 + b * 0.022));
    let d_waist = sd_ellipsoid(pl, Vec3::new(0.0, 0.240, -0.004 - belly * 0.3), Vec3::new(w_waist, 0.132, 0.098 + belly));
    let d_rib = sd_ellipsoid(pl, Vec3::new(0.0, 0.435, 0.002), Vec3::new(w_chest, 0.162, 0.114 + b * 0.022));
    let d_trap_l = sd_round_cone(pl, Vec3::new(-0.042, 0.602, 0.010), Vec3::new(-shoulder_x, arm_y, 0.002), 0.048, 0.052 + b * 0.008);
    let d_trap_r = sd_round_cone(pl, Vec3::new(0.042, 0.602, 0.010), Vec3::new(shoulder_x, arm_y, 0.002), 0.048, 0.052 + b * 0.008);
    let mut d = smin(d_pelvis, smin(d_waist, d_rib, 0.072), 0.068);
    d = smin(d, smin(d_trap_l, d_trap_r, 0.028), 0.040);

    // Pectorals / bust & glutes.
    let pec_z = -0.082 - fem * 0.024 - b * 0.010;
    let d_chest_l = sd_ellipsoid(pl, Vec3::new(-0.068, 0.415 - fem * 0.016, pec_z), Vec3::new(0.066 + fem * 0.006, 0.050 + fem * 0.018, 0.042 + fem * 0.022));
    let d_chest_r = sd_ellipsoid(pl, Vec3::new(0.068, 0.415 - fem * 0.016, pec_z), Vec3::new(0.066 + fem * 0.006, 0.050 + fem * 0.018, 0.042 + fem * 0.022));
    let d_glute_l = sd_ellipsoid(pl, Vec3::new(-0.074, 0.035, 0.066), Vec3::new(0.080 + b * 0.014, 0.082, 0.068 + fem * 0.014));
    let d_glute_r = sd_ellipsoid(pl, Vec3::new(0.074, 0.035, 0.066), Vec3::new(0.080 + b * 0.014, 0.082, 0.068 + fem * 0.014));
    d = smin(d, smin(d_chest_l, d_chest_r, 0.042), 0.040);
    d = smin(d, smin(d_glute_l, d_glute_r, 0.032), 0.034);

    // 2. Slimmer, graceful human neck clearly separating head from shoulders.
    let d_neck = sd_round_cone(pl, Vec3::new(0.0, 0.578, 0.008), Vec3::new(0.0, 0.708, -0.002), 0.044 + b * 0.007, 0.039 + b * 0.005);
    d = smin(d, d_neck, 0.026);

    // 3. Soft oval human head with brow, nose, jaw, ears, recessed eye sockets, and gentle lips.
    let head_y = 0.758;
    let d_cranium = sd_ellipsoid(pl, Vec3::new(0.0, head_y + 0.020, 0.008), Vec3::new(0.076, 0.095, 0.094));
    let jaw_w = 0.056 - fem * 0.005;
    let d_jaw = sd_round_cone(pl, Vec3::new(0.0, head_y - 0.016, -0.018), Vec3::new(0.0, head_y - 0.098, -0.056), jaw_w, 0.032 - fem * 0.003);
    let d_cheek_l = sd_ellipsoid(pl, Vec3::new(-0.038, head_y - 0.022, -0.052), Vec3::new(0.028, 0.024, 0.032));
    let d_cheek_r = sd_ellipsoid(pl, Vec3::new(0.038, head_y - 0.022, -0.052), Vec3::new(0.028, 0.024, 0.032));
    let d_brow = sd_capsule(pl, Vec3::new(-0.042, head_y + 0.022, -0.076), Vec3::new(0.042, head_y + 0.022, -0.076), 0.014);
    let d_nose = smin(
        sd_round_cone(pl, Vec3::new(0.0, head_y + 0.012, -0.080), Vec3::new(0.0, head_y - 0.030, -0.102), 0.011, 0.012),
        sd_ellipsoid(pl, Vec3::new(0.0, head_y - 0.032, -0.092), Vec3::new(0.016, 0.009, 0.011)),
        0.008,
    );
    let d_lips = sd_ellipsoid(pl, Vec3::new(0.0, head_y - 0.056, -0.082), Vec3::new(0.022, 0.009, 0.010));
    let d_ear_l = sd_ellipsoid(pl, Vec3::new(-0.073, head_y - 0.004, 0.008), Vec3::new(0.009, 0.024, 0.015));
    let d_ear_r = sd_ellipsoid(pl, Vec3::new(0.073, head_y - 0.004, 0.008), Vec3::new(0.009, 0.024, 0.015));

    let mut d_head = smin(d_cranium, d_jaw, 0.032);
    d_head = smin(d_head, smin(d_cheek_l, d_cheek_r, 0.022), 0.024);
    d_head = smin(d_head, d_brow, 0.014);
    d_head = smin(d_head, d_nose, 0.010);
    d_head = smin(d_head, d_lips, 0.008);
    // Clean recessed sockets framing eyeballs so sclera, iris, and pupil stay clearly visible.
    let sock_l = (pl - Vec3::new(-0.030, head_y - 0.004, -0.090)).length() - 0.020;
    let sock_r = (pl - Vec3::new(0.030, head_y - 0.004, -0.090)).length() - 0.020;
    d_head = smax(d_head, -sock_l.min(sock_r), 0.007);
    d_head = smin(d_head, d_ear_l.min(d_ear_r), 0.008);
    d = smin(d, d_head, 0.020);

    // 4. Smooth rounded deltoids and tapered arms (tight armpit blend avoids boxy shoulder pads).
    let r_delt = 0.062 + b * 0.012;
    let r_elb = 0.042 + b * 0.009;
    let r_wrist = 0.028 + b * 0.006;
    for sx in [-1.0f32, 1.0f32] {
        let d_delt = sd_ellipsoid(pl, Vec3::new(sx * (shoulder_x + 0.005), arm_y + 0.002, 0.0), Vec3::new(r_delt * 1.1, r_delt * 0.96, r_delt * 0.95));
        let d_uarm = sd_round_cone(pl, Vec3::new(sx * shoulder_x, arm_y, 0.0), Vec3::new(sx * 0.47, arm_y, 0.005), r_delt * 0.85, r_elb);
        let d_farm = sd_round_cone(pl, Vec3::new(sx * 0.47, arm_y, 0.005), Vec3::new(sx * wrist_x, arm_y, 0.0), r_elb * 0.96, r_wrist);
        d = smin(d, smin(d_delt, smin(d_uarm, d_farm, 0.022), 0.020), 0.026);
    }

    // 5. Sculpted legs & shoes strictly resting at y = -0.90.
    let r_thigh = 0.084 + b * 0.018 + fem * 0.010;
    let r_knee = 0.054 + b * 0.010;
    let r_calf = 0.058 + b * 0.010;
    let r_ankle = 0.038 + b * 0.007;
    let mut d_shoes = 1e4f32;
    for sx in [-1.0f32, 1.0f32] {
        let hip_x = sx * (0.095 + fem * 0.006);
        let d_thigh = sd_round_cone(pl, Vec3::new(hip_x, 0.03, 0.004), Vec3::new(sx * 0.10, -0.43, -0.004), r_thigh, r_knee);
        let d_pat = sd_ellipsoid(pl, Vec3::new(sx * 0.10, -0.425, -0.032), Vec3::new(0.036, 0.034, 0.026));
        let d_shin = sd_round_cone(pl, Vec3::new(sx * 0.10, -0.43, 0.0), Vec3::new(sx * 0.10, -0.82, 0.0), r_knee * 0.95, r_ankle);
        let d_calf = sd_ellipsoid(pl, Vec3::new(sx * 0.10, -0.56, 0.017), Vec3::new(r_calf * 0.78, 0.115, r_calf * 0.76));
        let d_leg = smin(d_thigh, smin(d_pat, smin(d_shin, d_calf, 0.036), 0.020), 0.026);
        d = smin(d, d_leg, 0.028);

        let raw_shoe = sd_round_cone(pl, Vec3::new(sx * 0.10, -0.855, 0.025), Vec3::new(sx * 0.10, -0.862, -0.150), 0.050 + b * 0.005, 0.044 + b * 0.005);
        d_shoes = d_shoes.min(raw_shoe.max(-0.90 - ly).max(ly + 0.790));
    }

    // Continuous smooth garment thickness offset (eliminates ALL hard `if` SDF discontinuities!).
    let mut garment_thick = 0.0f32;
    if spec.shirt.is_some() {
        let m_torso = smoothstep(0.08, 0.12, ly) * smoothstep(0.625, 0.59, ly) * smoothstep(w_chest + 0.08, w_chest + 0.01, lx.abs());
        let m_sleeve = smoothstep(0.45, 0.49, ly) * smoothstep(0.65, 0.61, ly) * smoothstep(0.65, 0.59, lx.abs());
        garment_thick = garment_thick.max(0.008 * m_torso.max(m_sleeve));
    }
    if spec.trousers.is_some() {
        let m_tr = smoothstep(-0.79, -0.75, ly) * smoothstep(0.16, 0.12, ly);
        garment_thick = garment_thick.max(0.009 * m_tr);
    }
    if spec.coat.is_some() {
        let m_ct = smoothstep(-0.22, -0.16, ly) * smoothstep(0.63, 0.59, ly);
        garment_thick = garment_thick.max(0.016 * m_ct);
    }
    let mut out_d = (d - garment_thick).min(d_shoes);

    // Sculpted independent smooth accessories (skirt, armour pauldrons/cuirass, hair, hat, helmet).
    if spec.skirt.is_some() {
        let pleats = sin(aero_math::atan2(lz, lx) * 12.0) * 0.006;
        let d_skirt = sd_vertical_loft(
            pl,
            &[
                (-0.36, 0.010, w_hip + 0.095 + pleats, 0.175 + b * 0.025 + pleats),
                (-0.12, 0.012, w_hip + 0.048 + pleats * 0.6, 0.148 + b * 0.022),
                (0.10, 0.010, w_hip + 0.022, 0.128 + b * 0.018),
                (0.185, 0.000, w_waist + 0.018, 0.114 + b * 0.018),
            ],
            0.010,
        );
        out_d = smin(out_d, d_skirt, 0.012);
    }
    if spec.armour.is_some() {
        let cuirass = sd_ellipsoid(pl, Vec3::new(0.0, 0.365, -0.004), Vec3::new(w_chest + 0.026, 0.215, 0.130 + b * 0.024));
        let paul_l = sd_ellipsoid(pl, Vec3::new(-(shoulder_x + 0.008), arm_y + 0.010, 0.0), Vec3::new(0.080, 0.070, 0.086));
        let paul_r = sd_ellipsoid(pl, Vec3::new(shoulder_x + 0.008, arm_y + 0.010, 0.0), Vec3::new(0.080, 0.070, 0.086));
        out_d = smin(out_d, smin(cuirass, paul_l.min(paul_r), 0.022), 0.014);
    }
    if spec.helmet.is_none() {
        match spec.hair {
            HairStyle::Bald => {}
            HairStyle::Short => {
                let cap = sd_ellipsoid(pl, Vec3::new(0.0, head_y + 0.036, 0.016), Vec3::new(0.084, 0.092, 0.100));
                let back = sd_ellipsoid(pl, Vec3::new(0.0, head_y - 0.008, 0.044), Vec3::new(0.076, 0.068, 0.072));
                out_d = smin(out_d, smin(cap, back, 0.020), 0.008);
            }
            HairStyle::Long => {
                let cap = sd_ellipsoid(pl, Vec3::new(0.0, head_y + 0.038, 0.018), Vec3::new(0.088, 0.096, 0.104));
                let drape = sd_capsule(pl, Vec3::new(0.0, head_y + 0.010, 0.060), Vec3::new(0.0, 0.52, 0.085), 0.078);
                out_d = smin(out_d, smin(cap, drape, 0.028), 0.010);
            }
        }
    }
    if spec.hat.is_some() {
        let brim = sd_vertical_loft(pl, &[(0.790, 0.005, 0.156, 0.168), (0.806, 0.005, 0.152, 0.164)], 0.006);
        let crown = sd_vertical_loft(pl, &[(0.804, 0.008, 0.095, 0.106), (0.878, 0.010, 0.086, 0.096)], 0.014);
        out_d = out_d.min(smin(brim, crown, 0.014));
    }
    if spec.helmet.is_some() {
        let dome = sd_ellipsoid(pl, Vec3::new(0.0, head_y + 0.028, 0.010), Vec3::new(0.092, 0.102, 0.110));
        let guard = sd_capsule(pl, Vec3::new(-0.062, head_y - 0.030, 0.052), Vec3::new(0.062, head_y - 0.030, 0.052), 0.038);
        out_d = smin(out_d, smin(dome, guard, 0.020), 0.008);
    }

    (out_d * k, REG_SKIN)
}

/// Evaluates crisp, blotch-free material region at a smoothed surface vertex.
fn classify_surface_region(p: Vec3, spec: &HumanoidSpec) -> u8 {
    let k = spec.height / 1.75;
    let b = spec.build.clamp(0.0, 1.0);
    let fem = if spec.female { 1.0f32 } else { 0.0f32 };
    let ly = (p.y + 0.90) / k - 0.90;
    let lx = p.x / k;
    let lz = p.z / k;
    let w_chest = 0.162 + b * 0.028 - fem * 0.014;
    let w_hip = 0.146 + b * 0.028 + fem * 0.020;
    let head_y = 0.758;

    if spec.helmet.is_some() && ly > 0.695 && !(lz < -0.022 && ly < 0.760) {
        return REG_HELMET;
    }
    if spec.hat.is_some() && ly > 0.785 {
        return REG_HAT;
    }
    if spec.helmet.is_none() && spec.hair != HairStyle::Bald {
        let on_top = ly > head_y + 0.048 || (ly > head_y + 0.026 && lz > -0.018);
        let on_back_short = spec.hair == HairStyle::Short && ly > 0.695 && lz > 0.022;
        let on_back_long = spec.hair == HairStyle::Long && ly > 0.49 && lz > 0.032;
        if on_top || on_back_short || on_back_long {
            return REG_HAIR;
        }
    }
    // Delicate face features.
    if ly > 0.678 && ly < 0.696 && lz < -0.075 && lx.abs() < 0.022 {
        return REG_LIPS;
    }
    if ly > 0.767 && ly < 0.777 && lz < -0.070 && lx.abs() > 0.016 && lx.abs() < 0.045 {
        return REG_BROW;
    }
    if ly < -0.880 {
        return REG_SOLE;
    }
    if ly < -0.785 {
        return REG_SHOES;
    }
    if spec.armour.is_some() {
        let on_cuirass = ly > 0.18 && ly < 0.56 && lx.abs() < w_chest + 0.035;
        let on_pauldron = ly > 0.51 && ly < 0.65 && lx.abs() > w_chest - 0.015 && lx.abs() < w_chest + 0.115;
        let on_greave = ly > -0.775 && ly < -0.45 && lz < 0.03;
        if on_cuirass || on_pauldron || on_greave {
            return REG_ARMOUR;
        }
    }
    if spec.skirt.is_some() && ly > -0.365 && ly < 0.175 && lx.abs() < w_hip + 0.14 {
        return REG_SKIRT;
    }
    if spec.coat.is_some() && ly > -0.205 && ly < 0.618 && (lx.abs() < w_chest + 0.09 || (ly > 0.44 && lx.abs() < 0.65)) {
        return REG_COAT;
    }
    if spec.shirt.is_some() {
        let torso_shirt = ly > 0.105 && ly < 0.610 && lx.abs() < w_chest + 0.075;
        let neck_hole = lx.abs() < 0.072 && lz < 0.03 && ly > 0.585;
        let sleeve = ly > 0.44 && ly < 0.65 && lx.abs() >= 0.12 && lx.abs() < 0.625;
        if (torso_shirt && !neck_hole) || sleeve {
            return REG_SHIRT;
        }
    }
    if spec.trousers.is_some() && ly > -0.785 && ly < 0.125 && lx.abs() < w_hip + 0.095 {
        return REG_TROUSERS;
    }
    REG_SKIN
}

/// Builds a complete watertight, smooth-shaded, skinned `HumanoidSpec` mesh at LOD `0`, `1`, or `2`.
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
            SdfGrid::adaptive_axis(-0.84 * k, 0.84 * k, base_step * 1.12, &[(-0.13 * k, 0.13 * k, 0.018 * k)]),
            SdfGrid::adaptive_axis(
                y0 - 0.04 * k,
                y0 + 1.88 * k,
                base_step,
                &[(y0 + 1.52 * k, y0 + 1.82 * k, 0.017 * k), (y0 - 0.02 * k, y0 + 0.15 * k, 0.024 * k)],
            ),
            SdfGrid::adaptive_axis(-0.24 * k, 0.24 * k, base_step * 0.92, &[(-0.14 * k, 0.12 * k, 0.018 * k)]),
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
    taubin_smooth(&mut mesh, if lod == 0 { 3 } else { 1 }, 0.45, -0.47);
    // Smooth area-weighted mesh normals match actual triangle curvature with zero contour moiré.
    mesh.recompute_normals();

    let nv = mesh.positions.len();
    let mut region_tags = Vec::with_capacity(nv);
    let mut ao = Vec::with_capacity(nv);
    let mut colors = Vec::with_capacity(nv);
    for i in 0..nv {
        let p = mesh.positions[i];
        let tag = classify_surface_region(p, spec);
        let n = apply_surface_detail_normal(p, mesh.normals[i], k, tag);
        mesh.normals[i] = n;
        let d1 = sdf_fn(p + n * (0.040 * k));
        let occ = (d1 / (0.040 * k)).clamp(0.76, 1.0);
        let c = region_color(spec, tag);
        colors.push(Vec4::new(c.x * occ, c.y * occ, c.z * occ, 1.0));
        region_tags.push(tag);
        ao.push(occ);
    }
    // 1-pass anti-aliased edge smoothing on clothing/skin/hair borders removes sawtooth jaggies.
    {
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for t in 0..(mesh.indices.len() / 3) {
            let tri = [mesh.indices[t * 3] as usize, mesh.indices[t * 3 + 1] as usize, mesh.indices[t * 3 + 2] as usize];
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                adj[a].push(b);
                adj[b].push(a);
            }
        }
        let orig = colors.clone();
        for i in 0..nv {
            if matches!(region_tags[i], REG_LIPS | REG_BROW | REG_SOLE) || adj[i].is_empty() {
                continue;
            }
            let mut avg = Vec4::ZERO;
            for &j in &adj[i] { avg += orig[j]; }
            avg = avg * (1.0 / adj[i].len() as f32);
            colors[i] = orig[i] * 0.55 + avg * 0.45;
        }
    }
    mesh.apply_box_uvs(0.45);
    mesh.recompute_tangents();

    let to_w = |lx: f32, ly: f32, lz: f32| Vec3::new(lx * k, y0 + (ly + 0.90) * k, lz * k);
    let segs = [
        BoneSeg { bone: B_PELVIS, a: to_w(0.0, 0.02, 0.0), b: to_w(0.0, 0.16, 0.0), scale: 1.05 * k },
        BoneSeg { bone: B_TORSO, a: to_w(0.0, 0.22, 0.0), b: to_w(0.0, 0.58, 0.0), scale: 1.25 * k },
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
    compute_bone_weights(&mesh.positions, &segs, 2.5, &mut joints, &mut weights);

    let mut locked = vec![false; nv];
    for i in 0..nv {
        let p = mesh.positions[i];
        let ly = (p.y - y0) / k - 0.90;
        let lz = p.z / k;
        let lx = p.x / k;
        if region_tags[i] == REG_SHOES || region_tags[i] == REG_SOLE {
            joints[i] = [if lx < 0.0 { B_FOOT_L } else { B_FOOT_R }, 0, 0, 0];
            weights[i] = Vec4::new(1.0, 0.0, 0.0, 0.0);
            locked[i] = true;
        } else if (region_tags[i] == REG_SKIN || region_tags[i] == REG_LIPS)
            && ly > 0.625 && ly < 0.684 && lz < -0.042 && lx.abs() < 0.040
        {
            let jaw_w = ((0.684 - ly) / 0.04).clamp(0.0, 0.80);
            joints[i] = [B_JAW, B_HEAD, 0, 0];
            weights[i] = Vec4::new(jaw_w, 1.0 - jaw_w, 0.0, 0.0);
            locked[i] = true;
        }
    }
    smooth_weights_surface(&mesh.indices, &mut joints, &mut weights, &locked, HUMANOID_BONE_COUNT as usize, 4, 0.50);

    let mut body = SkinnedBody {
        mesh,
        colors,
        joints,
        weights,
        bone_count: HUMANOID_BONE_COUNT,
        region_tags,
        ao,
    };
    append_eyes_and_lids(&mut body, k, spec, lod);
    append_hands(&mut body, k, spec, lod, 0.720, y0 + (0.556 + 0.90) * k);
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
    let _ = (cos(0.0), sin(0.0));
    mesh
}
