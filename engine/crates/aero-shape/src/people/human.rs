//! Anatomical humanoid SDF driven by published `BodyMeasures` tables in a 35-degree A-pose.
use crate::mesh::ShapeMesh;
use crate::people::anatomy::{anchors_for, measures_for, y_at, BodyAnchors, BodyMeasures, SOLE_Y};
use crate::people::clothes::append_clothes_and_armour;
use crate::people::hair_cards::append_hair_and_beard;
use crate::people::head_mesh::append_parametric_head;
use crate::people::human_details::*;
use crate::people::sdf::{
    assign_sdf_normals, polygonize_mt, project_to_sdf, sd_capsule, sd_ellipsoid, sd_round_cone,
    sd_vertical_loft, smin, taubin_smooth, SdfGrid,
};
use crate::people::skin::{compute_bone_weights, smooth_weights_surface, BoneSeg, SkinnedBody};
use crate::people::spec::HumanoidSpec;
use crate::people::tex_head::head_uv;
use crate::people::worn::append_hanging;
use aero_math::{Vec2, Vec3, Vec4};

/// Evaluates the bare torso SDF (pelvis, waist, ribcage, trapezius, clavicles, pecs/bust, glutes).
#[inline]
pub fn eval_torso_sdf(p: Vec3, m: &BodyMeasures, a: &BodyAnchors) -> f32 {
    let age = m.age;
    let belly_z = -m.fat.max(0.0) * 0.026 - age * 0.014;
    let glute_z = m.hip_d * 0.14;
    let crotch_y = y_at(m.h_crotch);
    let hip_y = y_at(m.h_hip);
    let waist_y = y_at(m.h_waist);
    let chest_y = y_at(m.h_chest);
    let sh_y = y_at(m.h_shoulder);
    let nb_y = y_at(m.h_neck_base);

    // Natural human spine S-curve (lumbar hollow at waist, subtle thoracic roundness at upper back).
    // Taper upper ring cleanly so shoulders slope gracefully from neck to rounded deltoids (no flat shelf!).
    let stations = [
        (crotch_y, 0.008, (m.hip_w * 0.36 - 0.001).max(0.02), (m.hip_d * 0.38 - 0.001).max(0.02)),
        (hip_y, 0.014, m.hip_w * 0.49 - 0.001, m.hip_d * 0.47 - 0.001),
        (waist_y, -0.006 + belly_z * 0.65, m.waist_w * 0.50 - 0.001, m.waist_d * 0.50 - 0.001),
        (chest_y, 0.006, m.chest_w * 0.50 - 0.001, m.chest_d * 0.49 - 0.001),
        (sh_y + m.head_h * 0.01, 0.012, m.chest_w * 0.40 - 0.001, m.chest_d * 0.38 - 0.001),
        (nb_y - m.head_h * 0.04, 0.008, m.neck_w * 0.48, m.neck_d * 0.47),
    ];
    let mut d = sd_vertical_loft(p, &stations, 0.001);

    // Smooth anatomical trapezius slope from neck sides down to glenohumeral shoulder joint.
    let trap_r0 = m.neck_w * 0.26;
    let trap_r1 = m.upper_arm_w * 0.28;
    let d_trap_l = sd_round_cone(
        p,
        Vec3::new(-m.neck_w * 0.28, nb_y - m.head_h * 0.01, 0.012),
        a.shoulder_l + Vec3::new(0.0, -m.upper_arm_w * 0.14, 0.004),
        trap_r0,
        trap_r1,
    );
    let d_trap_r = sd_round_cone(
        p,
        Vec3::new(m.neck_w * 0.28, nb_y - m.head_h * 0.01, 0.012),
        a.shoulder_r + Vec3::new(0.0, -m.upper_arm_w * 0.14, 0.004),
        trap_r0,
        trap_r1,
    );
    d = smin(d, d_trap_l.min(d_trap_r), 0.022);

    // The breast muscle in front and the back muscle behind go from the ribs to the arm: without them the collarbones
    // stand out over the chest as a ledge, and the arm has a groove beside it.
    let mid_y = chest_y + (sh_y - chest_y) * 0.60;
    let sling = |sx: f32, shoulder: Vec3, z: f32| {
        sd_round_cone(
            p,
            Vec3::new(sx * m.chest_w * 0.20, mid_y, z * m.chest_d),
            shoulder + Vec3::new(-sx * m.upper_arm_w * 0.10, -m.upper_arm_w * 0.32, z * m.chest_d * 0.35),
            m.chest_d * 0.30,
            m.upper_arm_w * 0.36,
        )
    };
    for z in [-0.15, 0.14] {
        d = smin(d, sling(-1.0, a.shoulder_l, z).min(sling(1.0, a.shoulder_r, z)), 0.022);
    }

    // Subtle anatomical collarbones (no puffy shelf under garments).
    let clav_vis = 0.0042 + (1.0 - m.fat.max(0.0)) * 0.0012;
    let sh_span = m.shoulder_joint_w * 0.39;
    let clav_y = sh_y + m.head_h * 0.12;
    let d_clav_l = sd_capsule(
        p,
        Vec3::new(-0.022, clav_y - 0.002, -m.chest_d * 0.24),
        Vec3::new(-sh_span, clav_y + 0.004, -m.chest_d * 0.13),
        clav_vis,
    );
    let d_clav_r = sd_capsule(
        p,
        Vec3::new(0.022, clav_y - 0.002, -m.chest_d * 0.24),
        Vec3::new(sh_span, clav_y + 0.004, -m.chest_d * 0.13),
        clav_vis,
    );
    d = smin(d, d_clav_l.min(d_clav_r), 0.008);

    // Sex-specific chest: well-proportioned subtle pec planes on muscular men (NEVER thin pancake
    // ellipsoids + large smin which inflate into horizontal surfboards!), soft natural bust on women.
    if m.bust_proj > 0.002 {
        let bx = m.chest_w * 0.25;
        let by = chest_y - m.head_h * 0.04;
        let bz = -m.chest_d * 0.34 - m.bust_proj * 0.14;
        let br = Vec3::new(m.chest_w * 0.25, m.head_h * 0.28, m.bust_proj * 0.96 + 0.030);
        let d_bl = sd_ellipsoid(p, Vec3::new(-bx, by, bz), br);
        let d_br = sd_ellipsoid(p, Vec3::new(bx, by, bz), br);
        d = smin(d, smin(d_bl, d_br, 0.030), 0.038);
    } else if !m.is_child && m.muscle > 0.25 {
        // Properly proportioned recessed chest planes (r.z = 0.032 avoids thin-ellipsoid smin blowup!).
        let px = m.chest_w * 0.21;
        let py = chest_y + m.head_h * 0.02;
        let pz = -m.chest_d * 0.34 - m.muscle * 0.007;
        let pr = Vec3::new(m.chest_w * 0.22, m.head_h * 0.18, 0.034);
        let d_pl = sd_ellipsoid(p, Vec3::new(-px, py, pz), pr);
        let d_pr = sd_ellipsoid(p, Vec3::new(px, py, pz), pr);
        d = smin(d, smin(d_pl, d_pr, 0.018), 0.020);
    }

    // Glutes projecting naturally behind the pelvis (above thigh crease).
    let gx = m.hip_w * 0.22;
    let gy = hip_y - m.head_h * 0.02;
    let gr = Vec3::new(m.hip_w * 0.25, m.head_h * 0.27, m.hip_d * 0.26);
    let d_gl = sd_ellipsoid(p, Vec3::new(-gx, gy, glute_z + m.hip_d * 0.15), gr);
    let d_gr = sd_ellipsoid(p, Vec3::new(gx, gy, glute_z + m.hip_d * 0.15), gr);
    d = smin(d, smin(d_gl, d_gr, 0.020), 0.024);

    d
}

/// How much of a neck's skin, and of a collar around it, follows the chest, the neck and the head at a height.
pub(crate) fn neck_shares(y: f32, m: &BodyMeasures) -> [f32; 3] {
    let below = (y_at(m.h_chin) - y) / m.head_h;
    let up = crate::people::clothes::smooth01((0.40 - below) / 0.24);
    let head = crate::people::clothes::smooth01((0.17 - below) / 0.17);
    [1.0 - up, up * (1.0 - head), up * head]
}

/// Evaluates the graceful visible neck (`1/3 head` tall) cleanly bridging torso and skull base.
#[inline]
pub fn eval_neck_sdf(p: Vec3, m: &BodyMeasures) -> f32 {
    let nb_y = y_at(m.h_neck_base - m.head_h * 0.08);
    let nt_y = y_at(m.h_chin + m.head_h * 0.22);
    let stations = [
        (nb_y, 0.008, m.neck_w * 0.50 - 0.001, m.neck_d * 0.50 - 0.001),
        (nt_y, 0.004, m.neck_w * 0.48 - 0.001, m.neck_d * 0.48 - 0.001),
    ];
    sd_vertical_loft(p, &stations, 0.001)
}

/// Evaluates one arm (deltoid, upper arm, elbow + olecranon, forearm, wrist) in 35-deg A-pose.
/// If `stop_at_t < 1.0`, truncates the forearm smoothly (used for shirt/coat sleeves).
#[inline]
pub fn eval_arm_sdf(p: Vec3, sx: f32, m: &BodyMeasures, a: &BodyAnchors, stop_at_t: f32) -> f32 {
    let (sh, el, wr) = if sx < 0.0 {
        (a.shoulder_l, a.elbow_l, a.wrist_l)
    } else {
        (a.shoulder_r, a.elbow_r, a.wrist_r)
    };
    let r_delt = 0.5 * (m.upper_arm_w + m.upper_arm_d) * 0.51;
    let r_u = 0.5 * (m.upper_arm_w + m.upper_arm_d) * 0.48;
    let r_el = 0.5 * (m.elbow_w + m.elbow_d) * 0.48;
    let r_f_hi = 0.5 * (m.forearm_w + m.forearm_d) * 0.49;
    let r_wr = 0.5 * (m.wrist_w + m.wrist_d) * 0.48;

    let d_delt = sd_ellipsoid(
        p,
        sh + Vec3::new(0.0, -r_delt * 0.36, 0.0),
        Vec3::new(r_delt * 0.90, r_delt * 0.92, r_delt * 0.90),
    );
    let d_u = sd_round_cone(p, sh, el, r_u, r_el);
    let d_olec = sd_ellipsoid(p, el + Vec3::new(0.0, 0.0, r_el * 0.36), Vec3::splat(r_el * 0.56));
    let f_end = el + (wr - el) * stop_at_t.clamp(0.05, 1.0);
    let f_r_end = r_f_hi + (r_wr - r_f_hi) * stop_at_t.clamp(0.05, 1.0);
    let d_f = sd_round_cone(p, el, f_end, r_f_hi, f_r_end);
    let mut d = smin(d_delt, d_u, 0.026);
    d = smin(d, d_olec, 0.012);
    d = smin(d, d_f, 0.018);
    d
}

/// Evaluates one leg (quad, knee + patella, asymmetrical calf, slim ankle) straight to ankle.
#[inline]
pub fn eval_leg_sdf(p: Vec3, sx: f32, m: &BodyMeasures, a: &BodyAnchors) -> f32 {
    let (hip, knee, ankle) = if sx < 0.0 {
        (a.hip_l, a.knee_l, a.ankle_l)
    } else {
        (a.hip_r, a.knee_r, a.ankle_r)
    };
    let crotch_y = y_at(m.h_crotch);
    let calf_y = y_at(m.h_calf);
    let stations = [
        (y_at(m.h_ankle * 0.35), 0.004, m.ankle_w * 0.50, m.ankle_d * 0.50),
        (ankle.y, 0.004, m.ankle_w * 0.50 - 0.001, m.ankle_d * 0.50 - 0.001),
        (calf_y, 0.016, m.calf_w * 0.50 - 0.001, m.calf_d * 0.50 - 0.001),
        (knee.y, -0.006, m.knee_w * 0.50 - 0.001, m.knee_d * 0.50 - 0.001),
        (crotch_y - m.head_h * 0.28, 0.002, m.thigh_w * 0.50 - 0.001, m.thigh_d * 0.50 - 0.001),
        (hip.y + m.head_h * 0.04, 0.006, m.thigh_w * 0.44 - 0.001, m.thigh_d * 0.45 - 0.001),
    ];
    let q = p - Vec3::new(sx * m.hip_joint_x, 0.0, 0.0);
    let mut d = sd_vertical_loft(q, &stations, 0.001);
    // Subtle patella / kneecap contour facing forward (-Z).
    let d_pat = sd_ellipsoid(
        p,
        knee + Vec3::new(0.0, 0.008, -m.knee_d * 0.34),
        Vec3::new(m.knee_w * 0.26, m.knee_w * 0.26, m.knee_d * 0.14),
    );
    d = smin(d, d_pat, 0.010);
    d
}

/// Evaluates sleek shoes/feet with sloped instep resting strictly flat at `y = SOLE_Y` (`-0.90`).
#[inline]
pub fn eval_shoes_sdf(p: Vec3, m: &BodyMeasures, _a: &BodyAnchors) -> f32 {
    let mut best = 1e4f32;
    let ankle_top = y_at(m.h_ankle * 1.02);
    let heel_r = m.foot_w * 0.36;
    let toe_r = m.foot_w * 0.38;
    for sx in [-1.0f32, 1.0f32] {
        let hx = sx * m.hip_joint_x;
        let heel = Vec3::new(hx, SOLE_Y + heel_r * 0.90, 0.020);
        let mid = Vec3::new(hx, SOLE_Y + heel_r * 0.72, -m.foot_len * 0.28);
        let toe = Vec3::new(hx, SOLE_Y + toe_r * 0.42, 0.020 - m.foot_len * 0.84);
        let raw = smin(
            sd_round_cone(p, heel, mid, heel_r, heel_r * 0.96),
            sd_round_cone(p, mid, toe, heel_r * 0.94, toe_r * 0.68),
            0.016,
        );
        let cut_sole = raw.max(SOLE_Y - p.y).max(p.y - ankle_top);
        best = best.min(cut_sole);
    }
    best
}

/// Evaluates the full bare anatomical humanoid SDF (used for silhouettes & measurement tests).
pub fn eval_humanoid_sdf_with_head(p: Vec3, spec: &HumanoidSpec, include_head: bool) -> (f32, u8) {
    let m = measures_for(spec);
    let a = anchors_for(&m);
    let mut d = eval_torso_sdf(p, &m, &a);
    d = smin(d, eval_neck_sdf(p, &m), 0.020);
    d = smin(d, eval_arm_sdf(p, -1.0, &m, &a, 1.0), 0.028);
    d = smin(d, eval_arm_sdf(p, 1.0, &m, &a, 1.0), 0.028);
    d = smin(d, eval_leg_sdf(p, -1.0, &m, &a), 0.024);
    d = smin(d, eval_leg_sdf(p, 1.0, &m, &a), 0.024);
    let d_shoes = eval_shoes_sdf(p, &m, &a);
    d = smin(d, d_shoes, 0.018);
    if include_head {
        let hc = Vec3::new(0.0, y_at(m.h_chin + m.head_h * 0.50), 0.008);
        let d_cranium = sd_ellipsoid(
            p,
            hc + Vec3::new(0.0, m.head_h * 0.08, 0.010),
            Vec3::new(m.head_w * 0.50, m.head_h * 0.42, m.head_d * 0.50),
        );
        let d_jaw = sd_ellipsoid(
            p,
            hc + Vec3::new(0.0, -m.head_h * 0.24, -m.head_d * 0.08),
            Vec3::new(
                m.head_w * (if spec.female { 0.34 } else { 0.38 }),
                m.head_h * 0.26,
                m.head_d * 0.36,
            ),
        );
        let d_head = smin(d_cranium, d_jaw, 0.026);
        d = smin(d, d_head, 0.016);
    }
    (d, REG_SKIN)
}

/// Evaluates the bare anatomical humanoid SDF (head is added as a high-res parametric mesh).
pub fn eval_humanoid_sdf(p: Vec3, spec: &HumanoidSpec) -> (f32, u8) {
    eval_humanoid_sdf_with_head(p, spec, false)
}

/// Builds a bare anatomical mesh with head included (for silhouette checks & ANSUR II slice tests).
pub fn build_humanoid_bare_mesh(spec: &HumanoidSpec, lod: u8) -> (ShapeMesh, BodyMeasures, BodyAnchors) {
    let m = measures_for(spec);
    let a = anchors_for(&m);
    let k = m.height / 1.75;
    let step = match lod {
        0 => 0.018 * k,
        1 => 0.026 * k,
        _ => 0.036 * k,
    };
    let reach_x = (a.wrist_r.x + 0.14 * k).max(0.45);
    let lo = Vec3::new(-reach_x, SOLE_Y - 0.04, -0.26 * k);
    let hi = Vec3::new(reach_x, SOLE_Y + m.height + 0.05, 0.26 * k);
    let grid = SdfGrid::uniform(lo, hi, step);
    let sdf_fn = |p: Vec3| eval_humanoid_sdf_with_head(p, spec, true).0;
    let mut mesh = polygonize_mt(&grid, sdf_fn);
    project_to_sdf(&mut mesh, sdf_fn, 0.0018 * k, 2);
    taubin_smooth(&mut mesh, 1, 0.40, -0.42);
    assign_sdf_normals(&mut mesh, sdf_fn, 0.003 * k);
    (mesh, m, a)
}

/// Builds a complete multi-material skinned `HumanoidSpec` with closed SDF garments, face & hair.
pub fn build_humanoid_body(spec: &HumanoidSpec, lod: u8) -> SkinnedBody {
    let m = measures_for(spec);
    let a = anchors_for(&m);
    let k = m.height / 1.75;
    let base_step = match lod {
        0 => 0.024 * k,
        1 => 0.034 * k,
        _ => 0.048 * k,
    };
    let reach_x = (a.wrist_r.x + 0.10 * k).max(0.48);
    let lo = Vec3::new(-reach_x, SOLE_Y - 0.04, -0.22 * k);
    let hi = Vec3::new(reach_x, y_at(m.h_chin + m.head_h * 0.28), 0.22 * k);
    let grid = if lod == 0 {
        SdfGrid {
            xs: SdfGrid::adaptive_axis(lo.x, hi.x, base_step, &[(-0.18 * k, 0.18 * k, 0.017 * k)]),
            ys: SdfGrid::adaptive_axis(lo.y, hi.y, base_step, &[(SOLE_Y, SOLE_Y + 0.14 * k, 0.020 * k)]),
            zs: SdfGrid::adaptive_axis(lo.z, hi.z, base_step * 0.92, &[(-0.14 * k, 0.12 * k, 0.018 * k)]),
        }
    } else {
        SdfGrid::uniform(lo, hi, base_step)
    };
    let sdf_fn = |p: Vec3| eval_humanoid_sdf(p, spec).0;

    let mut mesh = polygonize_mt(&grid, sdf_fn);
    project_to_sdf(&mut mesh, sdf_fn, 0.0018 * k, if lod == 0 { 2 } else { 1 });
    taubin_smooth(&mut mesh, if lod == 0 { 2 } else { 1 }, 0.42, -0.44);
    assign_sdf_normals(&mut mesh, sdf_fn, 0.003 * k);

    let core_nv = mesh.positions.len();
    let core_nt = mesh.indices.len() / 3;
    let mut region_tags = Vec::with_capacity(core_nv);
    let mut ao = Vec::with_capacity(core_nv);
    let mut colors = Vec::with_capacity(core_nv);
    mesh.uvs = Vec::with_capacity(core_nv);
    let shoe_top = y_at(m.h_ankle + m.head_h * 0.04);

    for i in 0..core_nv {
        let p = mesh.positions[i];
        let n = mesh.normals[i];
        let d1 = sdf_fn(p + n * (0.032 * k));
        let occ = (d1 / (0.032 * k)).clamp(0.82, 1.0);
        let tag = if p.y < SOLE_Y + 0.018 {
            REG_SOLE
        } else if p.y < shoe_top {
            REG_SHOES
        } else {
            REG_SKIN
        };
        let (u, v) = if p.y > y_at(m.h_neck_base) {
            head_uv(p.x / k, (p.y - SOLE_Y) / k - 0.90, p.z / k)
        } else {
            ((aero_math::atan2(p.x, -p.z) / aero_math::TAU + 0.5) * 2.0, (p.y - SOLE_Y) * 1.4)
        };
        mesh.uvs.push(Vec2::new(u, v));
        let c = region_color(spec, tag);
        colors.push(Vec4::new(c.x * occ, c.y * occ, c.z * occ, 1.0));
        region_tags.push(tag);
        ao.push(occ);
    }
    mesh.recompute_tangents();

    // Cull bare skin triangles strictly covered by clothes so nothing ever pokes through.
    let mut kept_indices = Vec::with_capacity(mesh.indices.len());
    let mut part_ids = Vec::with_capacity(core_nt);
    let has_top = spec.shirt.is_some() || spec.coat.is_some();
    let has_tr = spec.trousers.is_some();
    let cull_top_lo = y_at(m.h_waist - 0.06);
    let cull_top_hi = y_at(m.h_neck_base - 0.01);
    let wrist_dist_cull = (m.upper_arm_len + m.forearm_len * 0.80).max(0.2);

    for t in 0..core_nt {
        let [ia, ib, ic] = [mesh.indices[t * 3], mesh.indices[t * 3 + 1], mesh.indices[t * 3 + 2]];
        let c = (mesh.positions[ia as usize] + mesh.positions[ib as usize] + mesh.positions[ic as usize]) * (1.0 / 3.0);
        let under_top = if has_top && c.y > cull_top_lo && c.y < cull_top_hi {
            let near_torso = c.x.abs() < m.chest_w * 0.56;
            let dl = (c - a.shoulder_l).length();
            let dr = (c - a.shoulder_r).length();
            near_torso || dl < wrist_dist_cull || dr < wrist_dist_cull
        } else {
            false
        };
        let under_tr = has_tr && c.y > y_at(m.h_ankle + 0.04) && c.y < y_at(m.h_hip - 0.01) && c.x.abs() < m.hip_w * 0.65;
        if under_top || under_tr {
            continue;
        }
        let mid = if c.y < shoe_top { PMAT_LEATHER as u32 } else { PMAT_SKIN as u32 };
        kept_indices.push(ia);
        kept_indices.push(ib);
        kept_indices.push(ic);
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

    // Append clothes: ONE closed smooth SDF surface per garment.
    let _clothes_start = append_clothes_and_armour(&mut body, spec, &m, &a, lod);
    let clothes_end = body.mesh.positions.len();

    // Skin weights computed cleanly against exact `BodyAnchors` for this person's proportions.
    let segs = [
        BoneSeg { bone: B_PELVIS, a: a.pelvis - Vec3::Y * 0.06, b: a.pelvis + Vec3::Y * 0.06, scale: 0.95 * k },
        BoneSeg { bone: B_TORSO, a: a.torso, b: a.chest - Vec3::Y * 0.03, scale: 1.05 * k },
        BoneSeg { bone: B_CHEST, a: a.chest + Vec3::Y * 0.03, b: a.neck - Vec3::Y * 0.05, scale: 1.15 * k },
        BoneSeg { bone: B_NECK, a: a.neck, b: a.head, scale: 0.70 * k },
        BoneSeg { bone: B_HEAD, a: a.head + Vec3::Y * 0.02, b: Vec3::new(0.0, y_at(m.h_crown), 0.0), scale: 0.90 * k },
        BoneSeg { bone: B_COLLAR_L, a: a.collar_l + (a.shoulder_l - a.collar_l) * 0.28, b: a.collar_l + (a.shoulder_l - a.collar_l) * 0.88, scale: 0.72 * k },
        BoneSeg { bone: B_COLLAR_R, a: a.collar_r + (a.shoulder_r - a.collar_r) * 0.28, b: a.collar_r + (a.shoulder_r - a.collar_r) * 0.88, scale: 0.72 * k },
        BoneSeg { bone: B_UPPER_ARM_L, a: a.shoulder_l, b: a.elbow_l, scale: 0.66 * k },
        BoneSeg { bone: B_FOREARM_L, a: a.elbow_l, b: a.wrist_l, scale: 0.66 * k },
        BoneSeg { bone: B_UPPER_ARM_R, a: a.shoulder_r, b: a.elbow_r, scale: 0.66 * k },
        BoneSeg { bone: B_FOREARM_R, a: a.elbow_r, b: a.wrist_r, scale: 0.66 * k },
        BoneSeg { bone: B_THIGH_L, a: a.hip_l, b: a.knee_l, scale: 0.85 * k },
        BoneSeg { bone: B_SHIN_L, a: a.knee_l, b: a.ankle_l, scale: 0.80 * k },
        BoneSeg { bone: B_THIGH_R, a: a.hip_r, b: a.knee_r, scale: 0.85 * k },
        BoneSeg { bone: B_SHIN_R, a: a.knee_r, b: a.ankle_r, scale: 0.80 * k },
        BoneSeg { bone: B_FOOT_L, a: a.ankle_l + Vec3::Z * 0.02, b: a.ankle_l + Vec3::new(0.0, -0.04, -m.foot_len * 0.7), scale: 0.78 * k },
        BoneSeg { bone: B_FOOT_R, a: a.ankle_r + Vec3::Z * 0.02, b: a.ankle_r + Vec3::new(0.0, -0.04, -m.foot_len * 0.7), scale: 0.78 * k },
    ];
    let mut core_j = Vec::new();
    let mut core_w = Vec::new();
    compute_bone_weights(&body.mesh.positions[..clothes_end], &segs, 3.0, &mut core_j, &mut core_w);
    body.joints[..clothes_end].copy_from_slice(&core_j);
    body.weights[..clothes_end].copy_from_slice(&core_w);

    let mut locked = vec![false; clothes_end];
    let waist_y = y_at(m.h_waist);
    let hip_y = y_at(m.h_hip);
    for i in 0..clothes_end {
        let p = body.mesh.positions[i];
        let tag = body.region_tags[i];
        if tag == REG_SHOES || tag == REG_SOLE {
            // The shoe bends at the ball of the foot.
            let (foot, toe, ball) = if p.x < 0.0 { (B_FOOT_L, B_TOE_L, a.ball_l) } else { (B_FOOT_R, B_TOE_R, a.ball_r) };
            let bend = ((ball.z - p.z) / (0.05 * k) + 0.5).clamp(0.0, 1.0);
            body.joints[i] = [foot, toe, 0, 0];
            body.weights[i] = Vec4::new(1.0 - bend, bend, 0.0, 0.0);
            locked[i] = true;
        } else if tag == REG_HELMET || tag == REG_HAT {
            body.joints[i] = [B_HEAD, 0, 0, 0];
            body.weights[i] = Vec4::new(1.0, 0.0, 0.0, 0.0);
            locked[i] = true;
        } else if tag == REG_BELT {
            // Lock belt strictly to pelvis/torso (never arms hanging beside waist!).
            let wt = ((p.y - hip_y) / (waist_y - hip_y).max(0.05)).clamp(0.0, 0.35);
            body.joints[i] = [B_PELVIS, B_TORSO, 0, 0];
            body.weights[i] = Vec4::new(1.0 - wt, wt, 0.0, 0.0);
            locked[i] = true;
        } else if p.y > y_at(m.h_neck_base - m.head_h * 0.16) && p.x.abs() < m.neck_w * 0.85 && p.z.abs() < m.neck_d * 1.1 {
            // Here a neck turns inside a collar: both follow the same bones by height alone, so that neither goes through
            // the other.
            let [chest, neck, head] = neck_shares(p.y, &m);
            body.joints[i] = [B_CHEST, B_NECK, B_HEAD, 0];
            body.weights[i] = Vec4::new(chest, neck, head, 0.0);
            locked[i] = true;
        } else if matches!(tag, REG_SHIRT | REG_COAT | REG_TROUSERS | REG_ARMOUR | REG_SKIN)
            && p.y > y_at(m.h_ankle + 0.08)
            && p.y < y_at(m.h_shoulder - 0.02 * k)
            && p.x.abs() < m.chest_w * 0.50
        {
            // Keep torso, chest & lower garments clear of arm bones while letting outer shoulder
            // deltoid blend smoothly between `B_COLLAR` and `B_UPPER_ARM` (no rigid shelf!).
            let mut sum_ok = 0.0f32;
            let j_arr = body.joints[i];
            let w_arr = [body.weights[i].x, body.weights[i].y, body.weights[i].z, body.weights[i].w];
            let mut nj = [0u16; 4];
            let mut nw = [0.0f32; 4];
            for k_idx in 0..4 {
                let b = j_arr[k_idx];
                if !matches!(b, B_UPPER_ARM_L | B_FOREARM_L | B_UPPER_ARM_R | B_FOREARM_R) {
                    nj[k_idx] = b;
                    nw[k_idx] = w_arr[k_idx];
                    sum_ok += nw[k_idx];
                }
            }
            if sum_ok > 1e-4 {
                let inv = 1.0 / sum_ok;
                body.joints[i] = nj;
                body.weights[i] = Vec4::new(nw[0] * inv, nw[1] * inv, nw[2] * inv, nw[3] * inv);
            } else {
                let fb = if p.y > waist_y { B_TORSO } else { B_PELVIS };
                body.joints[i] = [fb, 0, 0, 0];
                body.weights[i] = Vec4::new(1.0, 0.0, 0.0, 0.0);
            }
            locked[i] = true;
        }
    }
    smooth_weights_surface(&body.mesh.indices, &mut body.joints[..clothes_end], &mut body.weights[..clothes_end], &locked, HUMANOID_BONE_COUNT as usize, 5, 0.52);

    // Parametric face, smooth rounded 3D ears, exact-proportion eyes/eyelids, oriented A-pose hands, and closed hair volume.
    append_parametric_head(&mut body, spec, &m, lod);
    crate::people::head_mesh::append_ears(&mut body, spec, &m, lod);
    append_eyes_and_lids(&mut body, spec, &m, lod);
    append_hands_apose(&mut body, spec, &m, &a, lod);
    let hanging = append_hanging(&mut body, spec, &m, &a, lod);
    append_hair_and_beard(&mut body, spec, &m, &hanging, lod);
    body.bone_count = HUMANOID_BONE_COUNT + hanging.rest.len() as u16;
    body
}

/// Evaluates just the watertight core SDF mesh (for topology checks like `is_closed_manifold()`).
pub fn build_humanoid_core_mesh(spec: &HumanoidSpec, lod: u8) -> ShapeMesh {
    let m = measures_for(spec);
    let a = anchors_for(&m);
    let k = m.height / 1.75;
    let step = match lod {
        0 => 0.025 * k,
        1 => 0.030 * k,
        _ => 0.034 * k,
    };
    let reach_x = (a.wrist_r.x + 0.12 * k).max(0.45);
    let grid = SdfGrid::uniform(
        Vec3::new(-reach_x, SOLE_Y - 0.04, -0.24 * k),
        Vec3::new(reach_x, y_at(m.h_chin + m.head_h * 0.30), 0.24 * k),
        step,
    );
    let sdf_fn = |p: Vec3| eval_humanoid_sdf(p, spec).0;
    polygonize_mt(&grid, sdf_fn)
}
