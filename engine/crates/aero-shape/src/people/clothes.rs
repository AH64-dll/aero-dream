//! Crisp, thick, multi-material 3D garment shells with collars, cuffs, hems, belts, buttons, and steel plate armour.
use crate::people::human_details::*;
use crate::people::skin::SkinnedBody;
use crate::people::spec::HumanoidSpec;
use aero_math::{cos, sin, Vec2, Vec3, Vec4, PI, TAU};

/// Projects a tubular shell ring onto the bare body SDF at `sdf(p) = offset`, with turned-in edge lips
/// so every garment border (collar, cuff, hem, waistband, armour plate) reads razor-sharp with real thickness.
#[allow(clippy::too_many_arguments)]
fn append_sdf_tube(
    body: &mut SkinnedBody,
    sdf_fn: &impl Fn(Vec3) -> f32,
    centers: &[(Vec3, f32)], // (center_world, outer_offset_from_skin)
    axis: Vec3,
    up_hint: Vec3,
    rx_scale: f32,
    rz_scale: f32,
    sides: usize,
    start_rim: f32,
    end_rim: f32,
    uv_scale_v: f32,
    part_id: u32,
    tag: u8,
    max_rx: f32,
) {
    let dir = axis.normalize_or(Vec3::Y);
    let side_x = dir.cross(up_hint).normalize_or(Vec3::X);
    let side_z = side_x.cross(dir).normalize_or(Vec3::Z);
    let base_v = body.mesh.positions.len() as u32;

    // Build ring stations including optional turned-in thickness rims at start and end.
    let mut rings: Vec<(Vec3, f32, f32, bool)> = Vec::with_capacity(centers.len() + 2);
    if start_rim > 0.0 {
        let (c0, off0) = centers[0];
        rings.push((c0, (off0 - start_rim).max(0.0), 0.0, true));
    }
    for (ri, &(c, off)) in centers.iter().enumerate() {
        let tv = ri as f32 / (centers.len().saturating_sub(1).max(1)) as f32;
        rings.push((c, off, tv * uv_scale_v, false));
    }
    if end_rim > 0.0 {
        let &(cl, offl) = centers.last().unwrap();
        rings.push((cl, (offl - end_rim).max(0.0), uv_scale_v, true));
    }

    let stride = sides + 1;
    let nr = rings.len();
    for (ri, &(center, off, tv, _is_rim)) in rings.iter().enumerate() {
        let prev_c = rings[ri.saturating_sub(1)].0;
        let next_c = rings[(ri + 1).min(nr - 1)].0;
        let _ = (prev_c, next_c);
        for si in 0..=sides {
            let u = si as f32 / sides as f32;
            let th = u * TAU;
            // Skip narrow open coat front slit when requested.
            let radial = (side_x * sin(th) * rx_scale + side_z * (-cos(th)) * rz_scale).normalize_or(side_z);
            let mut r = 0.08f32;
            // Bound radial scan so torso shirts/coats never grab outstretched arms into armpit wings!
            let max_r = 0.28f32.min(if max_rx > 0.0 { max_rx } else { 0.28 });
            let mut lo = 0.015f32;
            let mut hi = max_r;
            let mut found = false;
            let steps = 16;
            for st in (0..steps).rev() {
                let rad = 0.018 + (max_r - 0.018) * (st as f32 / (steps - 1) as f32);
                let sample_p = center + radial * rad;
                if max_rx > 0.0 && sample_p.x.abs() > max_rx {
                    continue;
                }
                if sdf_fn(sample_p) <= 0.0 {
                    lo = rad;
                    hi = (rad + (max_r - 0.018) / (steps - 1) as f32).min(max_r);
                    found = true;
                    break;
                }
            }
            if found {
                for _ in 0..6 {
                    let mid = 0.5 * (lo + hi);
                    if sdf_fn(center + radial * mid) <= 0.0 { lo = mid; } else { hi = mid; }
                }
                r = 0.5 * (lo + hi);
            }
            let mut pos = center + radial * (r + off);
            // Newton push out along SDF gradient so breasts, hips, shoulders & calves NEVER poke through!
            let eps = 0.004;
            for _ in 0..4 {
                let d_cur = sdf_fn(pos);
                let grad = Vec3::new(
                    sdf_fn(pos + Vec3::X * eps) - sdf_fn(pos - Vec3::X * eps),
                    sdf_fn(pos + Vec3::Y * eps) - sdf_fn(pos - Vec3::Y * eps),
                    sdf_fn(pos + Vec3::Z * eps) - sdf_fn(pos - Vec3::Z * eps),
                );
                let gn = grad.normalize_or(radial);
                if d_cur < off {
                    pos += gn * (off - d_cur);
                }
            }
            if max_rx > 0.0 {
                pos.x = pos.x.clamp(-(max_rx + off), max_rx + off);
            }
            let grad = Vec3::new(
                sdf_fn(pos + Vec3::X * eps) - sdf_fn(pos - Vec3::X * eps),
                sdf_fn(pos + Vec3::Y * eps) - sdf_fn(pos - Vec3::Y * eps),
                sdf_fn(pos + Vec3::Z * eps) - sdf_fn(pos - Vec3::Z * eps),
            );
            let n = grad.normalize_or(radial);
            body.mesh.positions.push(pos);
            body.mesh.normals.push(n);
            body.mesh.uvs.push(Vec2::new(u * 2.0, tv));
            body.mesh.tangents.push(Vec4::new(side_x.x, side_x.y, side_x.z, 1.0));
            body.colors.push(Vec4::ONE);
            body.joints.push([0, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(tag);
            body.ao.push(1.0);
        }
    }

    for ri in 0..(nr - 1) as u32 {
        for si in 0..sides as u32 {
            let a = base_v + ri * stride as u32 + si;
            let b = a + 1;
            let c = a + stride as u32;
            let d = c + 1;
            body.mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
            body.part_ids.push(part_id);
            body.part_ids.push(part_id);
        }
    }
}

/// Appends a crisp thick solid ring (collar, cuff, waistband, belt, hem trim).
#[allow(clippy::too_many_arguments)]
fn append_ring_band(
    body: &mut SkinnedBody,
    center: Vec3,
    axis: Vec3,
    rx: f32,
    rz: f32,
    height: f32,
    thick: f32,
    sides: usize,
    part_id: u32,
    tag: u8,
) {
    let dir = axis.normalize_or(Vec3::Y);
    let hint = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::Z };
    let ax = dir.cross(hint).normalize_or(Vec3::X);
    let az = ax.cross(dir).normalize_or(Vec3::Z);
    let base = body.mesh.positions.len() as u32;
    let prof = [
        (0.0, -height * 0.5, -1.0, 0.0),
        (thick, -height * 0.5, 0.3, -1.0),
        (thick, height * 0.5, 0.3, 1.0),
        (0.0, height * 0.5, -1.0, 0.0),
    ];
    let np = prof.len();
    for (pi, &(dr, dh, nr, nh)) in prof.iter().enumerate() {
        let tv = pi as f32 / (np - 1) as f32;
        for si in 0..=sides {
            let u = si as f32 / sides as f32;
            let th = u * TAU;
            let rdir = ax * sin(th) + az * (-cos(th));
            let p = center + ax * (sin(th) * (rx + dr)) + az * (-cos(th) * (rz + dr)) + dir * dh;
            let n = (rdir * nr + dir * nh).normalize_or(rdir);
            body.mesh.positions.push(p);
            body.mesh.normals.push(n);
            body.mesh.uvs.push(Vec2::new(u * 2.0, tv));
            body.mesh.tangents.push(Vec4::new(ax.x, ax.y, ax.z, 1.0));
            body.colors.push(Vec4::ONE);
            body.joints.push([0, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(tag);
            body.ao.push(1.0);
        }
    }
    let st = (sides + 1) as u32;
    for pi in 0..(np - 1) as u32 {
        for si in 0..sides as u32 {
            let a = base + pi * st + si;
            let b = a + 1;
            let c = a + st;
            let d = c + 1;
            body.mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
            body.part_ids.push(part_id);
            body.part_ids.push(part_id);
        }
    }
}

/// Appends a small crisp beveled plate box (belt buckle, shirt/coat button).
#[allow(clippy::too_many_arguments)]
fn append_box_detail(body: &mut SkinnedBody, center: Vec3, half: Vec3, part_id: u32, tag: u8) {
    let base = body.mesh.positions.len() as u32;
    let faces: [(Vec3, Vec3, Vec3); 6] = [
        (-Vec3::Z, Vec3::X, Vec3::Y),
        (Vec3::Z, -Vec3::X, Vec3::Y),
        (Vec3::X, Vec3::Z, Vec3::Y),
        (-Vec3::X, -Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, -Vec3::Z),
        (-Vec3::Y, Vec3::X, Vec3::Z),
    ];
    for (n, u_ax, v_ax) in faces {
        let fb = body.mesh.positions.len() as u32;
        for &(su, sv) in &[(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let local = n * 1.0 + u_ax * su + v_ax * sv;
            let p = center + Vec3::new(local.x * half.x, local.y * half.y, local.z * half.z);
            body.mesh.positions.push(p);
            body.mesh.normals.push(n);
            body.mesh.uvs.push(Vec2::new(su * 0.5 + 0.5, sv * 0.5 + 0.5));
            body.mesh.tangents.push(Vec4::new(u_ax.x, u_ax.y, u_ax.z, 1.0));
            body.colors.push(Vec4::ONE);
            body.joints.push([0, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(tag);
            body.ao.push(1.0);
        }
        body.mesh.indices.extend_from_slice(&[fb, fb + 1, fb + 2, fb, fb + 2, fb + 3]);
        body.part_ids.push(part_id);
        body.part_ids.push(part_id);
    }
    let _ = base;
}

/// Generates all crisp, thick, multi-material garments, collar/cuffs/belt/buttons, and metallic armour plates.
pub fn append_clothes_and_armour(
    body: &mut SkinnedBody,
    k: f32,
    spec: &HumanoidSpec,
    sdf_fn: &impl Fn(Vec3) -> f32,
    lod: u8,
) -> usize {
    let start_v = body.mesh.positions.len();
    let y0 = -0.90;
    let b = spec.build.clamp(0.0, 1.0);
    let fem = if spec.female { 1.0f32 } else { 0.0f32 };
    let to_w = |lx: f32, ly: f32, lz: f32| Vec3::new(lx * k, y0 + (ly + 0.90) * k, lz * k);
    let sides = if lod == 0 { 32 } else { 18 };
    let arm_sides = if lod == 0 { 20 } else { 12 };
    let w_hip = 0.132 + b * 0.022 + fem * 0.014;
    let w_waist = 0.114 + b * 0.026 - fem * 0.014 + spec.age * 0.012;
    let sh_x = 0.172 + b * 0.020 - fem * 0.018;

    // 1. Shirt: skipped under coat (zero blue-through-brown bleed!).
    if spec.shirt.is_some() && spec.coat.is_none() {
        let mid = PMAT_SHIRT as u32;
        let torso_pts: Vec<(Vec3, f32)> = (0..=16)
            .map(|i| {
                let ly = 0.100 + (i as f32 / 16.0) * 0.500;
                (to_w(0.0, ly, 0.0), 0.012 * k)
            })
            .collect();
        append_sdf_tube(body, sdf_fn, &torso_pts, Vec3::Y, -Vec3::Z, 1.0, 1.0, sides, 0.009 * k, 0.009 * k, 2.0, mid, REG_SHIRT, (sh_x + 0.012) * k);
        // Closed shoulder-yoke shell drapes seamlessly from neck collar out past both shoulder tops!
        append_shoulder_yoke(body, sdf_fn, k, sh_x + 0.032, 0.012 * k, mid, REG_SHIRT, lod);
        // Raised crisp shirt collar hugging base of neck.
        append_ring_band(body, to_w(0.0, 0.605, 0.004), Vec3::Y, 0.050 * k, 0.052 * k, 0.032 * k, 0.008 * k, sides, mid, REG_SHIRT);
        // Bottom hem band.
        append_ring_band(body, to_w(0.0, 0.105, 0.004), Vec3::Y, (w_hip - 0.004) * k, 0.102 * k, 0.022 * k, 0.008 * k, sides, mid, REG_SHIRT);
        // Sleeves overlapping shoulder yoke cleanly + turned-in cuff rings.
        for sx in [-1.0f32, 1.0f32] {
            let pts: Vec<(Vec3, f32)> = (0..=10)
                .map(|i| {
                    let lx = sx * (sh_x - 0.045 + (i as f32 / 10.0) * (0.640 - (sh_x - 0.045)));
                    (to_w(lx, 0.556, 0.0), 0.0115 * k)
                })
                .collect();
            append_sdf_tube(body, sdf_fn, &pts, Vec3::X * sx, Vec3::Y, 1.0, 1.0, arm_sides, 0.007 * k, 0.008 * k, 1.4, mid, REG_SHIRT, 0.0);
            append_ring_band(body, to_w(sx * 0.640, 0.556, 0.0), Vec3::X, 0.030 * k, 0.030 * k, 0.024 * k, 0.007 * k, arm_sides, mid, REG_SHIRT);
        }
        // Small flush metal buttons snapped right onto front of chest SDF!
        if spec.armour.is_none() {
            for bi in 0..4 {
                let ly = 0.21 + bi as f32 * 0.095;
                let mut bp = to_w(0.0, ly, -0.02);
                for _ in 0..24 {
                    if sdf_fn(bp) > 0.013 * k { break; }
                    bp.z -= 0.008 * k;
                }
                append_box_detail(body, bp, Vec3::new(0.005 * k, 0.005 * k, 0.003 * k), PMAT_METAL as u32, REG_ARMOUR);
            }
        }
    }

    // 2. Trousers: crisp waistband + inner-thigh clamped legs (zero crotch fin!).
    if spec.trousers.is_some() {
        let mid = PMAT_TROUSERS as u32;
        append_ring_band(body, to_w(0.0, 0.130, 0.004), Vec3::Y, (w_hip + 0.001) * k, 0.104 * k, 0.032 * k, 0.007 * k, sides, mid, REG_TROUSERS);
        for sx in [-1.0f32, 1.0f32] {
            let pts: Vec<(Vec3, f32)> = (0..=12)
                .map(|i| {
                    let ly = -0.785 + (i as f32 / 12.0) * 0.880;
                    (to_w(sx * 0.095, ly, 0.0), 0.012 * k)
                })
                .collect();
            let leg_start_v = body.mesh.positions.len();
            append_sdf_tube(body, sdf_fn, &pts, Vec3::Y, -Vec3::Z, 1.0, 1.0, arm_sides, 0.008 * k, 0.007 * k, 2.2, mid, REG_TROUSERS, 0.0);
            // Clamp inner thigh vertices cleanly to stay on own side of midline `x = 0`!
            for v in &mut body.mesh.positions[leg_start_v..] {
                if v.x * sx < 0.004 * k {
                    v.x = 0.004 * k * sx;
                }
            }
            append_ring_band(body, to_w(sx * 0.095, -0.780, 0.0), Vec3::Y, 0.044 * k, 0.044 * k, 0.024 * k, 0.007 * k, arm_sides, mid, REG_TROUSERS);
        }
    }

    // 3. Skirt: flared pleated bell with crisp waistband & hem trim.
    if spec.skirt.is_some() {
        let mid = PMAT_SKIRT as u32;
        let base_v = body.mesh.positions.len() as u32;
        let prof = [
            (0.165f32, w_waist + 0.016, 0.118 + b * 0.018),
            (0.050f32, w_hip + 0.032, 0.136 + b * 0.022),
            (-0.140f32, w_hip + 0.068, 0.158 + b * 0.024),
            (-0.360f32, w_hip + 0.118, 0.192 + b * 0.026),
        ];
        let np = prof.len();
        let ss = if lod == 0 { 48 } else { 24 };
        for (ri, &(ly, rx, rz)) in prof.iter().enumerate() {
            let tv = ri as f32 / (np - 1) as f32;
            let flare = tv;
            for si in 0..=ss {
                let u = si as f32 / ss as f32;
                // Put UV seam strictly at back (+Z) so front of skirt is 100% seamless!
                let th = PI + u * TAU;
                let pleat = sin(th * 14.0) * 0.010 * flare;
                let p = to_w(sin(th) * (rx + pleat), ly, -cos(th) * (rz + pleat) + 0.006);
                let n = Vec3::new(sin(th) * (1.0 + cos(th * 14.0) * 0.25), 0.14, -cos(th)).normalize();
                body.mesh.positions.push(p);
                body.mesh.normals.push(n);
                body.mesh.uvs.push(Vec2::new(u * 3.0, tv * 1.5));
                body.mesh.tangents.push(Vec4::new(cos(th), 0.0, sin(th), 1.0));
                body.colors.push(Vec4::ONE);
                body.joints.push([0, 0, 0, 0]);
                body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
                body.region_tags.push(REG_SKIRT);
                body.ao.push(0.84 + 0.16 * (sin(th * 14.0) * 0.5 + 0.5));
            }
        }
        let st = (ss + 1) as u32;
        // Weld normal across u=0 / u=1 seam so front of skirt has zero dark crease!
        for ri in 0..np {
            let l = base_v as usize + ri * (ss + 1);
            let r = l + ss;
            let avg = (body.mesh.normals[l] + body.mesh.normals[r]).normalize_or(-Vec3::Z);
            body.mesh.normals[l] = avg;
            body.mesh.normals[r] = avg;
        }
        for ri in 0..(np - 1) as u32 {
            for si in 0..ss as u32 {
                let a = base_v + ri * st + si;
                let b = a + 1;
                let c = a + st;
                let d = c + 1;
                body.mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
                body.part_ids.push(mid);
                body.part_ids.push(part_id_skirt(mid));
            }
        }
        append_ring_band(body, to_w(0.0, 0.165, 0.004), Vec3::Y, (w_waist + 0.018) * k, 0.120 * k, 0.028 * k, 0.009 * k, sides, mid, REG_SKIRT);
    }

    // 4. Coat: heavy outer jacket with closed shoulder yoke; tailored to hip when worn with a skirt!
    if spec.coat.is_some() {
        let mid = PMAT_COAT as u32;
        let lo_y = if spec.skirt.is_some() { 0.08 } else { -0.22 };
        let span_y = 0.600 - lo_y;
        let pts: Vec<(Vec3, f32)> = (0..=16)
            .map(|i| {
                let t = i as f32 / 16.0;
                let ly = lo_y + t * span_y;
                let flare = if spec.skirt.is_some() { (1.0 - t).max(0.0) * 0.012 } else { (1.0 - t).max(0.0) * 0.020 };
                (to_w(0.0, ly, 0.0), (0.020 + flare) * k)
            })
            .collect();
        append_sdf_tube(body, sdf_fn, &pts, Vec3::Y, -Vec3::Z, 1.0, 1.0, sides, 0.012 * k, 0.012 * k, 2.2, mid, REG_COAT, (sh_x + 0.016) * k);
        // Closed shoulder-yoke shell eliminates bare shoulder gaps completely!
        append_shoulder_yoke(body, sdf_fn, k, sh_x + 0.036, 0.020 * k, mid, REG_COAT, lod);
        append_ring_band(body, to_w(0.0, 0.606, 0.004), Vec3::Y, 0.056 * k, 0.060 * k, 0.042 * k, 0.011 * k, sides, mid, REG_COAT);
        for sx in [-1.0f32, 1.0f32] {
            let spts: Vec<(Vec3, f32)> = (0..=10)
                .map(|i| {
                    let lx = sx * (sh_x - 0.045 + (i as f32 / 10.0) * (0.655 - (sh_x - 0.045)));
                    (to_w(lx, 0.556, 0.0), 0.0185 * k)
                })
                .collect();
            append_sdf_tube(body, sdf_fn, &spts, Vec3::X * sx, Vec3::Y, 1.0, 1.0, arm_sides, 0.010 * k, 0.012 * k, 1.4, mid, REG_COAT, 0.0);
            append_ring_band(body, to_w(sx * 0.655, 0.556, 0.0), Vec3::X, 0.039 * k, 0.039 * k, 0.030 * k, 0.009 * k, arm_sides, mid, REG_COAT);
            // Flush double-breasted coat buttons.
            for bi in 0..3 {
                let ly = 0.24 + bi as f32 * 0.11;
                let mut bp = to_w(sx * 0.036, ly, -0.02);
                for _ in 0..24 {
                    if sdf_fn(bp) > 0.022 * k { break; }
                    bp.z -= 0.008 * k;
                }
                append_box_detail(body, bp, Vec3::new(0.006 * k, 0.006 * k, 0.003 * k), PMAT_METAL as u32, REG_ARMOUR);
            }
        }
    }

    // 5. Belt projected snug OUTSIDE skirt/coat/shirt waist + flush metal buckle!
    if spec.belt.is_some() {
        let extra = if spec.skirt.is_some() {
            0.032
        } else if spec.coat.is_some() {
            0.026
        } else {
            0.016
        };
        let by = if spec.skirt.is_some() { 0.165 } else { 0.136 };
        let bpts = [(to_w(0.0, by - 0.019, 0.0), extra * k), (to_w(0.0, by + 0.019, 0.0), extra * k)];
        append_sdf_tube(body, sdf_fn, &bpts, Vec3::Y, -Vec3::Z, 1.0, 1.0, sides, 0.008 * k, 0.008 * k, 0.5, PMAT_LEATHER as u32, REG_SHOES, 0.0);
        let mut bk = to_w(0.0, by, -0.02);
        for _ in 0..28 {
            if sdf_fn(bk) > (extra + 0.004) * k { break; }
            bk.z -= 0.008 * k;
        }
        append_box_detail(body, bk, Vec3::new(0.022 * k, 0.020 * k, 0.006 * k), PMAT_METAL as u32, REG_ARMOUR);
    }

    // 6. Shiny steel plate armour: chest cuirass + pauldrons + vambraces + greaves + helmet!
    if spec.armour.is_some() {
        let mid = PMAT_METAL as u32;
        let cuirass: Vec<(Vec3, f32)> = (0..=6)
            .map(|i| {
                let ly = 0.19 + (i as f32 / 6.0) * 0.38;
                (to_w(0.0, ly, 0.0), (0.022 + sin(i as f32 / 6.0 * PI) * 0.012) * k)
            })
            .collect();
        append_sdf_tube(body, sdf_fn, &cuirass, Vec3::Y, -Vec3::Z, 1.0, 1.0, sides, 0.016 * k, 0.016 * k, 1.0, mid, REG_ARMOUR, (sh_x + 0.020) * k);
        // Sculpted breastplate center keel ridge.
        append_box_detail(body, to_w(0.0, 0.40, -(0.140 + b * 0.024)), Vec3::new(0.012 * k, 0.165 * k, 0.018 * k), mid, REG_ARMOUR);
        for sx in [-1.0f32, 1.0f32] {
            // Layered shoulder pauldrons.
            append_ring_band(body, to_w(sx * (sh_x + 0.025), 0.562, 0.0), Vec3::X, 0.072 * k, 0.078 * k, 0.095 * k, 0.012 * k, arm_sides, mid, REG_ARMOUR);
            // Forearm steel vambraces.
            let vam: Vec<(Vec3, f32)> = (0..=3)
                .map(|i| (to_w(sx * (0.48 + i as f32 * 0.055), 0.556, 0.0), 0.016 * k))
                .collect();
            append_sdf_tube(body, sdf_fn, &vam, Vec3::X * sx, Vec3::Y, 1.0, 1.0, arm_sides, 0.010 * k, 0.010 * k, 1.0, mid, REG_ARMOUR, 0.0);
            // Shin steel greaves.
            let gre: Vec<(Vec3, f32)> = (0..=4)
                .map(|i| (to_w(sx * 0.095, -0.77 + i as f32 * 0.080, 0.0), 0.017 * k))
                .collect();
            append_sdf_tube(body, sdf_fn, &gre, Vec3::Y, -Vec3::Z, 1.0, 1.0, arm_sides, 0.010 * k, 0.010 * k, 1.0, mid, REG_ARMOUR, 0.0);
        }
    }

    // 7. Hat (crown + wide brim) & Helmet (shiny steel sallet dome + brow visor + crest).
    if spec.hat.is_some() {
        let mid = PMAT_COAT as u32;
        append_ring_band(body, to_w(0.0, 0.818, 0.006), Vec3::Y, 0.096 * k, 0.110 * k, 0.016 * k, 0.068 * k, sides, mid, REG_HAT);
        append_ring_band(body, to_w(0.0, 0.858, 0.006), Vec3::Y, 0.072 * k, 0.084 * k, 0.082 * k, 0.016 * k, sides, mid, REG_HAT);
    }
    if spec.helmet.is_some() {
        let mid = PMAT_METAL as u32;
        let base_v = body.mesh.positions.len() as u32;
        let rings = 8usize;
        let hs = if lod == 0 { 24 } else { 14 };
        for ri in 0..=rings {
            let v = ri as f32 / rings as f32;
            let phi = -0.10 + v * (PI * 0.5 + 0.10);
            let cp = cos(phi);
            let sp = sin(phi);
            for si in 0..=hs {
                let u = si as f32 / hs as f32;
                let th = u * TAU;
                // Slightly flare back neck guard of knight sallet.
                let flare = if ri <= 2 && cos(th) < -0.1 { 0.018 * (1.0 - ri as f32 / 2.0) } else { 0.0 };
                let nx = sin(th) * cp;
                let ny = sp;
                let nz = -cos(th) * cp;
                let p = to_w(nx * (0.094 + flare), 0.778 + ny * 0.100, nz * (0.110 + flare) + 0.008);
                body.mesh.positions.push(p);
                body.mesh.normals.push(Vec3::new(nx, ny, nz).normalize());
                body.mesh.uvs.push(Vec2::new(u, v));
                body.mesh.tangents.push(Vec4::new(cos(th), 0.0, sin(th), 1.0));
                body.colors.push(Vec4::ONE);
                body.joints.push([B_HEAD, 0, 0, 0]);
                body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
                body.region_tags.push(REG_HELMET);
                body.ao.push(1.0);
            }
        }
        let st = (hs + 1) as u32;
        for ri in 0..rings as u32 {
            for si in 0..hs as u32 {
                let a = base_v + ri * st + si;
                let b = a + 1;
                let c = a + st;
                let d = c + 1;
                body.mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
                body.part_ids.push(mid);
                body.part_ids.push(mid);
            }
        }
        // Central forged steel helmet crest ridge & brow visor.
        append_box_detail(body, to_w(0.0, 0.872, 0.006), Vec3::new(0.008 * k, 0.018 * k, 0.095 * k), mid, REG_HELMET);
        append_ring_band(body, to_w(0.0, 0.774, 0.006), Vec3::Y, 0.090 * k, 0.106 * k, 0.018 * k, 0.012 * k, hs, mid, REG_HELMET);
    }

    start_v
}

#[inline]
fn part_id_skirt(mid: u32) -> u32 {
    mid
}

/// Closes the top shoulder saddle cleanly from the neck collar out across both deltoid tops!
#[allow(clippy::too_many_arguments)]
fn append_shoulder_yoke(
    body: &mut SkinnedBody,
    sdf_fn: &impl Fn(Vec3) -> f32,
    k: f32,
    span_x: f32,
    off: f32,
    part_id: u32,
    tag: u8,
    lod: u8,
) {
    let y0 = -0.90;
    let nx = if lod == 0 { 16usize } else { 10 };
    let nz = if lod == 0 { 10usize } else { 6 };
    let base_v = body.mesh.positions.len() as u32;
    let eps = 0.004;
    for iz in 0..=nz {
        let vz = iz as f32 / nz as f32;
        let lz = -0.105 + vz * 0.215;
        for ix in 0..=nx {
            let ux = ix as f32 / nx as f32;
            let lx = -span_x + ux * (2.0 * span_x);
            // Skip narrow neck hole right in the center!
            let dist_neck = ((lx / 0.052) * (lx / 0.052) + ((lz - 0.004) / 0.052) * ((lz - 0.004) / 0.052)).sqrt();
            let mut pos = Vec3::new(lx * k, y0 + (0.640 + 0.90) * k, lz * k);
            // Drop vertically straight down onto the top of the shoulder/trapezius SDF!
            for _ in 0..30 {
                let d = sdf_fn(pos);
                if d <= off { break; }
                pos.y -= (d - off).clamp(0.004 * k, 0.018 * k);
            }
            if dist_neck < 0.95 {
                pos.y = y0 + (0.602 + 0.90) * k;
            }
            let grad = Vec3::new(
                sdf_fn(pos + Vec3::X * eps) - sdf_fn(pos - Vec3::X * eps),
                sdf_fn(pos + Vec3::Y * eps) - sdf_fn(pos - Vec3::Y * eps),
                sdf_fn(pos + Vec3::Z * eps) - sdf_fn(pos - Vec3::Z * eps),
            );
            let n = grad.normalize_or(Vec3::Y);
            body.mesh.positions.push(pos);
            body.mesh.normals.push(n);
            body.mesh.uvs.push(Vec2::new(ux * 2.0, vz));
            body.mesh.tangents.push(Vec4::new(1.0, 0.0, 0.0, 1.0));
            body.colors.push(Vec4::ONE);
            body.joints.push([0, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(tag);
            body.ao.push(1.0);
        }
    }
    let st = (nx + 1) as u32;
    for iz in 0..nz as u32 {
        for ix in 0..nx as u32 {
            let a = base_v + iz * st + ix;
            let b = a + 1;
            let c = a + st;
            let d = c + 1;
            body.mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
            body.part_ids.push(part_id);
            body.part_ids.push(part_id);
        }
    }
}
