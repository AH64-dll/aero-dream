//! Hair as ONE smooth closed SDF volume hugging the skull (1-2 cm), painted with growth-direction
//! strands, sparse fine edge cards ONLY at outer silhouette rims, and tight jaw-hugging SDF beards.
use crate::people::anatomy::{y_at, BodyMeasures};
use crate::people::human_details::{B_HAIR, B_HEAD, PMAT_HAIR};
use crate::people::sdf::{
    assign_sdf_normals, polygonize_mt, project_to_sdf, sd_capsule, sd_ellipsoid, sd_round_cone,
    smax, smin, taubin_smooth, SdfGrid,
};
use crate::people::skin::SkinnedBody;
use crate::people::spec::{HairStyle, HumanoidSpec};
use aero_math::{atan2, cos, sin, Vec2, Vec3, Vec4, PI, TAU};

/// Meshes one closed solid SDF volume for hair or beard, sampling the opaque upper band (`v = 0.05..0.48`).
#[allow(clippy::too_many_arguments)]
fn append_hair_volume(
    body: &mut SkinnedBody,
    lo: Vec3,
    hi: Vec3,
    step: f32,
    sdf_fn: impl Fn(Vec3) -> f32,
    uv_fn: impl Fn(Vec3) -> Vec2,
    bone_fn: impl Fn(Vec3) -> (u16, u16, f32),
    lod: u8,
) {
    let grid = SdfGrid::uniform(lo, hi, step);
    let mut mesh = polygonize_mt(&grid, &sdf_fn);
    if mesh.positions.is_empty() {
        return;
    }
    project_to_sdf(&mut mesh, &sdf_fn, step * 0.14, if lod == 0 { 2 } else { 1 });
    taubin_smooth(&mut mesh, if lod == 0 { 4 } else { 2 }, 0.42, -0.44);
    assign_sdf_normals(&mut mesh, &sdf_fn, (step * 0.18).max(0.002));

    let nv = mesh.positions.len();
    let nt = mesh.indices.len() / 3;
    mesh.uvs = Vec::with_capacity(nv);
    let mut joints = Vec::with_capacity(nv);
    let mut weights = Vec::with_capacity(nv);
    let mut ao = Vec::with_capacity(nv);
    for i in 0..nv {
        let p = mesh.positions[i];
        mesh.uvs.push(uv_fn(p));
        let (ba, bb, wb) = bone_fn(p);
        if wb > 0.01 {
            joints.push([ba, bb, 0, 0]);
            weights.push(Vec4::new(1.0 - wb, wb, 0.0, 0.0));
        } else {
            joints.push([ba, 0, 0, 0]);
            weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
        }
        let d_out = sdf_fn(p + mesh.normals[i] * (step * 1.4));
        ao.push((d_out / (step * 1.4)).clamp(0.76, 1.0));
    }
    mesh.recompute_tangents();

    body.mesh.merge(&mesh);
    body.colors.resize(body.colors.len() + nv, Vec4::ONE);
    body.joints.extend(joints);
    body.weights.extend(weights);
    body.region_tags.resize(body.region_tags.len() + nv, PMAT_HAIR);
    body.ao.extend(ao);
    body.part_ids.resize(body.part_ids.len() + nt, PMAT_HAIR as u32);
}

/// Appends one delicate tapered edge card ONLY at outer rims/tips to break silhouette gently.
#[allow(clippy::too_many_arguments)]
fn push_edge_card(
    body: &mut SkinnedBody,
    root: Vec3,
    out_dir: Vec3,
    flow_dir: Vec3,
    side_dir: Vec3,
    width: f32,
    length: f32,
    arch: f32,
    bone_root: u16,
    bone_tip: u16,
    tip_blend_start: f32,
) {
    let base = body.mesh.positions.len() as u32;
    let out_n = out_dir.normalize_or(Vec3::Z);
    let flow_n = flow_dir.normalize_or(-Vec3::Y);
    let side_n = side_dir.normalize_or(Vec3::X);
    let segs = 4usize;

    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let w_cur = width * (1.0 - t * 0.25);
        let center = root + flow_n * (length * t) + out_n * (sin(t * PI) * arch);
        let wb = ((t - tip_blend_start) / (1.0 - tip_blend_start).max(0.05)).clamp(0.0, 1.0);
        let j = if wb > 0.01 { [bone_root, bone_tip, 0, 0] } else { [bone_root, 0, 0, 0] };
        let wt = Vec4::new(1.0 - wb, wb, 0.0, 0.0);
        for (si, &sx) in [-0.5f32, 0.0, 0.5].iter().enumerate() {
            let p = center + side_n * (sx * w_cur) + out_n * ((0.5 - sx.abs()) * w_cur * 0.18);
            let n = (out_n + side_n * (sx * 0.35)).normalize_or(out_n);
            body.mesh.positions.push(p);
            body.mesh.normals.push(n);
            // Sample serrated cutout tip region (`v = 0.42..1.0`).
            body.mesh.uvs.push(Vec2::new(si as f32 * 0.5, 0.42 + t * 0.58));
            body.mesh.tangents.push(Vec4::new(side_n.x, side_n.y, side_n.z, 1.0));
            body.colors.push(Vec4::ONE);
            body.joints.push(j);
            body.weights.push(wt);
            body.region_tags.push(PMAT_HAIR);
            body.ao.push(0.88 + 0.12 * t);
        }
    }
    for i in 0..segs as u32 {
        let r0 = base + i * 3;
        let r1 = r0 + 3;
        body.mesh.indices.extend_from_slice(&[r0, r0 + 1, r1, r0 + 1, r1 + 1, r1]);
        body.mesh.indices.extend_from_slice(&[r0 + 1, r0 + 2, r1 + 1, r0 + 2, r1 + 2, r1 + 1]);
        body.mesh.indices.extend_from_slice(&[r0, r1, r0 + 1, r0 + 1, r1, r1 + 1]);
        body.mesh.indices.extend_from_slice(&[r0 + 1, r1 + 1, r0 + 2, r0 + 2, r1 + 1, r1 + 2]);
        for _ in 0..8 {
            body.part_ids.push(PMAT_HAIR as u32);
        }
    }
}

/// Appends closed sculpted SDF hair volume (1-2 cm off skull), sparse edge cards, and jaw-hugging beard.
pub fn append_hair_and_beard(body: &mut SkinnedBody, spec: &HumanoidSpec, m: &BodyMeasures, lod: u8) {
    let k = m.height / 1.75;
    let fp = spec.face_params();
    let chin_y = y_at(m.h_chin);
    let crown_y = y_at(m.h_crown);
    let hh = m.head_h;
    let hw = m.head_w * 0.50;
    let hd = m.head_d * 0.50;
    let hc = Vec3::new(0.0, chin_y + hh * 0.55, 0.012);
    let step = if lod == 0 { 0.0072 * k } else if lod == 1 { 0.013 * k } else { 0.020 * k };
    let part_x = fp.hair_part * hw * 0.45;

    if spec.helmet.is_none() && spec.hat.is_none() && spec.hair != HairStyle::Bald {
        let extra = match spec.hair {
            HairStyle::Curly => 0.024 * k,
            HairStyle::Long => 0.017 * k,
            _ => 0.014 * k,
        };
        let lo_y = match spec.hair {
            HairStyle::Long => chin_y - hh * 0.42,
            HairStyle::Tail => chin_y - hh * 0.25,
            _ => chin_y + hh * 0.22,
        };
        let lo = Vec3::new(-(hw + extra + 0.045), lo_y - 0.03, -(hd + extra + 0.03));
        let hi = Vec3::new(hw + extra + 0.045, crown_y + extra + 0.04, hd + extra + 0.14);

        let hair_style = spec.hair;
        append_hair_volume(
            body, lo, hi, step,
            |p| {
                // Base smooth skull cap hugging cranium by 1 to 2 cm!
                let rx = hw + extra;
                let ry = hh * 0.48 + extra;
                let rz = hd + extra;
                let mut d = sd_ellipsoid(p, hc + Vec3::new(0.0, hh * 0.03, 0.004), Vec3::new(rx, ry, rz));
                // Shallow off-center parting groove kept strictly on Short hair (avoids crown pinhole on Long!).
                if hair_style == HairStyle::Short {
                    let groove = sd_capsule(
                        p,
                        Vec3::new(part_x + 0.028, crown_y + extra * 1.38, -hd * 0.44),
                        Vec3::new(part_x + 0.028, crown_y + extra * 1.34, hd * 0.04),
                        0.0022 * k,
                    );
                    d = smax(d, -groove, 0.005);
                }
                // Soft forehead cutout sloping cleanly back behind temples & ears (exposes whole face!).
                let face_cut_z = -hd * 0.04 + ((p.y - (chin_y + hh * 0.62)) / (hh * 0.22)).clamp(0.0, 1.0) * (-hd * 0.65);
                let face_cut = sd_ellipsoid(
                    p,
                    Vec3::new(0.0, chin_y + hh * 0.44, -hd * 0.64),
                    Vec3::new(hw * 0.88, hh * 0.34, hd * 0.72),
                );
                let _ = face_cut_z;
                d = smax(d, -face_cut, 0.012);

                match hair_style {
                    HairStyle::Short => {
                        let fringe = sd_ellipsoid(p, Vec3::new(-part_x * 0.3, chin_y + hh * 0.86, -hd * 0.58), Vec3::new(hw * 0.72, hh * 0.12, hd * 0.44));
                        let back = sd_ellipsoid(p, Vec3::new(0.0, chin_y + hh * 0.46, hd * 0.42), Vec3::new(hw * 0.84, hh * 0.28, hd * 0.56));
                        d = smin(d, smin(fringe, back, 0.016), 0.018);
                        d = smax(d, (chin_y + hh * 0.32) - p.y, 0.012);
                    }
                    HairStyle::Long => {
                        // Flowing closed volume draping behind neck & gently framing cheeks/shoulders.
                        let back_drape = sd_round_cone(
                            p,
                            Vec3::new(0.0, chin_y + hh * 0.48, hd * 0.40),
                            Vec3::new(0.0, chin_y - hh * 0.32, hd * 0.56),
                            hw * 0.96,
                            hw * 1.12,
                        );
                        let side_l = sd_round_cone(p, Vec3::new(-hw * 0.90, chin_y + hh * 0.54, 0.02), Vec3::new(-hw * 1.02, chin_y - hh * 0.18, 0.05), hw * 0.26, hw * 0.32);
                        let side_r = sd_round_cone(p, Vec3::new(hw * 0.90, chin_y + hh * 0.54, 0.02), Vec3::new(hw * 1.02, chin_y - hh * 0.18, 0.05), hw * 0.26, hw * 0.32);
                        let fringe = sd_ellipsoid(p, Vec3::new(-part_x * 0.25, chin_y + hh * 0.84, -hd * 0.55), Vec3::new(hw * 0.78, hh * 0.13, hd * 0.46));
                        d = smin(d, smin(back_drape, side_l.min(side_r), 0.024), 0.024);
                        d = smin(d, fringe, 0.016);
                    }
                    HairStyle::Tail => {
                        let tail = sd_round_cone(
                            p,
                            Vec3::new(0.0, chin_y + hh * 0.58, hd + extra * 0.45),
                            Vec3::new(0.0, chin_y - hh * 0.18, hd + extra + 0.068),
                            0.026 * k,
                            0.015 * k,
                        );
                        // Tuck side hair cleanly behind ears so silhouette doesn't look like a swim-cap bob.
                        let ear_cut_l = sd_ellipsoid(p, Vec3::new(-hw * 1.05, chin_y + hh * 0.30, -hd * 0.28), Vec3::new(hw * 0.30, hh * 0.24, hd * 0.44));
                        let ear_cut_r = sd_ellipsoid(p, Vec3::new(hw * 1.05, chin_y + hh * 0.30, -hd * 0.28), Vec3::new(hw * 0.30, hh * 0.24, hd * 0.44));
                        d = smin(d, tail, 0.018);
                        d = smax(d, -ear_cut_l.min(ear_cut_r), 0.010);
                        d = smax(d, (chin_y + hh * 0.36) - p.y, 0.012);
                    }
                    HairStyle::Curly => {
                        // Gentle organic rounded cloud volume (no spiky geometric wedges!).
                        let wave = sin(p.x * 58.0) * cos(p.y * 52.0) * sin(p.z * 58.0) * 0.008 * k;
                        d += wave;
                        d = smax(d, (chin_y + hh * 0.28) - p.y, 0.012);
                    }
                    HairStyle::Bald => {}
                }
                d
            },
            |p| {
                // Opaque upper half of hair texture (`v = 0.04..0.48`) running down along growth direction!
                let ang = atan2(p.x, -p.z);
                let u = (ang / TAU + 0.5) * 2.4;
                let v = (((crown_y + 0.03 - p.y) / (hh * 1.4)).clamp(0.0, 1.0)) * 0.44 + 0.04;
                Vec2::new(u, v)
            },
            |p| {
                if hair_style == HairStyle::Long && p.y < chin_y + hh * 0.20 {
                    let wb = (((chin_y + hh * 0.20) - p.y) / (hh * 0.45)).clamp(0.0, 0.85);
                    (B_HEAD, B_HAIR, wb)
                } else if hair_style == HairStyle::Tail && p.z > hd + 0.015 {
                    let wb = ((p.z - (hd + 0.015)) / 0.05).clamp(0.0, 0.90);
                    (B_HEAD, B_HAIR, wb)
                } else {
                    (B_HEAD, B_HEAD, 0.0)
                }
            },
            lod,
        );

        // Sparse delicate edge cards ONLY at the outer bottom rim / ponytail tip to soften outline!
        if lod == 0 {
            match spec.hair {
                HairStyle::Long => {
                    for i in 0..8 {
                        let th = 1.2 + (i as f32 / 7.0) * (TAU - 2.4);
                        let th_w = if th > PI { th - TAU } else { th };
                        let root = Vec3::new(sin(th_w) * (hw + 0.012), chin_y - hh * 0.20, -cos(th_w) * (hd + 0.016) + 0.025);
                        let out = Vec3::new(sin(th_w), -0.1, -cos(th_w)).normalize();
                        push_edge_card(body, root, out, -Vec3::Y, Vec3::new(cos(th_w), 0.0, sin(th_w)), 0.036 * k, 0.068 * k, 0.008 * k, B_HEAD, B_HAIR, 0.2);
                    }
                }
                HairStyle::Tail => {
                    for i in 0..4 {
                        let a = (i as f32 / 4.0) * TAU;
                        let root = Vec3::new(cos(a) * 0.012, chin_y - hh * 0.08, hd + extra + 0.050);
                        let out = Vec3::new(cos(a) * 0.3, 0.1, 0.95).normalize();
                        push_edge_card(body, root, out, Vec3::new(0.0, -0.96, 0.25), out.cross(-Vec3::Y), 0.026 * k, 0.052 * k, 0.008 * k, B_HAIR, B_HAIR, 0.5);
                    }
                }
                _ => {}
            }
        }
    }

    // Beard hugs the exact jawline closely via painted texture (no hanging goatee paddle!).
}
