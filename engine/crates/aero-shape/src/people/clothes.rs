//! Closed single-surface SDF garments: one smooth distance field per garment, meshed once,
//! with SDF-gradient normals (zero flaps, zero armpit holes, zero facets).
use crate::mesh::ShapeMesh;
use crate::people::anatomy::{y_at, BodyAnchors, BodyMeasures};
use crate::people::human::{eval_arm_sdf, eval_leg_sdf, eval_torso_sdf};
use crate::people::human_details::*;
use crate::people::sdf::{
    assign_sdf_normals, polygonize_mt, project_to_sdf, sd_capsule, sd_ellipse_cylinder,
    sd_ellipsoid, sd_round_box, sd_round_cone, smax, smin, taubin_smooth, SdfGrid,
};
use crate::people::skin::SkinnedBody;
use crate::people::spec::HumanoidSpec;
use aero_math::{atan2, cos, sin, Vec2, Vec3, Vec4, PI, TAU};

#[inline]
fn smooth01(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

/// Meshes one closed garment SDF and appends it to `body` with smooth SDF normals and UVs.
#[allow(clippy::too_many_arguments)]
fn append_sdf_garment(
    body: &mut SkinnedBody,
    lo: Vec3,
    hi: Vec3,
    step: f32,
    sdf_fn: impl Fn(Vec3) -> f32,
    uv_fn: impl Fn(Vec3) -> Vec2,
    part_id: u32,
    tag: u8,
    color: Vec3,
    lod: u8,
) -> usize {
    let grid = SdfGrid::uniform(lo, hi, step);
    let mut mesh = polygonize_mt(&grid, &sdf_fn);
    if mesh.positions.is_empty() {
        return body.mesh.positions.len();
    }
    project_to_sdf(&mut mesh, &sdf_fn, step * 0.12, if lod == 0 { 2 } else { 1 });
    taubin_smooth(&mut mesh, if lod == 0 { 2 } else { 1 }, 0.36, -0.38);
    assign_sdf_normals(&mut mesh, &sdf_fn, (step * 0.16).max(0.002));

    let nv = mesh.positions.len();
    let nt = mesh.indices.len() / 3;
    mesh.uvs = Vec::with_capacity(nv);
    let mut ao = Vec::with_capacity(nv);
    for i in 0..nv {
        let p = mesh.positions[i];
        let n = mesh.normals[i];
        mesh.uvs.push(uv_fn(p));
        let d_out = sdf_fn(p + n * (step * 1.4));
        ao.push((d_out / (step * 1.4)).clamp(0.80, 1.0));
    }
    mesh.recompute_tangents();

    let start_v = body.mesh.positions.len();
    body.mesh.merge(&mesh);
    body.colors.extend(ao.iter().map(|&occ| Vec4::new(color.x * occ, color.y * occ, color.z * occ, 1.0)));
    body.joints.resize(start_v + nv, [0, 0, 0, 0]);
    body.weights.resize(start_v + nv, Vec4::new(1.0, 0.0, 0.0, 0.0));
    body.region_tags.resize(start_v + nv, tag);
    body.ao.extend(ao);
    body.part_ids.resize(body.part_ids.len() + nt, part_id);
    start_v
}

/// Seamless cloth UV mapping (cylindrical on torso, axial along 35-deg arms so weave never stretches).
fn garment_uv(p: Vec3, m: &BodyMeasures, a: &BodyAnchors) -> Vec2 {
    let sh_y = y_at(m.h_shoulder);
    let torso_half = m.chest_w * 0.50;
    if p.x.abs() > torso_half && p.y < sh_y + 0.06 {
        let (sh, wr) = if p.x < 0.0 { (a.shoulder_l, a.wrist_l) } else { (a.shoulder_r, a.wrist_r) };
        let axis = (wr - sh).normalize_or(-Vec3::Y);
        let rel = p - sh;
        let along = rel.dot(axis);
        let perp = rel - axis * along;
        let ang = atan2(perp.x, -perp.z);
        Vec2::new((ang / TAU + 0.5) * 1.4, along * 2.4)
    } else {
        Vec2::new((atan2(p.x, -p.z) / TAU + 0.5) * 2.4, (p.y + 0.90) * 1.8)
    }
}

/// Subtle anatomical cloth fold displacement near elbows, waist, and armpits.
#[inline]
fn cloth_fold_top(p: Vec3, m: &BodyMeasures, a: &BodyAnchors, amp: f32) -> f32 {
    let waist_y = y_at(m.h_waist);
    let waist_m = (-((p.y - waist_y) / 0.08).powi(2)).exp();
    let waist_f = sin((p.y - waist_y) * 90.0 + sin(p.x * 16.0) * 1.2) * waist_m * amp * 0.55;
    let dl = (p - a.elbow_l).length();
    let dr = (p - a.elbow_r).length();
    let el_m = (-(dl / 0.075).powi(2)).exp() + (-(dr / 0.075).powi(2)).exp();
    let el_f = sin((p.x.abs() + p.y) * 105.0) * el_m * amp * 0.45;
    waist_f + el_f
}

/// Evaluates the closed single-surface shirt/coat top SDF: torso + sleeves + collar joined smoothly.
#[allow(clippy::too_many_arguments)]
fn eval_top_garment_sdf(
    p: Vec3,
    m: &BodyMeasures,
    a: &BodyAnchors,
    ease_torso: f32,
    ease_arm: f32,
    flare_lo: f32,
    hem_y: f32,
    sleeve_t: f32,
    collar_h: f32,
    collar_thick: f32,
    fold_amp: f32,
    has_skirt: bool,
) -> f32 {
    let waist_y = y_at(m.h_waist);
    let nb_y = y_at(m.h_neck_base);
    let lo_t = smooth01((waist_y - p.y) / (waist_y - hem_y).max(0.08));
    // Cloth hangs slightly wider below the waist instead of hugging hips tightly.
    let drape = lo_t * flare_lo * if has_skirt { 0.45 } else { 1.0 };
    // Smooth waist ease so shirt/coat bridges natural waist curve slightly softly.
    let waist_ease = smooth01(1.0 - ((p.y - waist_y).abs() / 0.14).min(1.0)) * 0.004;
    // Trim torso hem BEFORE joining sleeves so tucked waist shirts keep FULL sleeves!
    let mut d_torso = eval_torso_sdf(p, m, a) - (ease_torso + drape + waist_ease);
    d_torso = smax(d_torso, hem_y - p.y, 0.007);
    let d_arm_l = eval_arm_sdf(p, -1.0, m, a, sleeve_t) - ease_arm;
    let d_arm_r = eval_arm_sdf(p, 1.0, m, a, sleeve_t) - ease_arm;
    let mut d = smin(d_torso, d_arm_l.min(d_arm_r), 0.024);

    // Subtle sculpted fold ripples.
    d += cloth_fold_top(p, m, a, fold_amp);

    // Raised smooth neck collar cleanly hugging the neck (zero front pinhole!).
    let c_rx = m.neck_w * 0.60 + collar_thick;
    let c_rz = m.neck_d * 0.62 + collar_thick;
    let d_collar = sd_ellipse_cylinder(p, nb_y - 0.026, nb_y + collar_h, 0.0, 0.008, c_rx, c_rz, 0.007);
    d = smin(d, d_collar, 0.020);

    // Clean bevelled trim at collar top and both sleeve cuffs (hem was already trimmed on torso).
    d = smax(d, p.y - (nb_y + collar_h + 0.004), 0.005);
    let d_neck_hole = sd_ellipse_cylinder(
        p,
        nb_y - 0.04,
        nb_y + collar_h + 0.06,
        0.0,
        0.008,
        m.neck_w * 0.50 + 0.003,
        m.neck_d * 0.50 + 0.003,
        0.004,
    );
    d = smax(d, -d_neck_hole, 0.004);

    // Trim sleeve cuffs cleanly perpendicular to the 35-deg forearm axes.
    for &(el, wr) in &[(a.elbow_l, a.wrist_l), (a.elbow_r, a.wrist_r)] {
        let dir = (wr - el).normalize_or(-Vec3::Y);
        let cuff_pt = el + (wr - el) * sleeve_t;
        let d_cut = (p - cuff_pt).dot(dir);
        d = smax(d, d_cut, 0.005);
    }
    d
}

/// Evaluates the closed single-surface trousers SDF joining waist/pelvis and both legs cleanly.
fn eval_trousers_sdf(p: Vec3, m: &BodyMeasures, a: &BodyAnchors, ease: f32) -> f32 {
    let waist_y = y_at(m.h_waist);
    let hip_y = y_at(m.h_hip);
    let ankle_y = y_at(m.h_ankle + 0.008);
    let knee_y = y_at(m.h_knee);

    let d_pelvis = eval_torso_sdf(p, m, a) - ease * 1.1;
    // Slight extra trouser fullness in calves/lower legs so cloth hangs straighter, not tights!
    let lower_t = smooth01((knee_y - p.y) / 0.25);
    let leg_ease = ease + lower_t * 0.004;
    let d_l = eval_leg_sdf(p, -1.0, m, a) - leg_ease;
    let d_r = eval_leg_sdf(p, 1.0, m, a) - leg_ease;
    let mut d = smin(d_pelvis, d_l.min(d_r), 0.022);

    // Subtle knee/hip cloth crease ripples.
    let kn_m = (-((p.y - knee_y) / 0.07).powi(2)).exp();
    d += sin((p.y - knee_y) * 95.0) * kn_m * 0.0018;

    // Trim cleanly at waistband (just below waist) and ankle cuffs.
    let top_y = (hip_y + waist_y) * 0.56;
    d = smax(d, p.y - top_y, 0.007);
    d = smax(d, ankle_y - p.y, 0.006);
    d
}

/// Appends a smooth solid pleated flared skirt mesh (closed top/bottom rims, welded normals, zero holes!).
fn append_pleated_skirt(body: &mut SkinnedBody, m: &BodyMeasures, color: Vec3, lod: u8) {
    let top_y = y_at(m.h_waist - 0.015);
    let bot_y = y_at(m.h_knee - m.head_h * 0.28);
    let rows = if lod == 0 { 10usize } else { 6 };
    let sides = if lod == 0 { 48usize } else { 28 };
    let base_v = body.mesh.positions.len() as u32;
    let mid = PMAT_SKIRT as u32;
    let mut normals = vec![Vec3::ZERO; (rows + 1) * (sides + 1)];
    let mut pos_g = Vec::with_capacity((rows + 1) * (sides + 1));

    for ri in 0..=rows {
        let t = ri as f32 / rows as f32;
        let y = top_y + (bot_y - top_y) * t;
        let rx = m.waist_w * 0.54 + t * (m.hip_w * 0.36 + 0.088);
        let rz = m.waist_d * 0.54 + t * (m.hip_d * 0.38 + 0.084);
        let pleat_amp = 0.012 * t * t.sqrt();
        for si in 0..=sides {
            let u = si as f32 / sides as f32;
            let th = PI + u * TAU; // seam at back (+Z)
            let pl = sin(th * 12.0) * pleat_amp;
            let p = Vec3::new(sin(th) * (rx + pl), y, -cos(th) * (rz + pl) + 0.008);
            pos_g.push(p);
            body.mesh.positions.push(p);
            body.mesh.normals.push(Vec3::Z);
            body.mesh.uvs.push(Vec2::new(u * 3.0, t * 1.6));
            body.mesh.tangents.push(Vec4::new(cos(th), 0.0, sin(th), 1.0));
            let ao = 0.86 + 0.14 * (sin(th * 12.0) * 0.5 + 0.5);
            body.colors.push(Vec4::new(color.x * ao, color.y * ao, color.z * ao, 1.0));
            body.joints.push([B_PELVIS, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(REG_SKIRT);
            body.ao.push(ao);
        }
    }
    let st = (sides + 1) as u32;
    for ri in 0..rows as u32 {
        for si in 0..sides as u32 {
            let a = ri * st + si;
            let b = a + 1;
            let c = a + st;
            let d = c + 1;
            let fn1 = (pos_g[b as usize] - pos_g[a as usize]).cross(pos_g[c as usize] - pos_g[a as usize]);
            let fn2 = (pos_g[d as usize] - pos_g[b as usize]).cross(pos_g[c as usize] - pos_g[b as usize]);
            normals[a as usize] += fn1;
            normals[b as usize] += fn1 + fn2;
            normals[c as usize] += fn1 + fn2;
            normals[d as usize] += fn2;
            body.mesh.indices.extend_from_slice(&[base_v + a, base_v + b, base_v + c, base_v + b, base_v + d, base_v + c]);
            body.part_ids.push(mid);
            body.part_ids.push(mid);
        }
    }
    // Weld seam normals across u=0/u=1.
    for ri in 0..=rows {
        let l = ri * (sides + 1);
        let r = l + sides;
        let avg = (normals[l] + normals[r]).normalize_or(Vec3::Z);
        normals[l] = avg;
        normals[r] = avg;
    }
    for (i, n) in normals.into_iter().enumerate() {
        body.mesh.normals[base_v as usize + i] = n.normalize_or(Vec3::Z);
    }
    // Also add inner lining flipped so underside is never invisible from low angles!
    let back_base = body.mesh.positions.len() as u32;
    for i in 0..pos_g.len() {
        let p = pos_g[i];
        let n = -body.mesh.normals[base_v as usize + i];
        body.mesh.positions.push(p + n * 0.004);
        body.mesh.normals.push(n);
        body.mesh.uvs.push(body.mesh.uvs[base_v as usize + i]);
        body.mesh.tangents.push(body.mesh.tangents[base_v as usize + i]);
        body.colors.push(body.colors[base_v as usize + i]);
        body.joints.push([B_PELVIS, 0, 0, 0]);
        body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
        body.region_tags.push(REG_SKIRT);
        body.ao.push(0.80);
    }
    for ri in 0..rows as u32 {
        for si in 0..sides as u32 {
            let a = back_base + ri * st + si;
            let b = a + 1;
            let c = a + st;
            let d = c + 1;
            body.mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
            body.part_ids.push(mid);
            body.part_ids.push(mid);
        }
    }
}

/// Evaluates a smooth solid lathe revolution around `(cx, y, cz)` with given `(r_x, r_z, y)` profile rings.
fn append_lathe_hat(
    body: &mut SkinnedBody,
    profile: &[(f32, f32, f32)],
    cz: f32,
    sides: usize,
    part_id: u32,
    tag: u8,
    color: Vec3,
) {
    let base_v = body.mesh.positions.len() as u32;
    let nr = profile.len();
    let mut pos_g = Vec::with_capacity(nr * (sides + 1));
    let mut normals = vec![Vec3::ZERO; nr * (sides + 1)];
    for (ri, &(rx, rz, y)) in profile.iter().enumerate() {
        let tv = ri as f32 / (nr - 1).max(1) as f32;
        for si in 0..=sides {
            let u = si as f32 / sides as f32;
            let th = PI + u * TAU; // put UV seam at back (+Z), never down the front center!
            let p = Vec3::new(sin(th) * rx, y, -cos(th) * rz + cz);
            pos_g.push(p);
            body.mesh.positions.push(p);
            body.mesh.normals.push(Vec3::Y);
            body.mesh.uvs.push(Vec2::new(u * 2.0, tv * 1.5));
            body.mesh.tangents.push(Vec4::new(cos(th), 0.0, sin(th), 1.0));
            body.colors.push(Vec4::new(color.x, color.y, color.z, 1.0));
            body.joints.push([B_HEAD, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(tag);
            body.ao.push(1.0);
        }
    }
    let st = (sides + 1) as u32;
    for ri in 0..(nr - 1) as u32 {
        for si in 0..sides as u32 {
            let a = ri * st + si;
            let b = a + 1;
            let c = a + st;
            let d = c + 1;
            let fn1 = (pos_g[c as usize] - pos_g[a as usize]).cross(pos_g[b as usize] - pos_g[a as usize]);
            let fn2 = (pos_g[c as usize] - pos_g[b as usize]).cross(pos_g[d as usize] - pos_g[b as usize]);
            normals[a as usize] += fn1;
            normals[c as usize] += fn1 + fn2;
            normals[b as usize] += fn1 + fn2;
            normals[d as usize] += fn2;
            body.mesh.indices.extend_from_slice(&[base_v + a, base_v + c, base_v + b, base_v + b, base_v + c, base_v + d]);
            body.part_ids.push(part_id);
            body.part_ids.push(part_id);
        }
    }
    for ri in 0..nr {
        let l = ri * (sides + 1);
        let r = l + sides;
        let avg = (normals[l] + normals[r]).normalize_or(Vec3::Y);
        normals[l] = avg;
        normals[r] = avg;
    }
    for (i, n) in normals.into_iter().enumerate() {
        body.mesh.normals[base_v as usize + i] = n.normalize_or(Vec3::Y);
    }
}

/// Evaluates a smooth closed pleated flared skirt SDF (unused; kept for reference).
#[allow(dead_code)]
fn eval_skirt_sdf(p: Vec3, m: &BodyMeasures) -> f32 {
    let top_y = y_at(m.h_waist - 0.01);
    let bot_y = y_at(m.h_knee - m.head_h * 0.24);
    let t = ((top_y - p.y) / (top_y - bot_y).max(0.1)).clamp(0.0, 1.0);
    let rx = m.waist_w * 0.54 + t * (m.hip_w * 0.34 + 0.075);
    let rz = m.waist_d * 0.55 + t * (m.hip_d * 0.36 + 0.072);
    let ang = atan2(p.x, -p.z);
    let pleat = sin(ang * 12.0) * 0.010 * t;
    let dx = p.x / (rx + pleat).max(0.04);
    let dz = (p.z - 0.008) / (rz + pleat).max(0.04);
    let k0 = (dx * dx + dz * dz).sqrt();
    let d_outer = (k0 - 1.0) * rx.min(rz);
    let d_inner = d_outer + 0.012;
    let d_shell = smax(d_outer, -d_inner, 0.003);
    smax(smax(d_shell, p.y - top_y, 0.005), bot_y - p.y, 0.005)
}

/// Appends a small flush metal detail (button or belt buckle) centered at `c`.
fn append_bevel_detail(body: &mut SkinnedBody, c: Vec3, half: Vec3, part_id: u32, tag: u8) {
    let mut mesh = ShapeMesh::new();
    let faces: [(Vec3, Vec3, Vec3); 6] = [
        (-Vec3::Z, Vec3::X, Vec3::Y),
        (Vec3::Z, -Vec3::X, Vec3::Y),
        (Vec3::X, Vec3::Z, Vec3::Y),
        (-Vec3::X, -Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, -Vec3::Z),
        (-Vec3::Y, Vec3::X, Vec3::Z),
    ];
    for (n, ux, vx) in faces {
        let fb = mesh.positions.len() as u32;
        for &(su, sv) in &[(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let l = n + ux * su + vx * sv;
            mesh.positions.push(c + Vec3::new(l.x * half.x, l.y * half.y, l.z * half.z));
            mesh.normals.push(n);
            mesh.uvs.push(Vec2::new(su * 0.5 + 0.5, sv * 0.5 + 0.5));
            mesh.tangents.push(Vec4::new(ux.x, ux.y, ux.z, 1.0));
        }
        mesh.indices.extend_from_slice(&[fb, fb + 1, fb + 2, fb, fb + 2, fb + 3]);
    }
    let nv = mesh.positions.len();
    let nt = mesh.indices.len() / 3;
    body.mesh.merge(&mesh);
    body.colors.resize(body.colors.len() + nv, Vec4::ONE);
    body.joints.resize(body.joints.len() + nv, [0, 0, 0, 0]);
    body.weights.resize(body.weights.len() + nv, Vec4::new(1.0, 0.0, 0.0, 0.0));
    body.region_tags.resize(body.region_tags.len() + nv, tag);
    body.ao.resize(body.ao.len() + nv, 1.0);
    body.part_ids.resize(body.part_ids.len() + nt, part_id);
}

/// Generates all crisp closed-SDF garments, belt/buckle, steel armour, hat, and sallet helmet.
pub fn append_clothes_and_armour(
    body: &mut SkinnedBody,
    spec: &HumanoidSpec,
    m: &BodyMeasures,
    a: &BodyAnchors,
    lod: u8,
) -> usize {
    let start_v = body.mesh.positions.len();
    let k = m.height / 1.75;
    let step = match lod {
        0 => 0.023 * k,
        1 => 0.034 * k,
        _ => 0.048 * k,
    };
    let reach_x = (a.wrist_r.x + 0.06 * k).max(0.45);
    let hip_y = y_at(m.h_hip);
    let waist_y = y_at(m.h_waist);
    let nb_y = y_at(m.h_neck_base);
    let crotch_y = y_at(m.h_crotch);
    let ankle_y = y_at(m.h_ankle);
    let knee_y = y_at(m.h_knee);

    // 1. Shirt: ONE closed SDF surface (torso + sleeves + collar joined smoothly).
    if let Some(shirt_col) = spec.shirt {
        let s_ease = if spec.female { 0.010 * k } else { (0.016 + m.fat.max(0.0) * 0.008) * k };
        if spec.coat.is_none() {
            // Tuck shirt cleanly inside skirt waistband when wearing a skirt so hems never z-fight!
            let hem_y = if spec.skirt.is_some() { waist_y - 0.022 * k } else { hip_y - 0.015 * k };
            let s_flare = if spec.skirt.is_some() { 0.0 } else { 0.010 * k };
            let lo = Vec3::new(-reach_x, hem_y - 0.04, -m.chest_d * 0.90);
            let hi = Vec3::new(reach_x, nb_y + 0.06 * k, m.chest_d * 0.90);
            append_sdf_garment(
                body, lo, hi, step,
                |p| eval_top_garment_sdf(p, m, a, s_ease, 0.010 * k, s_flare, hem_y, 0.90, 0.022 * k, 0.011 * k, 0.0018 * k, spec.skirt.is_some()),
                |p| garment_uv(p, m, a),
                PMAT_SHIRT as u32, REG_SHIRT, shirt_col, lod,
            );
            if spec.armour.is_none() {
                let start_y = if spec.skirt.is_some() { waist_y + 0.03 * k } else { hip_y + 0.09 * k };
                for bi in 0..3 {
                    let py = start_y + bi as f32 * (0.092 * k);
                    if py > y_at(m.h_chest) { break; }
                    let mut bp = Vec3::new(0.0, py, -0.02);
                    for _ in 0..24 {
                        if eval_top_garment_sdf(bp, m, a, s_ease, 0.010 * k, s_flare, hem_y, 0.90, 0.022 * k, 0.011 * k, 0.0, spec.skirt.is_some()) > 0.003 { break; }
                        bp.z -= 0.008;
                    }
                    append_bevel_detail(body, bp, Vec3::new(0.0034 * k, 0.0034 * k, 0.0018 * k), PMAT_METAL as u32, REG_ARMOUR);
                }
            }
        } else {
            // Crisp peeking shirt collar rim visible inside coat neckline!
            let lo = Vec3::new(-m.neck_w * 1.1, nb_y - 0.03 * k, -m.neck_d * 1.1);
            let hi = Vec3::new(m.neck_w * 1.1, nb_y + 0.04 * k, m.neck_d * 1.1);
            append_sdf_garment(
                body, lo, hi, (step * 0.72).max(0.012),
                |p| {
                    let outer = sd_ellipse_cylinder(p, nb_y - 0.015, nb_y + 0.024 * k, 0.0, 0.008, m.neck_w * 0.56 + 0.008 * k, m.neck_d * 0.56 + 0.008 * k, 0.004);
                    let inner = sd_ellipse_cylinder(p, nb_y - 0.04, nb_y + 0.05, 0.0, 0.008, m.neck_w * 0.51 + 0.003 * k, m.neck_d * 0.51 + 0.003 * k, 0.003);
                    smax(outer, -inner, 0.003)
                },
                |p| garment_uv(p, m, a),
                PMAT_SHIRT as u32, REG_SHIRT, shirt_col, lod,
            );
        }
    }

    // 2. Coat / Jacket: ONE closed SDF surface, thicker & flared where cloth hangs free!
    if let Some(coat_col) = spec.coat {
        let hem_y = if spec.skirt.is_some() { hip_y - 0.03 * k } else { crotch_y - 0.16 * k };
        let lo = Vec3::new(-reach_x, hem_y - 0.04, -m.chest_d * 1.05);
        let hi = Vec3::new(reach_x, nb_y + 0.07 * k, m.chest_d * 1.05);
        let coat_step = if lod == 0 { 0.025 * k } else { step };
        append_sdf_garment(
            body, lo, hi, coat_step,
            |p| eval_top_garment_sdf(p, m, a, 0.018 * k, 0.017 * k, 0.022 * k, hem_y, 0.94, 0.034 * k, 0.015 * k, 0.0022 * k, spec.skirt.is_some()),
            |p| garment_uv(p, m, a),
            PMAT_COAT as u32, REG_COAT, coat_col, lod,
        );
        for sx in [-1.0f32, 1.0f32] {
            for bi in 0..3 {
                let py = hip_y + 0.04 * k + bi as f32 * (0.105 * k);
                let mut bp = Vec3::new(sx * 0.032 * k, py, -0.02);
                for _ in 0..26 {
                    if eval_top_garment_sdf(bp, m, a, 0.018 * k, 0.017 * k, 0.022 * k, hem_y, 0.94, 0.034 * k, 0.015 * k, 0.0, spec.skirt.is_some()) > 0.002 { break; }
                    bp.z -= 0.008;
                }
                append_bevel_detail(body, bp, Vec3::new(0.0042 * k, 0.0042 * k, 0.0020 * k), PMAT_METAL as u32, REG_ARMOUR);
            }
        }
    }

    // 3. Trousers: ONE closed SDF joining pelvis & both legs down to ankle cuffs.
    if let Some(tr_col) = spec.trousers {
        let ease = 0.010 * k;
        let top_y = (hip_y + waist_y) * 0.56;
        let lo = Vec3::new(-m.hip_w * 0.72, ankle_y - 0.03, -m.hip_d * 0.85);
        let hi = Vec3::new(m.hip_w * 0.72, top_y + 0.04, m.hip_d * 0.85);
        append_sdf_garment(
            body, lo, hi, step,
            |p| eval_trousers_sdf(p, m, a, ease),
            |p| Vec2::new((atan2(p.x, -p.z) / TAU + 0.5) * 2.2, (p.y + 0.90) * 1.9),
            PMAT_TROUSERS as u32, REG_TROUSERS, tr_col, lod,
        );
    }

    // 4. Skirt: crisp solid pleated flared frustum mesh (ZERO holes!).
    if let Some(sk_col) = spec.skirt {
        append_pleated_skirt(body, m, sk_col, lod);
    }

    // 5. Belt wrapped smoothly around the exact outer garment waist + brass/steel buckle (tagged REG_BELT!).
    if let Some(belt_col) = spec.belt {
        let by = if spec.skirt.is_some() || spec.armour.is_some() { waist_y - 0.016 * k } else { (hip_y + waist_y) * 0.52 };
        let b_ease = if spec.coat.is_some() {
            0.044 * k + m.fat.max(0.0) * 0.012 * k
        } else if spec.armour.is_some() {
            0.036 * k
        } else if spec.skirt.is_some() {
            0.028 * k
        } else {
            0.032 * k
        };
        let rx = m.waist_w * 0.50 + b_ease;
        let rz = m.waist_d * 0.50 + b_ease;
        let lo = Vec3::new(-rx - 0.04, by - 0.036, -rz - 0.05);
        let hi = Vec3::new(rx + 0.04, by + 0.036, rz + 0.05);
        append_sdf_garment(
            body, lo, hi, (step * 0.50).max(0.008),
            |p| {
                let outer = sd_ellipse_cylinder(p, by - 0.016 * k, by + 0.016 * k, 0.0, 0.0, rx, rz, 0.004);
                let inner = sd_ellipse_cylinder(p, by - 0.04, by + 0.04, 0.0, 0.0, (rx - 0.012 * k).max(0.02), (rz - 0.012 * k).max(0.02), 0.003);
                smax(outer, -inner, 0.003)
            },
            |p| Vec2::new((atan2(p.x, -p.z) / TAU + 0.5) * 4.0, (p.y - by) * 18.0 + 0.5),
            PMAT_LEATHER as u32, REG_BELT, belt_col, lod,
        );
        append_bevel_detail(body, Vec3::new(0.0, by, -rz - 0.005 * k), Vec3::new(0.020 * k, 0.017 * k, 0.005 * k), PMAT_METAL as u32, REG_BELT);
    }

    // 6. Shiny steel plate armour: smooth SDF cuirass + pauldrons + vambraces + greaves!
    if let Some(arm_col) = spec.armour {
        let arm_step = if lod == 0 { 0.024 * k } else { step };
        // Cuirass with subtle keel ridge.
        let c_lo = Vec3::new(-m.chest_w * 0.72, waist_y - 0.05 * k, -m.chest_d * 0.85);
        let c_hi = Vec3::new(m.chest_w * 0.72, nb_y + 0.02 * k, m.chest_d * 0.85);
        append_sdf_garment(
            body, c_lo, c_hi, arm_step,
            |p| {
                let d_base = eval_torso_sdf(p, m, a) - 0.022 * k;
                let d_keel = sd_round_box(p, Vec3::new(0.0, y_at(m.h_chest - 0.04), -m.chest_d * 0.52 - 0.012 * k), Vec3::new(0.014 * k, 0.14 * k, 0.020 * k), 0.008 * k);
                let mut d = smin(d_base, d_keel, 0.014);
                d = smax(d, (waist_y - 0.03 * k) - p.y, 0.008);
                d = smax(d, p.y - (nb_y - 0.01 * k), 0.008);
                d
            },
            |p| Vec2::new((atan2(p.x, -p.z) / TAU + 0.5) * 1.4, (p.y - waist_y) * 2.4),
            PMAT_METAL as u32, REG_ARMOUR, arm_col, lod,
        );
        // Sculpted domed shoulder pauldrons, vambraces, and greaves.
        for &(sx, sh, el, wr) in &[(-1.0f32, a.shoulder_l, a.elbow_l, a.wrist_l), (1.0, a.shoulder_r, a.elbow_r, a.wrist_r)] {
            let p_lo = sh - Vec3::splat(0.14 * k);
            let p_hi = sh + Vec3::splat(0.14 * k);
            append_sdf_garment(
                body, p_lo, p_hi, arm_step * 0.85,
                |p| {
                    let s1 = sd_ellipsoid(p, sh + Vec3::new(sx * 0.018 * k, 0.016 * k, 0.0), Vec3::new(0.088 * k, 0.072 * k, 0.092 * k));
                    smax(s1, (sh.y - 0.045 * k) - p.y, 0.006)
                },
                |p| Vec2::new(atan2(p.x - sh.x, -(p.z - sh.z)) / TAU + 0.5, (p.y - sh.y) * 6.0 + 0.5),
                PMAT_METAL as u32, REG_ARMOUR, arm_col, lod,
            );
            // Forearm vambrace.
            let v_a = el + (wr - el) * 0.12;
            let v_b = el + (wr - el) * 0.84;
            let vlo = v_a.min(v_b) - Vec3::splat(0.08 * k);
            let vhi = v_a.max(v_b) + Vec3::splat(0.08 * k);
            append_sdf_garment(
                body, vlo, vhi, arm_step * 0.85,
                |p| sd_round_cone(p, v_a, v_b, m.forearm_w * 0.52 + 0.014 * k, m.wrist_w * 0.52 + 0.014 * k),
                |p| garment_uv(p, m, a),
                PMAT_METAL as u32, REG_ARMOUR, arm_col, lod,
            );
            // Shin greave (pushed slightly further out to eliminate bottom z-fighting with trousers!).
            let hx = sx * m.hip_joint_x;
            let glo = Vec3::new(hx - 0.10 * k, ankle_y, -0.11 * k);
            let ghi = Vec3::new(hx + 0.10 * k, knee_y + 0.02 * k, 0.11 * k);
            append_sdf_garment(
                body, glo, ghi, arm_step * 0.80,
                |p| {
                    let dl = eval_leg_sdf(p, sx, m, a) - 0.024 * k;
                    smax(smax(dl, (ankle_y + 0.03 * k) - p.y, 0.005), p.y - (knee_y + 0.01 * k), 0.005)
                },
                |p| Vec2::new(atan2(p.x - hx, -p.z) / TAU + 0.5, (p.y - ankle_y) * 2.5),
                PMAT_METAL as u32, REG_ARMOUR, arm_col, lod,
            );
        }
    }

    // 7. Smooth lathe Hat (wide brim + pinched crown) & smooth forged steel sallet Helmet!
    if let Some(hat_col) = spec.hat {
        let top_y = y_at(m.h_crown);
        let brim_y = top_y - m.head_h * 0.28;
        let hw = m.head_w * 0.54;
        let hd = m.head_d * 0.54;
        let prof = [
            (hw * 0.96, hd * 0.96, brim_y),
            (hw * 1.72, hd * 1.66, brim_y - 0.008),
            (hw * 1.76, hd * 1.70, brim_y + 0.004),
            (hw * 1.64, hd * 1.58, brim_y + 0.012),
            (hw * 1.06, hd * 1.05, brim_y + 0.016),
            (hw * 0.98, hd * 0.98, brim_y + m.head_h * 0.26),
            (hw * 0.92, hd * 0.90, top_y + m.head_h * 0.14),
            (hw * 0.60, hd * 0.58, top_y + m.head_h * 0.18),
            (0.004, 0.004, top_y + m.head_h * 0.16),
        ];
        append_lathe_hat(body, &prof, 0.010, if lod == 0 { 40 } else { 24 }, PMAT_COAT as u32, REG_HAT, hat_col);
    }
    if let Some(hel_col) = spec.helmet {
        let top_y = y_at(m.h_crown);
        let brow_y = y_at(m.h_chin + m.head_h * 0.61);
        let hw = m.head_w * 0.595;
        let hd = m.head_d * 0.595;
        let mut prof = Vec::new();
        prof.push((hw * 1.03, hd * 1.03, brow_y - 0.004));
        prof.push((hw * 1.07, hd * 1.07, brow_y + 0.009));
        for i in 0..=10 {
            let phi = (i as f32 / 10.0) * (PI * 0.5);
            let r_s = cos(phi);
            let y_s = sin(phi) * (top_y + 0.030 - brow_y);
            prof.push((hw * r_s.max(0.012), hd * r_s.max(0.012), brow_y + 0.010 + y_s));
        }
        append_lathe_hat(body, &prof, 0.006, if lod == 0 { 44 } else { 24 }, PMAT_METAL as u32, REG_HELMET, hel_col);
        append_bevel_detail(body, Vec3::new(0.0, top_y + 0.026, 0.008), Vec3::new(0.006 * k, 0.016 * k, hd * 0.70), PMAT_METAL as u32, REG_HELMET);
    }

    let _ = sd_capsule;
    start_v
}
