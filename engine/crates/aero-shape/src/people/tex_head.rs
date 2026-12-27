//! Paints the head: skin with red and yellow zones, pores, lips, brows, lashes, wrinkles, freckles, beard, hair roots.
//!
//! Every feature lies where `head_mesh::Sculpt` says it is, and hollows of the sculpt get darker and warmer.
use crate::people::anatomy::measures_for;
use crate::people::head_mesh::{bell, turn_from_u, Column, Sculpt, EYE_X, LID_X, T_EYE, T_MOUTH, V_NECK};
use crate::people::spec::{srgb_hex, BeardStyle, HairStyle, HumanoidSpec};
use crate::people::tex_common::{fbm, hash2, height_to_normal, lin_to_srgb_u8, mix3, sd_seg2, smoothstep, sstep_inv, unorm_u8, vnoise, vnoise_row, PaintedTex};
use aero_math::{exp, powf, sin, Vec3, PI, TAU};

/// Where a place of the body's own neck lies on a skin picture.
#[inline]
pub fn head_uv(lx: f32, ly: f32, lz: f32) -> (f32, f32) {
    let theta = aero_math::atan2(lx, -lz);
    let sign = if theta < 0.0 { -1.0 } else { 1.0 };
    let t = (theta.abs() / PI).clamp(0.0, 1.0);
    let warped = t + 0.36 * t * (1.0 - t);
    ((0.5 + sign * 0.5 * warped).clamp(0.0, 1.0), ((ly - 0.605) / 0.273).clamp(0.0, 1.0))
}

fn tint(c: Vec3, r: f32, g: f32, b: f32) -> Vec3 {
    Vec3::new(c.x * r, c.y * g, c.z * b)
}

const NET: usize = 112;

/// How hollow the sculpt is on a coarse net over the picture: above 0 in creases, below 0 on ridges.
fn hollows(sc: &Sculpt) -> Vec<f32> {
    let mut out = vec![0.0; (NET + 1) * (NET + 1)];
    for y in 0..=NET {
        for x in 0..=NET {
            let turn = turn_from_u(x as f32 / NET as f32);
            if turn.abs() > 1.35 {
                continue;
            }
            let (px, t, _) = sc.place(turn, V_NECK + (1.0 - V_NECK) * y as f32 / NET as f32);
            if t < 0.02 {
                continue;
            }
            let h = sc.face(px, t);
            let mut lap = 0.0;
            for d in [0.012f32, 0.026] {
                lap += (sc.face(px + d, t) + sc.face(px - d, t) + sc.face(px, t + d) + sc.face(px, t - d)) * 0.25 - h;
            }
            out[y * (NET + 1) + x] = lap;
        }
    }
    out
}

/// One row of the picture: colour, surface and height of each pixel.
#[derive(Clone, Default)]
pub struct HeadRow {
    pub albedo: Vec<u8>,
    pub orm: Vec<u8>,
    pub height: Vec<f32>,
}

pub fn paint_head_texture(spec: &HumanoidSpec, size: u32) -> PaintedTex {
    paint_head_with(spec, size, |rows, paint| rows.iter_mut().enumerate().for_each(|(i, row)| paint(i, row)))
}

/// Paints the head. `run` has to call what it gets once for each row, on as many threads as it likes.
pub fn paint_head_with(spec: &HumanoidSpec, size: u32, run: impl FnOnce(&mut [HeadRow], &(dyn Fn(usize, &mut HeadRow) + Sync))) -> PaintedTex {
    let (w, h) = (size, size);
    let fp = spec.face_params();
    let sc = Sculpt::new(spec, &measures_for(spec));
    let net = hollows(&sc);
    let seed = spec.seed.wrapping_add(fp.id as u32 * 997);
    let man = !spec.female && !spec.is_child;
    let skin = spec.skin_color;
    let light = skin.x.clamp(0.0, 1.0);
    let hair = spec.hair_color;
    // Blood shows more through light skin.
    let red = tint(skin, 1.10, 0.74 + 0.10 * (1.0 - light), 0.70);
    let pale = tint(skin, 1.06, 1.05, 0.98);
    let cool = tint(skin, 0.82, 0.86, 0.92);
    let shade = tint(skin, 0.52, 0.40, 0.36);
    let lip = mix3(fp.lip_tint, red, if spec.female { 0.30 } else { 0.58 });
    let lip = mix3(lip, skin, (0.9 - light).max(0.0) * 0.35);
    let brow_col = mix3(hair, srgb_hex(0x1a, 0x13, 0x0e), 0.40);
    let lash = mix3(hair, srgb_hex(0x0a, 0x08, 0x08), 0.85);
    let wet = mix3(tint(skin, 0.92, 0.72, 0.68), srgb_hex(0xb8, 0x78, 0x70), 0.35);
    let gray_beard = hair;

    let turns: Vec<f32> = (0..w).map(|px| turn_from_u((px as f32 + 0.5) / w as f32)).collect();
    // Along the skin, so that nothing gets stretched at the sides.
    let along: Vec<f32> = turns.iter().map(|t| t * 0.345).collect();
    let columns: Vec<Column> = turns.iter().map(|t| sc.column(*t)).collect();
    let paint = |py: usize, tex: &mut HeadRow| {
        let v = 1.0 - (py as f32 + 0.5) / h as f32;
        tex.albedo.resize(w as usize * 4, 0);
        tex.orm.resize(w as usize * 4, 0);
        tex.height.resize(w as usize, 0.5);
        // Where each pixel lies, and the noise of its skin.
        let is_ear = v < V_NECK - 0.004;
        let places: Vec<(f32, f32, f32)> = if is_ear { Vec::new() } else { columns.iter().map(|c| sc.place_quick(c, v)).collect() };
        let ts: Vec<f32> = places.iter().map(|p| p.1).collect();
        let noise = |layers: &[(f32, f32, f32, u32, f32)]| {
            let mut out = vec![0.0; ts.len()];
            layers.iter().for_each(|l| vnoise_row(&mut out, &along, &ts, (l.0, l.1, l.2), seed.wrapping_add(l.3), l.4));
            out
        };
        let blotches = noise(&[(14.0, 3.0, 14.0, 0, 0.5 / 0.875), (28.28, 6.06, 28.28, 31, 0.25 / 0.875), (57.1256, 12.2412, 57.1256, 62, 0.125 / 0.875)]);
        let pores = noise(&[(420.0, 0.0, 380.0, 17, 1.0)]);
        let leathers = noise(&[(190.0, 0.0, 230.0, 29, 1.0)]);
        for px in 0..w {
            let u = (px as f32 + 0.5) / w as f32;
            let o = px as usize * 4;
            let mut put = |col: Vec3, rough: f32, ao: f32| {
                tex.albedo[o] = lin_to_srgb_u8(col.x);
                tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
                tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
                tex.albedo[o + 3] = 255;
                tex.orm[o] = unorm_u8(ao);
                tex.orm[o + 1] = unorm_u8(rough);
                tex.orm[o + 2] = 0;
                tex.orm[o + 3] = 255;
            };
            if is_ear {
                // The ears' strip: around the ear by `u`, from its hollow over the rim to its back by `v`.
                let s = v / 0.056;
                let inside = sstep_inv(0.10, 0.24, s);
                let groove = bell(s - 0.49, 0.045) * smoothstep(0.02, 0.16, u) * sstep_inv(0.55, 0.70, u);
                let behind = smoothstep(0.74, 0.86, s);
                let n = fbm(sin(u * TAU) * 3.0, s * 5.0, 2, seed);
                let col = mix3(mix3(skin, red, 0.42), shade, inside * 0.55 + groove * 0.45 + behind * 0.40) * (0.95 + 0.1 * n);
                put(col, 0.50, 1.0 - inside * 0.55 - groove * 0.35 - behind * 0.35);
                continue;
            }
            let turn = turns[px as usize];
            let (x, t, jaw) = places[px as usize];
            let s = along[px as usize];
            let ax = x.abs();
            let turned = turn.abs();
            let front = sstep_inv(1.15, 1.50, turned) * jaw;
            let blotch = blotches[px as usize];
            let mut col = skin * (0.94 + blotch * 0.12);
            let mut rough = 0.50 + (blotch - 0.5) * 0.10;
            let mut ao = 1.0f32;
            // Pores and the fine leather of skin.
            let (pore, leather) = (pores[px as usize], leathers[px as usize]);
            let mut bump = 0.5 - smoothstep(0.62, 0.95, pore) * 0.040 + (leather - 0.5) * 0.030;

            if front > 0.0 {
                let near_nose = bell(ax, 0.062 * fp.nose_width) * bell(t - 0.325, 0.034);
                let cheeks = bell(ax - 0.190, 0.062) * bell(t - 0.355, 0.055);
                col = mix3(col, pale, bell(t - 0.72, 0.10) * front * 0.55);
                col = mix3(col, red, (cheeks * (0.22 + 0.30 * fp.blush) + near_nose * 0.38 + bell(ax, 0.06) * bell(t - 0.06, 0.04) * 0.22) * front);
                // Lids are thin, the skin below the eyes thinner.
                let (dx, dt) = (ax - EYE_X, t - T_EYE);
                let (ex, et) = ((dx / 0.092).abs(), (dt / 0.055).abs());
                let around = if ex < 2.0 && et < 2.0 { exp(-ex * ex * ex - et * et * et) } else { 0.0 };
                col = mix3(col, tint(skin, 0.80, 0.66, 0.64), around * (0.30 + if spec.female { 0.12 } else { 0.0 }));
                let bags = bell(dx + 0.012, 0.045) * bell(dt + 0.046, 0.013);
                col = mix3(col, cool, bags * (0.30 + 0.25 * fp.wrinkle));
                rough += near_nose * -0.07 - bell(ax, 0.10) * bell(t - 0.72, 0.09) * 0.05 + around * 0.03;
                if man && t < 0.46 {
                    let g = sc.beard_ground(x, t);
                    col = mix3(col, cool, g * front * if spec.beard == BeardStyle::None { 0.26 } else { 0.10 });
                }

                // Hollows of the shape.
                let (gx, gy) = (u * NET as f32, (v - V_NECK) / (1.0 - V_NECK) * NET as f32);
                let (ix, iy) = ((gx as usize).min(NET - 1), (gy.max(0.0) as usize).min(NET - 1));
                let (fx, fy) = (gx - ix as f32, gy - iy as f32);
                let at = |a: usize, b: usize| net[b * (NET + 1) + a];
                let hollow = (at(ix, iy) * (1.0 - fx) + at(ix + 1, iy) * fx) * (1.0 - fy) + (at(ix, iy + 1) * (1.0 - fx) + at(ix + 1, iy + 1) * fx) * fy;
                let deep = (hollow * 34.0).clamp(0.0, 0.62) * front;
                col = mix3(col, shade, deep * 0.55);
                ao *= 1.0 - deep * 0.70;
                col = mix3(col, pale, (-hollow * 16.0).clamp(0.0, 0.35) * front * 0.5);

                if fp.freckles > 0.02 {
                    let zone = (bell(ax - 0.13, 0.085) * bell(t - 0.39, 0.055)).max(bell(ax, 0.05) * bell(t - 0.40, 0.06) * 0.8);
                    let mut dots = 0.0f32;
                    for grid in [62.0f32, 105.0] {
                        let (cx, cy) = ((s * grid).floor(), (t * grid).floor());
                        let r = |k: u32| hash2(cx as i32, cy as i32, seed.wrapping_add(k + grid as u32));
                        if r(1) < zone * (0.30 + 0.9 * fp.freckles) {
                            let (dx, dy) = (s * grid - cx - 0.3 - 0.4 * r(2), t * grid - cy - 0.3 - 0.4 * r(3));
                            dots = dots.max(sstep_inv(0.10, 0.30, (dx * dx + dy * dy).sqrt()) * (0.35 + 0.65 * r(4)));
                        }
                    }
                    col = mix3(col, tint(skin, 0.66, 0.46, 0.34), dots * 0.60 * front);
                }

                // Lines that come with the years.
                let old = fp.wrinkle;
                if old > 0.05 {
                    let brow = smoothstep(0.62, 0.66, t) * sstep_inv(0.74, 0.79, t) * sstep_inv(0.12, 0.25, ax);
                    let forehead = if brow > 0.0 {
                        let wave = t * 210.0 + sin(x * 16.0 + seed as f32) * 0.8;
                        powf((sin(wave) * 0.5 + 0.5).max(0.0), 14.0) * brow * smoothstep(0.3, 0.6, vnoise(x * 9.0, t * 60.0, seed.wrapping_add(5)))
                    } else {
                        0.0
                    };
                    let frown = bell(ax - 0.022, 0.0035) * smoothstep(0.545, 0.56, t) * sstep_inv(0.585, 0.61, t);
                    let out = EYE_X + LID_X * 1.08;
                    let mut feet = 0.0f32;
                    let is_beside = ax > out - 0.002 && ax < out + 0.045 && dt.abs() < 0.055;
                    for (k, (a, b, long)) in [(0.016f32, 0.022f32, 0.030f32), (0.004, 0.001, 0.038), (-0.010, -0.022, 0.034), (-0.018, -0.040, 0.026)].into_iter().enumerate().filter(|_| is_beside) {
                        let bow = 0.004 * sin((ax - out) * 70.0 + k as f32);
                        let line = sstep_inv(0.0004, 0.0052, sd_seg2(ax, t + bow, out + 0.006, T_EYE + a, out + long, T_EYE + b));
                        feet = feet.max(line * sstep_inv(long * 0.35, long * 1.05, ax - out) * (0.55 + 0.45 * vnoise(t * 90.0, ax * 30.0, seed)));
                    }
                    let lines = ((forehead * 0.75 + frown * 0.7 + feet * 0.55) * old).clamp(0.0, 1.0) * front;
                    col = mix3(col, shade, lines * 0.26);
                    bump -= lines * 0.16;
                    ao *= 1.0 - lines * 0.20;
                }

                // Nostrils.
                let nx = (ax - 0.0275 * fp.nose_width) / 0.0130;
                let ny = (t - 0.3035 - (ax - 0.0275) * 0.10) / 0.0062;
                let nostril = sstep_inv(0.45, 1.25, (nx * nx + ny * ny).sqrt());
                col = mix3(col, tint(skin, 0.10, 0.045, 0.035), nostril * 0.92);
                ao *= 1.0 - nostril * 0.75;
                rough = rough + (0.75 - rough) * nostril;

                // Lips.
                let q = ax / sc.mouth_x;
                let near_lips = q < 1.12 && (t - T_MOUTH).abs() < 0.09;
                let (up, down) = if near_lips { sc.lip_edges(x) } else { (0.0, 0.0) };
                if near_lips && t < up + 0.02 && t > down - 0.02 {
                    let line = sc.mouth_line(x);
                    let soft = if spec.female { 0.0030 } else { 0.0045 };
                    let on = smoothstep(down - soft, down + soft, t) * sstep_inv(up - soft, up + soft, t) * sstep_inv(0.90, 1.03, q);
                    let folds = vnoise(x * 330.0, t * 22.0, seed.wrapping_add(61));
                    let base = if t > line { lip * 0.80 } else { mix3(lip, Vec3::new(0.80, 0.42, 0.38), 0.12 * light) };
                    col = mix3(col, base * (0.90 + 0.18 * folds), on * 0.90);
                    rough += (0.34 + 0.12 * folds - rough) * on;
                    bump += (folds - 0.5) * 0.06 * on;
                    let shut = bell(t - line, 0.0021 + 0.0008 * sstep_inv(0.0, 0.8, q)) * sstep_inv(0.96, 1.10, q);
                    col = mix3(col, tint(lip, 0.16, 0.07, 0.07), shut * 0.90);
                    ao *= 1.0 - shut * 0.55;
                    bump -= shut * 0.10;
                }

                // The eye's opening: lashes above, a fainter row below, wet pink inside.
                let e = dx / (LID_X * sc.eye);
                if e.abs() < 1.35 && dt.abs() < 0.075 {
                    let (up, down) = sc.lids(e.clamp(-1.0, 1.0));
                    let within = e.abs() < 1.0 && dt < up && dt > down;
                    let past = ((e.abs() - 1.0).max(0.0) * LID_X * sc.eye) / 0.004;
                    let far = if past > 0.0 { sstep_inv(0.0, 1.0, past) } else { 1.0 };
                    let thick = 0.0026 + 0.0022 * smoothstep(-0.6, 0.9, e) + if spec.female { 0.0014 } else { 0.0 };
                    let above = sstep_inv(thick * 0.55, thick * 1.5, dt - up) * smoothstep(-0.004, 0.0, dt - up) * far;
                    let comb = 0.70 + 0.30 * vnoise(ax * 520.0, dt * 60.0, seed.wrapping_add(71));
                    let below = sstep_inv(0.0008, 0.0042, down - dt) * smoothstep(-0.002, 0.0, down - dt) * far * smoothstep(-0.7, 0.4, e);
                    if within {
                        // Pink only in the corner at the nose; elsewhere what is seen past the ball is white.
                        let near_up = sstep_inv(0.001, 0.005, up - dt);
                        let edge = sstep_inv(0.0005, 0.0030, (up - dt).min(dt - down));
                        let white = Vec3::new(0.52, 0.47, 0.44);
                        col = mix3(mix3(white, wet, (edge + sstep_inv(-0.86, -0.72, e)).min(1.0)), lash, near_up * 0.85);
                        rough = 0.22;
                        ao = 0.80;
                    } else {
                        col = mix3(col, lash, (above * comb * 0.95).clamp(0.0, 0.95));
                        col = mix3(col, mix3(lash, shade, 0.45), below * comb * 0.42);
                        // The fold of the upper lid.
                        let crease = bell(dt - up * 1.0 - 0.0165 - 0.003 * (1.0 - e * e), 0.0022) * sstep_inv(0.85, 1.20, e.abs());
                        col = mix3(col, shade, crease * 0.42);
                        bump -= crease * 0.10;
                    }
                }

                // Brows: short hairs that rise near the nose and lie down towards the temple.
                let q = (ax - 0.058) / 0.168;
                if q > -0.08 && q < 1.08 && (t - 0.58).abs() < 0.08 {
                    let c = q.clamp(0.0, 1.0);
                    let arch = 0.008 + 0.013 * fp.brow_arch;
                    let middle = 0.5685 + arch * sin(powf(c, 1.25) * PI * 0.86).max(0.0) + 0.004 * c;
                    let half = (0.0125 * sstep_inv(0.35, 1.05, c) + 0.0022) * fp.brow_thick * if spec.female { 0.82 } else { 1.0 };
                    let d = t - middle;
                    let along = ax * (0.35 + 0.65 * c) + d * 0.5;
                    let across = d - ax * (1.0 - c) * 0.9;
                    let hairs = vnoise(ax * 330.0 - d * (330.0 * (1.0 - 0.8 * c)), across * 40.0 + along * 30.0, seed.wrapping_add(313));
                    let hairs2 = vnoise(ax * 170.0 - d * 200.0, d * 260.0 + ax * 60.0, seed.wrapping_add(317));
                    let edge = (d.abs() / half) + (hairs - 0.5) * 0.9;
                    let body = sstep_inv(0.55, 1.25, edge) * smoothstep(-0.08, 0.10, q) * sstep_inv(0.90, 1.08, q);
                    let ink = body * (0.48 + 0.52 * smoothstep(0.25, 0.70, hairs * 0.6 + hairs2 * 0.4));
                    col = mix3(col, brow_col, ink * 0.92 * if spec.is_child { 0.75 } else { 1.0 });
                    bump += ink * 0.05;
                    rough += (0.62 - rough) * ink;
                }
            }

            // Beard.
            if spec.beard != BeardStyle::None && turned < 1.65 && t > -0.12 {
                let mut ground = sc.beard_ground(x, t.max(0.0)) * sstep_inv(1.40, 1.62, turned) * smoothstep(-0.10, -0.02, t - 0.12 * smoothstep(0.7, 1.4, turned));
                if spec.beard == BeardStyle::Mustache {
                    ground *= smoothstep(sc.mouth_line(x) - 0.004, sc.mouth_line(x) + 0.006, t) * sstep_inv(1.18, 1.34, ax / sc.mouth_x);
                }
                let strand = vnoise(s * 330.0 + sin(t * 40.0) * 1.2, t * 52.0, seed.wrapping_add(709));
                let clump = vnoise(x * 60.0, t * 22.0, seed.wrapping_add(711));
                let dots = vnoise(s * 460.0, t * 430.0, seed.wrapping_add(713));
                let (cover, from) = match spec.beard {
                    BeardStyle::Stubble => (0.62 * smoothstep(0.42, 0.80, dots), 0.0),
                    BeardStyle::Short => (0.90, 0.30),
                    BeardStyle::Full => (0.98, 0.10),
                    _ => (0.94, 0.25),
                };
                let on = (ground * cover * smoothstep(from, from + 0.35, ground * (0.55 + 0.75 * strand)).max(if spec.beard == BeardStyle::Stubble { 1.0 } else { 0.0 })).clamp(0.0, 1.0);
                col = mix3(col, gray_beard * (0.55 + 0.75 * strand) * (0.85 + 0.3 * clump), on);
                rough += (0.66 - rough) * on;
                bump += (strand - 0.4) * 0.16 * on;
                ao *= 1.0 - on * 0.25 * (1.0 - strand);
            }

            // Roots of the hair below its volume.
            if spec.helmet.is_none() && spec.hair != HairStyle::Bald {
                let edge = 0.80 - 0.07 * smoothstep(0.10, 0.24, ax) - smoothstep(0.95, 1.45, turned) * 0.24 - smoothstep(1.55, 2.20, turned) * 0.42;
                if t > (edge - 0.036).max(-0.02) {
                    let strand = vnoise(s * 240.0, t * 40.0, seed.wrapping_add(503));
                    let on = smoothstep(edge - 0.020, edge + 0.022, t + (strand - 0.5) * 0.030) * smoothstep(-0.02, 0.08, t);
                    col = mix3(col, hair * (0.62 + 0.5 * strand), on);
                    rough += (0.62 - rough) * on;
                    bump += (strand - 0.5) * 0.10 * on;
                }
            } else if spec.hair == HairStyle::Bald && man {
                // A shaved crown shows where hair would grow.
                let edge = 0.74 - smoothstep(0.9, 1.5, turned) * 0.20;
                col = mix3(col, cool, smoothstep(edge, edge + 0.08, t) * 0.10);
            }

            // Under the chin and jaw.
            let under = (1.0 - jaw) * smoothstep(0.12, 0.17, v) * sstep_inv(1.0, 1.9, turned);
            ao *= 1.0 - under * 0.28;
            tex.height[px as usize] = bump;
            put(col, rough.clamp(0.15, 0.95), ao);
        }
    };
    let mut rows = vec![HeadRow::default(); h as usize];
    run(&mut rows, &paint);
    let mut tex = PaintedTex::blank(w, h, false);
    let mut height = Vec::with_capacity((w * h) as usize);
    for (row, i) in rows.iter().zip((0..).step_by(w as usize * 4)) {
        tex.albedo[i..i + row.albedo.len()].copy_from_slice(&row.albedo);
        tex.orm[i..i + row.orm.len()].copy_from_slice(&row.orm);
        height.extend_from_slice(&row.height);
    }
    height_to_normal(&height, w, h, 5.0, false, &mut tex.normal);
    tex
}
