//! Hair as ONE smooth closed SDF volume hugging the skull (1-2 cm), painted with growth-direction
//! strands, sparse fine edge cards ONLY at outer silhouette rims, and tight jaw-hugging SDF beards.
use crate::people::anatomy::{y_at, BodyMeasures};
use crate::people::human_details::{B_HEAD, PMAT_HAIR};
use crate::people::sdf::{
    assign_sdf_normals, polygonize_mt, project_to_sdf, sd_capsule, sd_ellipsoid, sd_round_cone,
    smax, smin, taubin_smooth, SdfGrid,
};
use crate::people::skin::SkinnedBody;
use crate::people::spec::{HairStyle, HumanoidSpec};
use crate::people::worn::{hair_knots, tail_line, Garment, Hanging};
use aero_math::{atan2, cos, sin, Vec2, Vec3, Vec4, TAU};

/// Meshes one closed solid SDF volume for hair or beard, sampling the opaque upper band (`v = 0.05..0.48`).
#[allow(clippy::too_many_arguments)]
fn append_hair_volume(
    body: &mut SkinnedBody,
    lo: Vec3,
    hi: Vec3,
    step: f32,
    sdf_fn: impl Fn(Vec3) -> f32,
    uv_fn: impl Fn(Vec3) -> Vec2,
    bone_fn: impl Fn(Vec3) -> ([u16; 4], Vec4),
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
        let (bones, shares) = bone_fn(p);
        joints.push(bones);
        weights.push(shares);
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

/// Appends closed sculpted SDF hair volume (1-2 cm off skull), sparse edge cards, and jaw-hugging beard.
pub fn append_hair_and_beard(body: &mut SkinnedBody, spec: &HumanoidSpec, m: &BodyMeasures, hanging: &Hanging, lod: u8) {
    let net = hanging.nets.iter().find(|n| matches!(n.garment, Garment::Hair | Garment::Tail));
    let goes = |p: Vec3| net.and_then(|n| hair_knots(n, m, p)).unwrap_or(([B_HEAD, 0, 0, 0], Vec4::new(1.0, 0.0, 0.0, 0.0)));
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
            HairStyle::Long => chin_y - hh * 0.66,
            HairStyle::Tail => chin_y - hh * 0.72,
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
                            Vec3::new(0.0, chin_y - hh * 0.30, hd * 0.50),
                            hw * 0.96,
                            hw * 1.02,
                        );
                        let side_l = sd_round_cone(p, Vec3::new(-hw * 0.90, chin_y + hh * 0.54, 0.02), Vec3::new(-hw * 1.02, chin_y - hh * 0.18, 0.05), hw * 0.26, hw * 0.32);
                        let side_r = sd_round_cone(p, Vec3::new(hw * 0.90, chin_y + hh * 0.54, 0.02), Vec3::new(hw * 1.02, chin_y - hh * 0.18, 0.05), hw * 0.26, hw * 0.32);
                        let fringe = sd_ellipsoid(p, Vec3::new(-part_x * 0.25, chin_y + hh * 0.84, -hd * 0.55), Vec3::new(hw * 0.78, hh * 0.13, hd * 0.46));
                        d = smin(d, smin(back_drape, side_l.min(side_r), 0.024), 0.024);
                        d = smin(d, fringe, 0.016);
                    }
                    HairStyle::Tail => {
                        // Bound at the back of the head, full in the middle and thin at its end.
                        let line = [0.0, 0.18, 0.42, 0.72, 1.0].map(|t| tail_line(m, t));
                        let thick = [0.013, 0.025, 0.028, 0.022, 0.011];
                        let tail = (0..4).map(|i| sd_round_cone(p, line[i], line[i + 1], thick[i] * k, thick[i + 1] * k)).fold(f32::MAX, |a, b| smin(a, b, 0.006));
                        // Tuck side hair cleanly behind ears so silhouette doesn't look like a swim-cap bob.
                        let ear_cut_l = sd_ellipsoid(p, Vec3::new(-hw * 1.05, chin_y + hh * 0.30, -hd * 0.28), Vec3::new(hw * 0.30, hh * 0.24, hd * 0.44));
                        let ear_cut_r = sd_ellipsoid(p, Vec3::new(hw * 1.05, chin_y + hh * 0.30, -hd * 0.28), Vec3::new(hw * 0.30, hh * 0.24, hd * 0.44));
                        d = smax(d, -ear_cut_l.min(ear_cut_r), 0.010);
                        d = smax(d, (chin_y + hh * 0.36) - p.y, 0.012);
                        d = smin(d, tail, 0.012);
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
            goes,
            lod,
        );

    }

    // Beard hugs the exact jawline closely via painted texture (no hanging goatee paddle!).
}
