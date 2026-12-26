//! Tangential alpha-cutout hair strand cards and full scalp hair caps with hairline, parting, and swing weights.
use crate::people::human_details::{B_HAIR, B_HEAD, B_JAW, PMAT_HAIR};
use crate::people::skin::SkinnedBody;
use crate::people::spec::{BeardStyle, HairStyle, HumanoidSpec};
use aero_math::{cos, sin, Vec2, Vec3, Vec4, PI, TAU};

/// Appends a smooth opaque scalp hair shell hugging the cranium so NO bare skin gaps show between strand cards!
fn push_hair_cap(body: &mut SkinnedBody, k: f32, spec: &HumanoidSpec, lod: u8) {
    let y0 = -0.90;
    let segs_u = if lod == 0 { 28usize } else { 16 };
    let segs_v = if lod == 0 { 10usize } else { 6 };
    let base = body.mesh.positions.len() as u32;
    let mid = PMAT_HAIR as u32;
    let r_bump = match spec.hair {
        HairStyle::Curly => 0.018,
        HairStyle::Long => 0.010,
        _ => 0.008,
    };

    for vi in 0..=segs_v {
        let vf = vi as f32 / segs_v as f32;
        let phi = 0.06 + vf * (PI * 0.5 - 0.06);
        let cp = cos(phi);
        let sp = sin(phi);
        for ui in 0..=segs_u {
            let uf = ui as f32 / segs_u as f32;
            let th = -PI + uf * TAU;
            let ath = th.abs();
            // Lower cap edge gently at back/sides, higher at forehead hairline.
            let back_drop = ((ath - 0.90) / 1.4).clamp(0.0, 1.0) * (1.0 - vf) * 0.060;
            let front_lift = (1.0 - (ath / 1.05).clamp(0.0, 1.0)) * (1.0 - vf) * 0.025;
            let nx = sin(th) * cp;
            let ny = sp;
            let nz = -cos(th) * cp;
            let curly_wob = if spec.hair == HairStyle::Curly {
                (sin(th * 9.0) * cos(vf * 12.0)) * 0.006
            } else {
                0.0
            };
            let rx = 0.074 + r_bump + curly_wob;
            let ry = 0.090 + r_bump + curly_wob;
            let rz = 0.093 + r_bump + curly_wob;
            let ly = 0.785 + ny * ry - back_drop + front_lift * 0.5;
            let lx = nx * rx;
            let lz = nz * rz + 0.012;
            body.mesh.positions.push(Vec3::new(lx * k, y0 + (ly + 0.90) * k, lz * k));
            body.mesh.normals.push(Vec3::new(nx, ny, nz).normalize());
            // Sample upper solid region of hair texture (`v = 0.05..0.55`) so cap has full opacity!
            body.mesh.uvs.push(Vec2::new(uf, 0.08 + (1.0 - vf) * 0.42));
            body.mesh.tangents.push(Vec4::new(cos(th), 0.0, sin(th), 1.0));
            body.colors.push(Vec4::ONE);
            body.joints.push([B_HEAD, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(PMAT_HAIR);
            body.ao.push(0.85 + 0.15 * vf);
        }
    }
    let st = (segs_u + 1) as u32;
    for vi in 0..segs_v as u32 {
        for ui in 0..segs_u as u32 {
            let a = base + vi * st + ui;
            let b = a + 1;
            let c = a + st;
            let d = c + 1;
            body.mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
            body.part_ids.push(mid);
            body.part_ids.push(mid);
        }
    }
}

/// Appends one smooth curved hair-strand ribbon hugging the skull tangentially (never spiky horns!).
#[allow(clippy::too_many_arguments)]
fn push_card(
    body: &mut SkinnedBody,
    root: Vec3,
    out_dir: Vec3,
    flow_dir: Vec3,
    side_dir: Vec3,
    width: f32,
    length: f32,
    arch: f32,
    curl: f32,
    segs: usize,
    bone_root: u16,
    bone_tip: u16,
    tip_blend_start: f32,
    part_id: u32,
) {
    let base = body.mesh.positions.len() as u32;
    let out_n = out_dir.normalize_or(Vec3::Z);
    let flow_n = flow_dir.normalize_or(-Vec3::Y);
    let side_n = side_dir.normalize_or(Vec3::X);

    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let taper = 1.0 - t * 0.22;
        let w_cur = width * taper;
        // Soft natural drape curving gently downward & hugging the head.
        let bow = sin(t * PI) * arch;
        let curl_off = if curl.abs() > 1e-4 {
            out_n * (sin(t * PI * 3.0) * curl) + side_n * (cos(t * PI * 3.0) * curl * 0.6)
        } else {
            Vec3::ZERO
        };
        let center = root + flow_n * (length * t) + out_n * bow + curl_off;
        let wb = ((t - tip_blend_start) / (1.0 - tip_blend_start).max(0.05)).clamp(0.0, 1.0);
        let wa = 1.0 - wb;
        let j = if wb > 0.01 { [bone_root, bone_tip, 0, 0] } else { [bone_root, 0, 0, 0] };
        let wt = Vec4::new(wa, wb, 0.0, 0.0);

        for (s_idx, sx) in [-0.5f32, 0.0f32, 0.5f32].iter().enumerate() {
            let camber = (0.5 - sx.abs()) * w_cur * 0.24;
            let p = center + side_n * (sx * w_cur) + out_n * camber;
            let n = (out_n + side_n * (sx * 0.45) + flow_n * (t * 0.12)).normalize_or(out_n);
            body.mesh.positions.push(p);
            body.mesh.normals.push(n);
            body.mesh.uvs.push(Vec2::new(s_idx as f32 * 0.5, t));
            body.mesh.tangents.push(Vec4::new(side_n.x, side_n.y, side_n.z, 1.0));
            body.colors.push(Vec4::ONE);
            body.joints.push(j);
            body.weights.push(wt);
            body.region_tags.push(PMAT_HAIR);
            body.ao.push(0.86 + 0.14 * t);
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
            body.part_ids.push(part_id);
        }
    }
}

#[inline]
fn rng(seed: u32, i: u32) -> f32 {
    let mut h = seed.wrapping_mul(747_796_405).wrapping_add(i.wrapping_mul(2_891_336_453));
    h = ((h >> ((h >> 28) + 4)) ^ h).wrapping_mul(277_803_737);
    ((h >> 22) ^ h) as f32 * (1.0 / 4_294_967_296.0)
}

/// Appends full scalp hair cap + layered tangential strand cards + jaw-weighted beard locks.
pub fn append_hair_and_beard(body: &mut SkinnedBody, k: f32, spec: &HumanoidSpec, lod: u8) {
    let y0 = -0.90;
    let to_w = |lx: f32, ly: f32, lz: f32| Vec3::new(lx * k, y0 + (ly + 0.90) * k, lz * k);
    let fp = spec.face_params();
    let part_th = fp.hair_part;
    let hair_mat = PMAT_HAIR as u32;
    let segs = if lod == 0 { 5 } else { 3 };
    let seed = spec.seed.wrapping_add(199);

    if spec.helmet.is_none() && spec.hat.is_none() && spec.hair != HairStyle::Bald {
        // Solid close-fitting scalp cap eliminates 100% of bare crown gaps!
        push_hair_cap(body, k, spec, lod);

        match spec.hair {
            HairStyle::Bald => {}
            HairStyle::Short => {
                let count = if lod == 0 { 22 } else { 12 };
                for i in 0..count {
                    let th = -PI + (i as f32 / count as f32) * TAU;
                    let ath = th.abs();
                    let y_root = if ath < 0.95 { 0.840 } else { 0.822 + rng(seed, i) * 0.018 };
                    let radial = Vec3::new(sin(th), 0.14, -cos(th)).normalize();
                    let root = to_w(sin(th) * 0.075, y_root, -cos(th) * 0.092 + 0.012);
                    let side = Vec3::new(cos(th), 0.0, sin(th)).normalize();
                    let sweep = if th >= part_th { 0.32 } else { -0.32 };
                    let flow = if ath < 0.72 {
                        (side * sweep + Vec3::new(0.0, -0.78, -0.10)).normalize()
                    } else {
                        Vec3::new(sin(th) * 0.08, -0.96, 0.10).normalize()
                    };
                    let len = (if ath < 0.75 { 0.052 } else { 0.088 } + rng(seed, i + 40) * 0.016) * k;
                    let wid = (0.048 + rng(seed, i + 80) * 0.014) * k;
                    push_card(body, root, radial, flow, side, wid, len, 0.010 * k, 0.0, segs, B_HEAD, B_HEAD, 1.0, hair_mat);
                }
            }
            HairStyle::Long => {
                let count = if lod == 0 { 28 } else { 14 };
                for i in 0..count {
                    let frac = i as f32 / count as f32;
                    let th = 0.74 + frac * (TAU - 1.48);
                    let th_w = if th > PI { th - TAU } else { th };
                    let radial = Vec3::new(sin(th_w), 0.12, -cos(th_w)).normalize();
                    let root = to_w(sin(th_w) * 0.076, 0.848, -cos(th_w) * 0.094 + 0.012);
                    let side = Vec3::new(cos(th_w), 0.0, sin(th_w)).normalize();
                    let flow = Vec3::new(sin(th_w) * 0.16, -0.96, 0.16 + rng(seed, i + 15) * 0.08).normalize();
                    let len = (0.28 + rng(seed, i + 50) * 0.08) * k;
                    let wid = (0.058 + rng(seed, i + 90) * 0.018) * k;
                    push_card(body, root, radial, flow, side, wid, len, 0.018 * k, 0.006 * k, segs + 1, B_HEAD, B_HAIR, 0.24, hair_mat);
                }
                // Soft side-swept bangs draping cleanly from top crown over the hairline edge.
                for s in [-1.0f32, 1.0f32] {
                    for j in 0..3 {
                        let root = to_w(sin(part_th) * 0.02 + s * (0.012 + j as f32 * 0.014), 0.870, -0.022 - j as f32 * 0.012);
                        let out = Vec3::new(s * 0.32, 0.70, -0.64).normalize();
                        let flow = Vec3::new(s * 0.62, -0.74, -0.22).normalize();
                        let side = out.cross(flow).normalize_or(Vec3::Z);
                        push_card(body, root, out, flow, side, 0.056 * k, 0.140 * k, 0.018 * k, 0.0, segs, B_HEAD, B_HEAD, 1.0, hair_mat);
                    }
                }
            }
            HairStyle::Tail => {
                // Smooth tied ponytail hanging cleanly behind back crown (swings on B_HAIR!).
                let tie = to_w(0.0, 0.785, 0.108);
                let tail_cards = if lod == 0 { 12 } else { 6 };
                for i in 0..tail_cards {
                    let ang = (i as f32 / tail_cards as f32) * TAU;
                    let off = Vec3::new(cos(ang) * 0.014 * k, sin(ang) * 0.010 * k, 0.0);
                    let out = Vec3::new(cos(ang) * 0.45, 0.25, 0.86).normalize();
                    let flow = Vec3::new(cos(ang) * 0.14, -0.92, 0.34).normalize();
                    let side = out.cross(flow).normalize_or(Vec3::X);
                    let len = (0.26 + rng(seed, i + 120) * 0.06) * k;
                    push_card(body, tie + off, out, flow, side, 0.048 * k, len, 0.024 * k, 0.008 * k, segs + 1, B_HEAD, B_HAIR, 0.16, hair_mat);
                }
            }
            HairStyle::Curly => {
                // Soft rounded overlapping curl tufts hugging the cap cleanly (no spiky wedges!).
                let count = if lod == 0 { 26 } else { 14 };
                for i in 0..count {
                    let th = 0.60 + (i as f32 / count as f32) * (TAU - 1.20);
                    let th_w = if th > PI { th - TAU } else { th };
                    let radial = Vec3::new(sin(th_w), 0.22, -cos(th_w)).normalize();
                    let root = to_w(sin(th_w) * 0.072, 0.858 + rng(seed, i + 10) * 0.014, -cos(th_w) * 0.088 + 0.012);
                    let side = Vec3::new(cos(th_w), 0.0, sin(th_w)).normalize();
                    let flow = Vec3::new(sin(th_w) * 0.08, -0.98, 0.08).normalize();
                    let len = (0.095 + rng(seed, i + 40) * 0.026) * k;
                    push_card(body, root, radial, flow, side, 0.058 * k, len, 0.016 * k, 0.008 * k, segs, B_HEAD, B_HEAD, 1.0, hair_mat);
                }
            }
        }
    }

    // Sculpted jaw-weighted beard cards tucked snug onto the chin & jawline.
    match spec.beard {
        BeardStyle::None | BeardStyle::Stubble => {}
        BeardStyle::Mustache => {
            for s in [-1.0f32, 1.0f32] {
                let root = to_w(s * 0.012, 0.715, -0.092);
                let out = Vec3::new(s * 0.25, 0.0, -0.96).normalize();
                let flow = Vec3::new(s * 0.80, -0.56, 0.18).normalize();
                push_card(body, root, out, flow, Vec3::Y, 0.018 * k, 0.034 * k, 0.006 * k, 0.0, 3, B_JAW, B_JAW, 1.0, hair_mat);
            }
        }
        BeardStyle::Short | BeardStyle::Full => {
            let is_full = spec.beard == BeardStyle::Full;
            let n = if is_full { 11 } else { 7 };
            let len_base = if is_full { 0.096 } else { 0.044 };
            for i in 0..n {
                let frac = i as f32 / (n - 1).max(1) as f32;
                let th = -0.78 + frac * 1.56;
                let root = to_w(sin(th) * 0.048, 0.692 - (1.0 - th.abs() / 0.85) * 0.010, -cos(th) * 0.072 - 0.012);
                let out = Vec3::new(sin(th), -0.10, -cos(th)).normalize();
                let flow = Vec3::new(sin(th) * 0.12, -0.98, -0.10).normalize();
                let side = Vec3::new(cos(th), 0.0, sin(th)).normalize();
                let len = (len_base + (1.0 - th.abs()) * len_base * 0.28) * k;
                push_card(body, root, out, flow, side, 0.036 * k, len, 0.012 * k, if is_full { 0.004 * k } else { 0.0 }, 4, B_JAW, B_JAW, 1.0, hair_mat);
            }
        }
    }
}
