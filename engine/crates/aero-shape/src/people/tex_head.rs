//! Paints a dedicated 512x512 head & face PBR texture (albedo sRGB, normal, ORM) per person.
//! Exact 1-to-1 UV match with `head_mesh.rs`: `u = 0.5` is front (`-Z`), `v = 0` neck, `v = 1` crown.
use crate::people::head_mesh::{head_theta_from_u, EYE_THETA_BASE};
use crate::people::spec::{srgb_hex, BeardStyle, HairStyle, HumanoidSpec};
use crate::people::tex_common::{
    ell_dist, fbm, height_to_normal, lin_to_srgb_u8, mix3, sd_seg2, smoothstep, sstep_inv,
    unorm_u8, vnoise, PaintedTex,
};
use aero_math::{cos, sin, Vec3, PI};

/// Warped cylindrical helper retained for compatibility.
#[inline]
pub fn head_uv(lx: f32, ly: f32, lz: f32) -> (f32, f32) {
    let theta = aero_math::atan2(lx, -lz);
    let sign = if theta < 0.0 { -1.0 } else { 1.0 };
    let t = (theta.abs() / PI).clamp(0.0, 1.0);
    let warped = t + 0.34 * t * (1.0 - t);
    let u = (0.5 + sign * 0.5 * warped).clamp(0.0, 1.0);
    let v = ((ly - 0.605) / 0.273).clamp(0.0, 1.0);
    (u, v)
}

/// Paints the full head texture set at `size x size` aligned pixel-for-pixel with `head_mesh.rs`.
pub fn paint_head_texture(spec: &HumanoidSpec, size: u32) -> PaintedTex {
    let w = size;
    let h = size;
    let mut tex = PaintedTex::blank(w, h, false);
    let mut height = vec![0.5f32; (w * h) as usize];

    let fp = spec.face_params();
    let skin = spec.skin_color;
    let hair = spec.hair_color;
    let seed = spec.seed.wrapping_add(fp.id as u32 * 997);

    // Landmarks in EXACT parametric `(theta, v)` coordinates of `head_mesh.rs`!
    let eye_th = EYE_THETA_BASE * fp.eye_space;
    let eye_v = 0.552;
    let eye_rw = 0.145 * fp.eye_size;
    let eye_rh = 0.036 * fp.eye_size;
    let brow_v = 0.618 + fp.brow_arch * 0.010;
    let nose_top_v = 0.585;
    let nose_tip_v = 0.448 - (fp.nose_len - 1.0) * 0.012;
    let nose_w = 0.145 * fp.nose_width;
    let mouth_v = 0.352;
    let mouth_w = 0.240 * fp.lip_width;
    let lip_h = 0.025 * fp.lip_full;

    // Portrait color zones: warm forehead, rosy cheeks/nose/ears, slightly cooler jaw.
    let skin_blush = mix3(skin, srgb_hex(0xc8, 0x52, 0x4c), 0.24 * fp.blush);
    let skin_forehead = mix3(skin, srgb_hex(0xd8, 0xb8, 0x8e), 0.07);
    let skin_cool_jaw = mix3(skin, srgb_hex(0x6e, 0x76, 0x82), 0.07 + if spec.female { 0.0 } else { 0.05 });
    let skin_shadow = skin * 0.58;
    let skin_hi = mix3(skin, Vec3::ONE, 0.18);
    let lip_col = mix3(fp.lip_tint, skin, if spec.female { 0.16 } else { 0.32 });
    let lip_upper = lip_col * 0.78;
    let lip_lower = mix3(lip_col, srgb_hex(0xe4, 0x8c, 0x86), 0.22);
    // Keep eyebrows clearly legible even on blonde/silver/grey hair.
    let brow_col = mix3(hair, srgb_hex(0x1e, 0x15, 0x0f), 0.48);
    let lash_col = mix3(hair, srgb_hex(0x0c, 0x08, 0x08), 0.78);

    for py in 0..h {
        let v = 1.0 - (py as f32 + 0.5) / h as f32;
        for px in 0..w {
            let u = (px as f32 + 0.5) / w as f32;
            let th = head_theta_from_u(u);
            let ath = th.abs();
            let front_mask = sstep_inv(1.30, 1.85, ath);

            let mut col = skin;
            col = mix3(col, skin_forehead, smoothstep(brow_v + 0.02, brow_v + 0.14, v) * front_mask * 0.6);
            col = mix3(col, skin_cool_jaw, sstep_inv(mouth_v - 0.10, mouth_v + 0.02, v) * front_mask * 0.45);
            // Rosy cheeks, nose tip, and ears.
            col = mix3(col, skin_blush, sstep_inv(0.25, 1.05, ell_dist(ath, v, 0.58, 0.465, 0.28, 0.075)) * 0.55);
            col = mix3(col, skin_blush, sstep_inv(0.2, 1.0, ell_dist(ath, v, 0.0, nose_tip_v, nose_w * 0.90, 0.036)) * 0.38);
            col = mix3(col, skin_blush, sstep_inv(0.4, 1.1, ell_dist(ath, v, 1.56, 0.525, 0.18, 0.085)) * 0.42);

            // Macro variation + fine pores.
            let macro_n = fbm(th * 6.0, v * 12.0, 3, seed);
            col = col * (0.95 + macro_n * 0.10);
            let pore = vnoise(th * 120.0, v * 210.0, seed.wrapping_add(17));
            let pore2 = vnoise(th * 240.0, v * 420.0, seed.wrapping_add(43));
            let pore_pit = smoothstep(0.68, 0.92, pore) * 0.45 + smoothstep(0.72, 0.96, pore2) * 0.30;
            let mut hval = 0.50 - pore_pit * 0.09 + (macro_n - 0.5) * 0.04;
            let mut rough = 0.54 + (macro_n - 0.5) * 0.08 + pore_pit * 0.08;
            let mut ao = 1.0f32;

            // Freckles across nose bridge & cheeks.
            if fp.freckles > 0.02 && front_mask > 0.1 {
                let fr_zone = (sstep_inv(0.2, 1.0, ell_dist(ath, v, 0.44, eye_v - 0.085, 0.30, 0.055))
                    + sstep_inv(0.2, 1.0, ell_dist(ath, v, 0.0, nose_tip_v + 0.025, 0.18, 0.038)))
                    .clamp(0.0, 1.0);
                let fn_cell = vnoise(th * 72.0, v * 145.0, seed.wrapping_add(101));
                col = mix3(col, srgb_hex(0x6e, 0x3b, 0x22), smoothstep(0.83 - fp.freckles * 0.10, 0.93, fn_cell) * fr_zone * 0.50);
            }

            // Age wrinkles: forehead creases, crow's feet, nasolabial folds.
            if fp.wrinkle > 0.05 && front_mask > 0.05 {
                let wk = fp.wrinkle;
                let fh_mask = sstep_inv(0.0, 0.62, ath) * smoothstep(brow_v + 0.04, brow_v + 0.07, v)
                    * sstep_inv(brow_v + 0.12, brow_v + 0.16, v);
                let fh_line = sstep_inv(0.0, 0.24, sin((v - brow_v) * 95.0 + sin(th * 3.0) * 1.1).abs()) * fh_mask * wk * 0.32;
                let nl_d = sd_seg2(ath, v, nose_w * 0.96, nose_tip_v + 0.01, mouth_w * 1.25, mouth_v - 0.02);
                let nl_line = sstep_inv(0.006, 0.022, nl_d) * wk * 0.34;
                let cf_d = sd_seg2(ath, v, eye_th + eye_rw * 1.05, eye_v, eye_th + eye_rw * 1.55, eye_v + 0.015)
                    .min(sd_seg2(ath, v, eye_th + eye_rw * 1.05, eye_v - 0.01, eye_th + eye_rw * 1.48, eye_v - 0.028));
                let cf_line = sstep_inv(0.003, 0.012, cf_d) * wk * 0.28;
                let w_amt = (fh_line + nl_line + cf_line).clamp(0.0, 0.55);
                col = mix3(col, skin_shadow, w_amt);
                hval -= w_amt * 0.14;
                ao *= 1.0 - w_amt * 0.20;
            }

            // Nose bridge highlight, wing crease shadows, nostrils, philtrum.
            let bridge_m = sstep_inv(0.01, 0.06, ath) * smoothstep(nose_tip_v, nose_tip_v + 0.025, v) * sstep_inv(nose_top_v, nose_top_v + 0.025, v);
            col = mix3(col, skin_hi, bridge_m * 0.22);
            rough -= bridge_m * 0.08;
            let wing_m = sstep_inv(0.008, 0.032, sd_seg2(ath, v, nose_w * 0.85, nose_tip_v + 0.02, nose_w * 1.12, nose_tip_v - 0.018));
            col = mix3(col, skin_shadow, wing_m * 0.34);
            ao *= 1.0 - wing_m * 0.18;
            // Softer subtle nostrils (avoids harsh vertical dark dots).
            let nost_m = sstep_inv(0.35, 1.15, ell_dist(ath, v, nose_w * 0.52, nose_tip_v - 0.018, 0.052 * fp.nose_width, 0.010));
            col = mix3(col, skin_shadow * 0.45, nost_m * 0.65);
            ao *= 1.0 - nost_m * 0.42;
            hval -= nost_m * 0.20;
            let phil_m = sstep_inv(0.008, 0.036, sd_seg2(ath, v, 0.0, nose_tip_v - 0.030, 0.0, mouth_v + lip_h * 0.90)) * 0.18;
            col = mix3(col, skin_shadow, phil_m);

            // Delicate eye sockets, upper lid crease, crisp lashes hugging the sculpted almond eyeball!
            let dx_e = ath - eye_th;
            let tilt_v = (dx_e / eye_rw.max(1e-4)) * fp.eye_tilt * 0.018;
            let el_v = v - (eye_v + tilt_v);
            let orb_m = sstep_inv(0.55, 1.25, ell_dist(dx_e, el_v, 0.0, 0.0, eye_rw * 1.38, eye_rh * 1.95));
            col = mix3(col, mix3(skin_shadow, srgb_hex(0x7c, 0x52, 0x4c), 0.28), orb_m * 0.22);
            ao *= 1.0 - orb_m * 0.10;
            let elx_c = (dx_e / eye_rw).clamp(-1.0, 1.0);
            let arch = (1.0 - elx_c * elx_c).max(0.0).sqrt();
            let in_eye_x = sstep_inv(0.88, 1.15, (dx_e / eye_rw).abs());
            let crease_m = sstep_inv(0.003, 0.010, (el_v - eye_rh * 1.38 * arch).abs()) * in_eye_x;
            col = mix3(col, skin_shadow, crease_m * 0.42);
            let up_lash = sstep_inv(0.004, 0.012, (el_v - eye_rh * 0.72 * arch).abs()) * in_eye_x;
            let lo_lash = sstep_inv(0.003, 0.009, (el_v + eye_rh * 0.58 * arch).abs()) * in_eye_x * 0.55;
            col = mix3(col, lash_col, (up_lash + lo_lash).clamp(0.0, 0.90));
            // Inner tear duct.
            let td_m = sstep_inv(0.2, 1.0, ell_dist(dx_e, el_v, -eye_rw * 0.92, 0.0, 0.022, 0.009));
            col = mix3(col, srgb_hex(0xc8, 0x62, 0x5c), td_m * 0.58);

            // Bolder curved eyebrows with crisp directional strokes framing every face clearly.
            let bx = (ath - (eye_th - eye_rw * 0.96)) / (eye_rw * 2.25);
            if bx > -0.10 && bx < 1.12 {
                let arch_off = sin(bx.clamp(0.0, 1.0) * PI * 0.92) * (0.016 + fp.brow_arch * 0.018) - bx.max(0.0) * 0.012;
                let bw = (0.020 + 0.011 * (1.0 - (bx - 0.34).abs()).clamp(0.0, 1.0)) * fp.brow_thick;
                let dy_b = v - (brow_v + arch_off);
                let env = sstep_inv(bw * 0.42, bw * 1.12, dy_b.abs()) * smoothstep(-0.06, 0.14, bx) * sstep_inv(0.76, 1.10, bx);
                let stroke = vnoise((ath * 8.0 + dy_b * 10.0) * 28.0, v * 52.0, seed.wrapping_add(313));
                let hair_m = env * (0.62 + 0.38 * smoothstep(0.24, 0.72, stroke));
                col = mix3(col, brow_col, hair_m * 0.96);
                hval += hair_m * 0.10;
                rough = rough * (1.0 - hair_m * 0.5) + 0.72 * (hair_m * 0.5);
            }

            // Crisp Cupid's bow lips aligned directly over sculpted lip pillows!
            if ath < mouth_w * 1.25 {
                let mx = (ath / mouth_w).clamp(0.0, 1.3);
                let taper = (1.0 - (mx * mx).min(1.0)).sqrt();
                let cupids = (1.0 - smoothstep(0.0, 0.38, mx)) * cos(mx * PI * 2.8) * lip_h * 0.22;
                let top_v = mouth_v + lip_h * 0.92 * taper + cupids;
                let bot_v = mouth_v - lip_h * 1.12 * taper;
                let in_x = sstep_inv(0.90, 1.06, mx);
                let up_m = smoothstep(mouth_v - 0.003, mouth_v + 0.004, v) * sstep_inv(top_v - 0.005, top_v + 0.005, v) * in_x;
                let lo_m = smoothstep(bot_v - 0.005, bot_v + 0.005, v) * sstep_inv(mouth_v - 0.004, mouth_v + 0.003, v) * in_x;
                let lip_m = (up_m + lo_m).clamp(0.0, 1.0);
                let lc = mix3(lip_lower, lip_upper, smoothstep(mouth_v - 0.003, mouth_v + 0.005, v));
                let l_hi = sstep_inv(0.0, 1.0, ell_dist(ath, v, 0.0, mouth_v - lip_h * 0.45, mouth_w * 0.52, lip_h * 0.38));
                col = mix3(col, mix3(lc, mix3(lc, Vec3::ONE, 0.26), l_hi * 0.26), lip_m);
                rough = rough * (1.0 - lip_m) + 0.30 * lip_m;
                let crease = sstep_inv(0.002, 0.007, (v - mouth_v).abs()) * in_x;
                col = mix3(col, srgb_hex(0x3a, 0x16, 0x16), crease * 0.72);
                ao *= 1.0 - crease * 0.38;
            }

            // Ears shading.
            if ath > 1.32 && ath < 1.80 {
                let cm = sstep_inv(0.35, 1.05, ell_dist(ath, v, 1.54, 0.520, 0.11, 0.048));
                col = mix3(col, skin_shadow * 0.85, cm * 0.55);
                ao *= 1.0 - cm * 0.30;
            }

            // Beard / stubble / mustache painted tightly along jaw & upper lip!
            if spec.beard != BeardStyle::None && front_mask > 0.05 {
                let jaw_zone = smoothstep(0.16, 0.23, v) * sstep_inv(mouth_v - 0.02, mouth_v + 0.04, v) * sstep_inv(0.75, 1.08, ath);
                let stach_zone = smoothstep(mouth_v + lip_h * 0.65, mouth_v + lip_h * 1.15, v)
                    * sstep_inv(nose_tip_v - 0.025, nose_tip_v - 0.005, v)
                    * sstep_inv(mouth_w * 0.90, mouth_w * 1.30, ath);
                let fol = vnoise(th * 95.0, v * 165.0, seed.wrapping_add(709));
                let bm = match spec.beard {
                    BeardStyle::Stubble => jaw_zone.max(stach_zone) * 0.36 * (0.4 + 0.6 * smoothstep(0.3, 0.8, fol)),
                    BeardStyle::Mustache => stach_zone * 0.92 * (0.55 + 0.45 * fol),
                    BeardStyle::Short => jaw_zone.max(stach_zone) * 0.80 * (0.5 + 0.5 * fol),
                    BeardStyle::Full => jaw_zone.max(stach_zone) * 0.94 * (0.6 + 0.4 * fol),
                    BeardStyle::None => 0.0,
                };
                let mouth_cut = sstep_inv(0.85, 1.10, ell_dist(ath, v, 0.0, mouth_v, mouth_w * 0.95, lip_h * 1.25));
                let bfinal = (bm * (1.0 - mouth_cut * 0.92)).clamp(0.0, 0.96);
                col = mix3(col, hair, bfinal);
                rough = rough * (1.0 - bfinal * 0.7) + 0.78 * (bfinal * 0.7);
            }

            // Crisp natural hairline + full scalp hair root coverage (no bare skin peeking through cards!).
            if spec.helmet.is_none() && spec.hair != HairStyle::Bald {
                let hairline_v = 0.755
                    - smoothstep(0.85, 1.48, ath) * 0.24
                    - smoothstep(1.55, 2.15, ath) * 0.22;
                let strand = vnoise(th * 88.0, v * 48.0, seed.wrapping_add(503));
                let hmask = smoothstep(hairline_v - 0.025, hairline_v + 0.032, v) * (0.78 + 0.22 * strand);
                let back_fill = smoothstep(1.70, 2.15, ath) * smoothstep(0.24, 0.36, v);
                let hm = hmask.max(back_fill).clamp(0.0, 1.0);
                let root_col = mix3(hair * 0.72, hair * 1.16, strand);
                col = mix3(col, root_col, hm);
                rough = rough * (1.0 - hm) + 0.62 * hm;
                hval += hm * 0.07 * strand;
            }

            // Soft chin-to-neck underside AO.
            ao *= 0.78 + 0.22 * smoothstep(0.04, 0.22, v);

            let idx = (py * w + px) as usize;
            height[idx] = hval;
            let o = idx * 4;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = 255;
            tex.orm[o] = unorm_u8(ao);
            tex.orm[o + 1] = unorm_u8(rough);
            tex.orm[o + 2] = 0;
            tex.orm[o + 3] = 255;
        }
    }

    height_to_normal(&height, w, h, 3.0, false, &mut tex.normal);
    tex
}
