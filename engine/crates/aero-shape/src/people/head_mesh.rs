//! Clean, symmetric, high-resolution parametric human head mesh with exact UV alignment to `tex_head.rs`.
//! Replaces coarse Marching Tetrahedra on the head so eyes, eyelids, nose, lips, cheeks, jaw, and ears are crisp.
use crate::people::human_details::{B_HEAD, B_JAW, PMAT_HEAD, REG_SKIN};
use crate::people::skin::SkinnedBody;
use crate::people::spec::HumanoidSpec;
use aero_math::{cos, sin, Vec2, Vec3, Vec4, PI};

pub const HEAD_CENTER_Y: f32 = 0.760;
/// Eye landmarks shared between `head_mesh.rs`, `human_details.rs`, and `tex_head.rs`.
pub const EYE_THETA_BASE: f32 = 0.42; // radians from -Z midline (~24°)
pub const EYE_LY_OFFSET: f32 = -0.004; // relative to HEAD_CENTER_Y

/// Maps parametric `(u, v)` directly to head face coordinates `(theta, phi)`.
/// `u = 0.5` is dead center front (`-Z`), `u = 0`/`1` is back (`+Z`, hidden inside hair).
/// `v = 0` is base of neck (`ly = 0.605`), `v = 1` is crown (`ly = 0.878`).
#[inline]
pub fn head_theta_from_u(u: f32) -> f32 {
    let du = (u - 0.5) * 2.0;
    let sign = if du < 0.0 { -1.0 } else { 1.0 };
    let w = du.abs().clamp(0.0, 1.0);
    // Concave warp puts ~64% of horizontal pixels across the front face [-65°..+65°].
    let disc = (1.34 * 1.34 - 4.0 * 0.34 * w).max(0.0).sqrt();
    sign * ((1.34 - disc) / (2.0 * 0.34)).clamp(0.0, 1.0) * PI
}

#[inline]
fn gauss(x: f32, sigma: f32) -> f32 {
    let t = x / sigma.max(1e-5);
    aero_math::exp(-0.5 * t * t)
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth continuous egg/oval skull profile (zero peanut temple pinch or boxy jaw corner).
fn eval_head_surface(th: f32, v: f32, spec: &HumanoidSpec) -> (Vec3, f32) {
    let fp = spec.face_params();
    let fem = if spec.female { 1.0f32 } else { 0.0f32 };
    let ath = th.abs();

    // v=0 base of neck (0.605), v=0.22 chin (0.665), v=0.55 eyes (0.756), v=1.0 crown (0.878).
    let ly = 0.605 + v * 0.273;

    let neck_to_head = smoothstep(0.14, 0.30, v);
    let rx_neck = 0.042 + spec.build * 0.004;
    let rz_neck = 0.043 + spec.build * 0.004;

    // Smooth single-arc cranium dome spanning chin (0.20) -> cheeks (0.50) -> temples (0.72) -> crown (1.0).
    let u_h = ((v - 0.16) / 0.84).clamp(0.0, 1.0);
    // Smooth oval tapering softly at both chin and crown with NO piecewise `.max()` kink!
    let oval = (1.0 - (u_h * 2.0 - 1.0) * (u_h * 2.0 - 1.0)).max(0.0).sqrt();
    let upper_full = smoothstep(0.32, 0.82, v);
    let base_rx = (0.056 * fp.jaw_width.clamp(0.90, 1.08)) * (1.0 - upper_full)
        + 0.078 * upper_full;
    let rx_head = base_rx * oval * (0.94 + 0.10 * smoothstep(0.35, 0.72, v));
    let rz_head = (0.095 - fem * 0.002) * oval * (0.92 + 0.10 * smoothstep(0.25, 0.65, v));

    let mut rx = rx_neck + (rx_head - rx_neck) * neck_to_head;
    let mut rz = rz_neck + (rz_head - rz_neck) * neck_to_head;

    // Keep occiput (back of skull) rounded and full.
    let back_cranium = smoothstep(0.85, 2.2, ath) * smoothstep(0.18, 0.48, v) * smoothstep(0.96, 0.60, v);
    rz += back_cranium * 0.011;

    // Smooth chin projection, gentle zygomatic cheeks, soft brow ridge.
    let chin_fwd = gauss(v - 0.245, 0.052) * gauss(ath, 0.48) * (0.018 + (fp.chin_len - 1.0) * 0.005);
    let cheek_push = gauss(v - 0.465, 0.058) * gauss(ath - 0.68, 0.30) * (0.006 * fp.cheek_width);
    let brow_push = gauss(v - 0.625, 0.028) * gauss(ath, 0.70) * (0.005 + (1.0 - fem) * 0.003);

    // Sculpted nose bridge, tip, and soft alar wings.
    let n_len = (fp.nose_len - 1.0) * 0.020;
    let n_w = 0.145 * fp.nose_width;
    let nose_mask_y = smoothstep(0.415 - n_len, 0.460 - n_len, v) * smoothstep(0.625, 0.560, v);
    let nose_t = ((0.615 - v) / (0.175 + n_len).max(0.05)).clamp(0.0, 1.0);
    let nose_bridge = nose_mask_y * gauss(ath, n_w * 0.65) * (0.009 + 0.017 * nose_t);
    let nose_tip = gauss(v - (0.448 - n_len * 0.5), 0.022) * gauss(ath, n_w * 0.85) * 0.012;
    let nose_wings = gauss(v - (0.435 - n_len * 0.5), 0.018) * gauss(ath - n_w * 0.92, 0.065) * 0.0065;

    // Sculpted lips with soft mouth crease.
    let lip_y = 0.352;
    let lip_w = 0.24 * fp.lip_width;
    let lip_f = fp.lip_full;
    let lip_env_x = gauss(ath, lip_w);
    let up_lip = gauss(v - (lip_y + 0.015), 0.011) * lip_env_x * 0.0072 * lip_f;
    let lo_lip = gauss(v - (lip_y - 0.016), 0.013) * lip_env_x * 0.0082 * lip_f;
    let lip_crease = -gauss(v - lip_y, 0.0045) * lip_env_x * 0.0042;

    // Gentle orbital socket bed + sculpted upper/lower eyelid hoods hugging the eyeball.
    let eye_th = EYE_THETA_BASE * fp.eye_space;
    let eye_v = 0.552;
    let eye_rx = 0.165 * fp.eye_size;
    let eye_rv = 0.042 * fp.eye_size;
    let sock_d = gauss(ath - eye_th, eye_rx * 0.85) * gauss(v - eye_v, eye_rv * 0.95);
    let sock_in = -sock_d * 0.0085;
    let lid_rim_up = gauss(ath - eye_th, eye_rx * 0.98) * gauss(v - (eye_v + eye_rv * 0.80), 0.012) * 0.0052;
    let lid_rim_lo = gauss(ath - eye_th, eye_rx * 0.92) * gauss(v - (eye_v - eye_rv * 0.80), 0.011) * 0.0038;

    // Sculpted ears flush at side of head (`theta = ±89°`).
    let ear_push = gauss(ath - 1.56, 0.10) * gauss(v - 0.525, 0.068) * 0.017;
    let ear_cup = -gauss(ath - 1.54, 0.045) * gauss(v - 0.520, 0.036) * 0.007;

    let base_cap = smoothstep(0.0, 0.06, v);
    rx *= 0.88 + 0.12 * base_cap;
    rz *= 0.88 + 0.12 * base_cap;

    let z_shift = 0.012 * neck_to_head;
    let total_front = chin_fwd + brow_push + nose_bridge + nose_tip + nose_wings
        + up_lip + lo_lip + lip_crease + sock_in + lid_rim_up + lid_rim_lo;
    let mut x = sin(th) * rx;
    let mut z = -cos(th) * rz + z_shift;

    // Push front facial features forward along -Z (with slight radial fan for cheeks/ears).
    let radial_push = cheek_push + ear_push + ear_cup;
    x += sin(th) * radial_push;
    z += -cos(th) * (radial_push + total_front * smoothstep(1.35, 0.0, ath));

    // Close tiny pole at top crown (`v == 1.0`).
    if v >= 0.999 {
        x = 0.0;
        z = z_shift;
    }

    // Soft jaw weight below mouth/chin so speech moves the chin & beard smoothly.
    let jaw_w = if v > 0.14 && v < 0.345 && ath < 0.95 {
        smoothstep(0.14, 0.22, v) * smoothstep(0.345, 0.26, v) * smoothstep(0.95, 0.45, ath) * 0.82
    } else {
        0.0
    };

    (Vec3::new(x, ly, z), jaw_w)
}

/// Returns the exact eye center in normalized adult coordinates matching `eval_head_surface`.
pub fn eye_center_local(sx: f32, spec: &HumanoidSpec) -> Vec3 {
    let fp = spec.face_params();
    let eye_th = EYE_THETA_BASE * fp.eye_space;
    let (surf, _) = eval_head_surface(sx * eye_th, 0.552, spec);
    // Seat eyeball snugly behind sculpted eyelids so relaxed gaze shows iris cleanly without bug-eyes.
    Vec3::new(surf.x * 0.96, surf.y, surf.z + 0.0114)
}

/// Appends the crisp parametric head mesh (`PMAT_HEAD`) with exact `(u, v)` matching `paint_head_texture`.
pub fn append_parametric_head(body: &mut SkinnedBody, k: f32, spec: &HumanoidSpec, lod: u8) {
    let segs_u = if lod == 0 { 64usize } else if lod == 1 { 40 } else { 24 };
    let segs_v = if lod == 0 { 40usize } else if lod == 1 { 24 } else { 14 };
    let y0 = -0.90;
    let base_v = body.mesh.positions.len() as u32;
    let mid = PMAT_HEAD as u32;

    let mut pos_grid = Vec::with_capacity((segs_v + 1) * (segs_u + 1));
    for vi in 0..=segs_v {
        let v = vi as f32 / segs_v as f32;
        for ui in 0..=segs_u {
            let u = ui as f32 / segs_u as f32;
            let th = head_theta_from_u(u);
            let (pl, jaw_w) = eval_head_surface(th, v, spec);
            let pw = Vec3::new(pl.x * k, y0 + (pl.y + 0.90) * k, pl.z * k);
            pos_grid.push(pw);
            body.mesh.positions.push(pw);
            body.mesh.normals.push(Vec3::Z); // recomputed cleanly below
            // Note: texture row 0 is top (crown `v=1`), row H-1 is bottom (neck `v=0`).
            body.mesh.uvs.push(Vec2::new(u, 1.0 - v));
            body.mesh.tangents.push(Vec4::new(1.0, 0.0, 0.0, 1.0));
            body.colors.push(Vec4::ONE);
            if jaw_w > 0.01 {
                body.joints.push([B_JAW, B_HEAD, 0, 0]);
                body.weights.push(Vec4::new(jaw_w, 1.0 - jaw_w, 0.0, 0.0));
            } else {
                body.joints.push([B_HEAD, 0, 0, 0]);
                body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            }
            body.region_tags.push(REG_SKIN);
            body.ao.push(1.0);
        }
    }

    let stride = (segs_u + 1) as u32;
    let mut normals = vec![Vec3::ZERO; pos_grid.len()];
    for vi in 0..segs_v as u32 {
        for ui in 0..segs_u as u32 {
            let a = vi * stride + ui;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            let ga = base_v + a;
            let gb = base_v + b;
            let gc = base_v + c;
            let gd = base_v + d;
            // Outward CCW winding: ui increases left->right (+X at front -Z), vi increases bottom->top (+Y).
            // So (gb-ga) x (gc-ga) = (+X) x (+Y) = +Z (inward); flip to [ga, gc, gb], [gb, gc, gd] -> (-Z outward!).
            let fn1 = (pos_grid[c as usize] - pos_grid[a as usize]).cross(pos_grid[b as usize] - pos_grid[a as usize]);
            let fn2 = (pos_grid[c as usize] - pos_grid[b as usize]).cross(pos_grid[d as usize] - pos_grid[b as usize]);
            normals[a as usize] += fn1;
            normals[c as usize] += fn1 + fn2;
            normals[b as usize] += fn1 + fn2;
            normals[d as usize] += fn2;
            body.mesh.indices.extend_from_slice(&[ga, gc, gb, gb, gc, gd]);
            body.part_ids.push(mid);
            body.part_ids.push(mid);
        }
    }
    // Weld seam normals across u=0 / u=1 so back of head has zero shading seam.
    for vi in 0..=segs_v {
        let l = vi * (segs_u + 1);
        let r = l + segs_u;
        let avg = (normals[l] + normals[r]).normalize_or(Vec3::Z);
        normals[l] = avg;
        normals[r] = avg;
    }
    // Crown pole points straight up.
    for ui in 0..=segs_u {
        normals[segs_v * (segs_u + 1) + ui] = Vec3::Y;
    }
    for (i, n) in normals.into_iter().enumerate() {
        body.mesh.normals[base_v as usize + i] = n.normalize_or(Vec3::Z);
    }
}
