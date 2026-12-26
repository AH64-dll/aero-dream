//! Wood (5) and stone/aggregate (8) procedural PBR materials.
use crate::mat::{MatKind, MaterialParams, Sample};
use crate::noise::{
    box_sdf, brick_grid, clamp01, hash2, lerp, mix3, p_fbm, p_noise, p_ridged, p_warp,
    p_worley, smoothstep,
};

fn wood_grain(u: f32, v: f32, rings: f32, pore_amt: f32, seed: u32) -> (f32, f32, f32) {
    let warp_a = p_fbm(u, v, 2, 1, 3, seed) - 0.5;
    let warp_b = p_fbm(u, v, 5, 2, 2, seed.wrapping_add(53)) - 0.5;
    // Long continuous wood fibers running smoothly along v (no choppy short dashes).
    let fibers = p_fbm(u, v, 48, 2, 3, seed.wrapping_add(113));
    let fine_f = p_noise(u, v, 96, 4, seed.wrapping_add(151));
    let rays = smoothstep(0.72, 0.94, p_noise(u, v, 6, 36, seed.wrapping_add(179)));
    let wave = (u * rings + warp_a * 2.1 + warp_b * 0.5) * std::f32::consts::TAU;
    let ring = (wave.sin() * 0.5 + 0.5).powf(0.72);
    let ring_dark = smoothstep(0.08, 0.52, ring);
    let pores = smoothstep(0.80, 0.97, p_noise(u, v, 84, 6, seed.wrapping_add(241))) * pore_amt;
    let tone = clamp01(ring_dark * 0.55 + fibers * 0.30 + fine_f * 0.14 + rays * 0.10 - pores * 0.36);
    let h = clamp01(0.56 + fibers * 0.18 + ring * 0.10 - pores * 0.30);
    (tone, h, pores)
}

pub fn eval(kind: MatKind, u: f32, v: f32, p: &MaterialParams) -> Sample {
    let s = p.seed.wrapping_mul(193).wrapping_add(17);
    match kind {
        MatKind::Oak => {
            let n_planks = p.planks;
            if n_planks > 0 {
                return eval_planks(u, v, n_planks, 2, p, s, [0.15, 0.084, 0.042], [0.30, 0.185, 0.098], 0.85);
            }
            let (tone, h, pores) = wood_grain(u, v, 6.0, 0.80, s);
            let macro_v = p_fbm(u, v, 2, 1, 2, s.wrapping_add(311));
            let albedo = mix3([0.135, 0.072, 0.032], [0.315, 0.190, 0.098], clamp01(tone * 0.82 + macro_v * 0.22));
            let rough = lerp(0.68, 0.42, tone * 0.72) + pores * 0.22;
            Sample { albedo, height: h, rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Pine => {
            let n_planks = p.planks;
            if n_planks > 0 {
                return eval_planks(u, v, n_planks, 2, p, s, [0.30, 0.185, 0.090], [0.54, 0.365, 0.192], 0.32);
            }
            let (tone, h, pores) = wood_grain(u, v, 4.0, 0.28, s);
            let macro_v = p_fbm(u, v, 2, 2, 2, s.wrapping_add(271));
            // Subtle warm stretched heartwood streaks rather than repeating U-knots.
            let kn = p_worley(u, v * 0.5, 2, 1, 0.65, s.wrapping_add(409));
            let knot = smoothstep(0.11, 0.025, kn.f1) * if (kn.id & 7) == 0 { 0.85 } else { 0.0 };
            let albedo = mix3(
                mix3([0.27, 0.155, 0.072], [0.52, 0.355, 0.185], clamp01(tone * 0.8 + macro_v * 0.22)),
                [0.145, 0.075, 0.032],
                knot * 0.68,
            );
            let rough = lerp(0.66, 0.46, tone) + knot * 0.14 + pores * 0.08;
            Sample { albedo, height: h - knot * 0.08, rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Planks => {
            let rows = if p.planks > 0 { p.planks } else if p.rows > 0 { p.rows } else { 6 };
            let cols = if p.cols > 0 { p.cols } else { 2 };
            eval_planks(u, v, rows, cols, p, s, [0.140, 0.080, 0.042], [0.315, 0.195, 0.108], 0.65)
        }
        MatKind::Parquet => {
            let cells = if p.cols > 0 { p.cols } else { 2 };
            let rx = u * cells as f32;
            let ry = v * cells as f32;
            let cx = rx.floor() as i32;
            let cy = ry.floor() as i32;
            let fx = rx - cx as f32;
            let fy = ry - cy as f32;
            let flip = ((cx + cy) & 1) == 0;
            let (pu, pv) = if flip { (fx, fy) } else { (fy, fx) };
            let slat = (pv * 4.0).floor() as i32;
            let lv = (pv * 4.0).fract();
            let id = hash2(cx * 7 + slat, cy * 11, s);
            let jx = (id & 0xff) as f32 / 255.0;
            let jy = ((id >> 8) & 0xff) as f32 / 255.0;
            let (tone, h, pores) = wood_grain(pu * 0.25 + jx, pv * 0.5 + jy, 7.0, 0.35, id);
            let sd_a = box_sdf(pu - 0.5, lv - 0.5, 0.493, 0.480, 0.012);
            let seam = smoothstep(-0.016, 0.008, sd_a);
            let var = lerp(0.84, 1.16, ((id >> 16) & 0xff) as f32 / 255.0);
            let base = mix3([0.165, 0.095, 0.046], [0.345, 0.212, 0.108], tone);
            let albedo = mix3([base[0] * var, base[1] * var, base[2] * var], [0.068, 0.040, 0.020], seam * 0.85);
            let rough = lerp(0.30 + pores * 0.12, 0.78, seam);
            Sample { albedo, height: lerp(h * 0.75 + 0.22, 0.28, seam), rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Bark => {
            let (wu, wv) = p_warp(u, v, 4, 0.028, s);
            let ridge_a = p_ridged(wu, wv, 14, 2, 4, s.wrapping_add(31));
            let ridge_b = p_ridged(wu, wv, 28, 4, 3, s.wrapping_add(83));
            let flake = p_worley(wu, wv, 10, 2, 0.85, s.wrapping_add(151));
            let plates = smoothstep(0.04, 0.22, flake.edge);
            let grit = p_fbm(u, v, 24, 12, 2, s.wrapping_add(211));
            let raw_h = ridge_a * 0.46 + ridge_b * 0.24 + plates * 0.22 + grit * 0.14;
            let h = smoothstep(0.14, 0.90, raw_h);
            let lichen = smoothstep(0.74, 0.88, p_fbm(u, v, 6, 5, 3, s.wrapping_add(277))) * smoothstep(0.45, 0.82, h);
            let furrow = mix3([0.042, 0.028, 0.020], [0.155, 0.102, 0.068], h);
            let albedo = mix3(furrow, [0.21, 0.23, 0.14], lichen * 0.48);
            Sample { albedo, height: h, rough: lerp(0.95, 0.78, h), metal: 0.0, emit: 0.0 }
        }
        MatKind::Granite => {
            let macro_n = p_fbm(u, v, 3, 3, 3, s);
            let crystal_a = p_worley(u, v, 20, 20, 0.95, s.wrapping_add(41));
            let crystal_b = p_worley(u, v, 40, 40, 0.95, s.wrapping_add(97));
            let t1 = (crystal_a.id & 0xff) as f32 / 255.0;
            let t2 = (crystal_b.id & 0xff) as f32 / 255.0;
            let mut col = mix3([0.24, 0.23, 0.22], [0.46, 0.43, 0.40], t1);
            if t2 > 0.75 {
                col = mix3(col, [0.060, 0.056, 0.056], 0.85);
            } else if t2 < 0.22 {
                col = mix3(col, [0.56, 0.53, 0.49], 0.65);
            }
            col = mix3(col, [col[0] * 0.84, col[1] * 0.85, col[2] * 0.87], macro_n * 0.42);
            let rough = if t2 > 0.75 { 0.36 } else { lerp(0.54, 0.74, t1) };
            let h = clamp01(0.45 + macro_n * 0.20 + (t1 - 0.5) * 0.25 + (t2 - 0.5) * 0.14);
            Sample { albedo: col, height: h, rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Marble => {
            // Soft cloudy Carrara base with delicate organic branching mineral veins (no repeating zig-zag).
            let (wu, wv) = p_warp(u, v, 2, 0.18, s);
            let (wu2, wv2) = p_warp(wu, wv, 4, 0.075, s.wrapping_add(59));
            let cloud = p_fbm(wu, wv, 2, 2, 4, s.wrapping_add(211));
            let drift = p_fbm(wu2, wv2, 3, 3, 4, s.wrapping_add(13));
            let vein_f = (drift * 2.1 + wu2 * 0.9 - wv2 * 0.9).abs().fract();
            let vein_d = (vein_f - 0.5).abs() * 2.0;
            let vein_a = smoothstep(0.0, 0.18, vein_d).powf(0.55);
            let ridge_v = 1.0 - p_ridged(wu2, wv2, 3, 3, 4, s.wrapping_add(163));
            let fine_v = smoothstep(0.11, 0.0, ridge_v) * smoothstep(0.32, 0.78, cloud);
            let base = mix3([0.66, 0.65, 0.63], [0.83, 0.82, 0.79], cloud);
            let albedo = mix3(mix3([0.36, 0.37, 0.39], base, vein_a * 0.72 + 0.28), [0.30, 0.28, 0.25], fine_v * 0.58);
            let rough = lerp(0.10, 0.25, (1.0 - vein_a) * 0.45 + fine_v * 0.55);
            Sample { albedo, height: clamp01(0.65 - fine_v * 0.12 + cloud * 0.08), rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Sandstone => {
            let warp = (p_fbm(u, v, 2, 3, 3, s) - 0.5) * 0.08;
            let strata = p_fbm(u, v + warp, 2, 12, 4, s.wrapping_add(71));
            let grit = p_fbm(u, v, 36, 36, 2, s.wrapping_add(139));
            let pits = smoothstep(0.76, 0.95, p_noise(u, v, 28, 28, s.wrapping_add(223)));
            let albedo = mix3([0.35, 0.23, 0.14], [0.58, 0.42, 0.265], strata * 0.72 + grit * 0.28);
            let albedo = mix3(albedo, [0.22, 0.14, 0.085], pits * 0.42);
            let h = clamp01(0.38 + strata * 0.38 + grit * 0.18 - pits * 0.26);
            Sample { albedo, height: h, rough: clamp01(0.78 + grit * 0.16), metal: 0.0, emit: 0.0 }
        }
        MatKind::Slate => {
            // Softly beveled cleaved shale strata (no hard topographic contour rings).
            let (wu, wv) = p_warp(u, v, 2, 0.055, s);
            let shelves = p_fbm(wu, wv, 3, 5, 3, s.wrapping_add(19));
            let bands = (shelves * 2.6 + wv * 1.5).fract();
            let lip = smoothstep(0.0, 0.28, bands) * (1.0 - smoothstep(0.80, 1.0, bands) * 0.35);
            let micro = p_fbm(u, v, 16, 24, 2, s.wrapping_add(167));
            let streak = p_ridged(wu, wv, 4, 10, 2, s.wrapping_add(89));
            let h = clamp01(0.28 + lip * 0.38 + micro * 0.20 + streak * 0.10);
            let tint = p_fbm(wu, wv, 2, 3, 2, s.wrapping_add(311));
            let albedo = mix3([0.075, 0.085, 0.102], [0.175, 0.190, 0.212], tint * 0.52 + h * 0.48);
            Sample { albedo, height: h, rough: lerp(0.68, 0.38, micro * 0.5 + lip * 0.5), metal: 0.0, emit: 0.0 }
        }
        MatKind::Cobbles => {
            let n = if p.cols > 0 { p.cols } else { 6 };
            let (wu, wv) = p_warp(u, v, 4, 0.022, s);
            let w = p_worley(wu, wv, n, n, 0.78, s.wrapping_add(23));
            let bevel = smoothstep(0.03, 0.19, w.edge);
            let dome = (1.0 - (w.f1 * 1.45).min(1.0).powf(2.0)).max(0.0);
            let rock_n = p_fbm(u, v, 14, 14, 2, s.wrapping_add(79));
            let id_f = (w.id & 0xff) as f32 / 255.0;
            let warm = ((w.id >> 8) & 0xff) as f32 / 255.0;
            let stone_c = mix3(
                mix3([0.135, 0.128, 0.122], [0.34, 0.325, 0.30], id_f),
                [0.31, 0.235, 0.18],
                warm * 0.48,
            );
            let stone_c = mix3(stone_c, [stone_c[0] * 1.16, stone_c[1] * 1.14, stone_c[2] * 1.10], rock_n * 0.32);
            let mortar = mix3([0.145, 0.135, 0.115], [0.22, 0.205, 0.175], rock_n);
            let albedo = mix3(mortar, stone_c, bevel);
            let h = clamp01(lerp(0.28 + rock_n * 0.08, 0.44 + dome * 0.42 + rock_n * 0.10, bevel));
            let rough = lerp(0.88, lerp(0.54, 0.76, rock_n), bevel);
            Sample { albedo, height: h, rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Pebbles => {
            // Smooth rounded ovoid river stones of varied warm/tan/slate tones nested in damp sand.
            let n = if p.cols > 0 { p.cols } else { 7 };
            let (wu, wv) = p_warp(u, v, 6, 0.015, s);
            let w1 = p_worley(wu, wv, n, n, 0.88, s.wrapping_add(47));
            let w2 = p_worley(wu, wv, n * 2, n * 2, 0.88, s.wrapping_add(109));
            // Cell-space distance (already scaled by n!).
            let ang = ((w1.id >> 16) & 0xff) as f32 * (std::f32::consts::PI / 255.0);
            let (sa, ca) = ang.sin_cos();
            let rx = w1.dx * ca - w1.dy * sa;
            let ry = w1.dx * sa + w1.dy * ca;
            let ovoid = (rx * rx * 1.35 + ry * ry * 0.85).sqrt();
            let peb1 = smoothstep(0.52, 0.30, ovoid) * smoothstep(0.015, 0.12, w1.edge);
            let peb2 = smoothstep(0.50, 0.24, w2.f1) * (1.0 - peb1);
            let fine = p_fbm(u, v, 24, 24, 2, s.wrapping_add(233));
            let id_f = (w1.id & 0xff) as f32 / 255.0;
            let hue = ((w1.id >> 8) & 0xff) as f32 / 255.0;
            let c1 = mix3(
                mix3([0.14, 0.118, 0.10], [0.48, 0.40, 0.30], id_f),
                [0.24, 0.27, 0.31],
                smoothstep(0.45, 0.85, hue),
            );
            let c2 = mix3([0.16, 0.14, 0.12], [0.36, 0.31, 0.26], (w2.id & 0xff) as f32 / 255.0);
            let bed = mix3([0.095, 0.082, 0.068], [0.16, 0.14, 0.115], fine);
            let albedo = mix3(mix3(bed, c2, peb2 * 0.85), c1, peb1);
            let dome1 = (1.0 - (ovoid * 1.85).min(1.0).powi(2)).max(0.0);
            let h = clamp01(0.18 + peb2 * 0.28 + peb1 * (0.28 + dome1 * 0.46) + fine * 0.05);
            Sample { albedo, height: h, rough: lerp(0.82, 0.32 + fine * 0.16, peb1.max(peb2 * 0.7)), metal: 0.0, emit: 0.0 }
        }
        MatKind::Gravel => {
            // Faceted crushed angular stones with crisp distinct chips rather than TV static.
            let w1 = p_worley(u, v, 14, 14, 0.92, s.wrapping_add(13));
            let w2 = p_worley(u, v, 28, 28, 0.92, s.wrapping_add(61));
            let macro_n = p_fbm(u, v, 3, 3, 2, s.wrapping_add(127));
            let chip1 = smoothstep(0.015, 0.15, w1.edge);
            let id1 = (w1.id & 0xff) as f32 / 255.0;
            let warm1 = ((w1.id >> 8) & 0xff) as f32 / 255.0;
            let id2 = (w2.id & 0xff) as f32 / 255.0;
            let c1 = mix3(mix3([0.13, 0.125, 0.12], [0.39, 0.365, 0.33], id1), [0.35, 0.285, 0.22], warm1 * 0.38);
            let c2 = mix3([0.09, 0.085, 0.08], [0.27, 0.25, 0.23], id2);
            let albedo = mix3(mix3(c2, c1, chip1), [0.19, 0.17, 0.15], macro_n * 0.22);
            let facet = clamp01(0.42 + (w1.dx * (id1 - 0.5) + w1.dy * (warm1 - 0.5)) * 1.1);
            let h = clamp01(lerp(0.18 + id2 * 0.22, 0.42 + facet * 0.44, chip1));
            Sample { albedo, height: h, rough: lerp(0.78, 0.94, id1), metal: 0.0, emit: 0.0 }
        }
        MatKind::Sand => {
            // Wind-drifted asymmetric ripples with organic interference and subtle quartz glints.
            let (wu, wv) = p_warp(u, v, 2, 0.09, s);
            let drift = p_fbm(wu, wv, 3, 2, 3, s.wrapping_add(43));
            let phase = (wv * 8.0 + drift * 1.45 + (wu * 2.0 * std::f32::consts::PI).sin() * 0.28) * std::f32::consts::TAU;
            let ripple = (phase.sin() * 0.5 + 0.5).powf(1.35);
            let ripple_b = (((wv * 5.0 - wu * 1.0 + drift * 0.9) * std::f32::consts::TAU).sin() * 0.5 + 0.5) * 0.28;
            let rip = clamp01(ripple * 0.8 + ripple_b);
            let grain = p_noise(u, v, 160, 160, s.wrapping_add(197));
            let sparkle = smoothstep(0.985, 1.0, p_noise(u, v, 224, 224, s.wrapping_add(281)));
            let albedo = mix3([0.44, 0.345, 0.215], [0.64, 0.525, 0.345], rip * 0.45 + drift * 0.35 + grain * 0.2);
            let rough = clamp01(lerp(0.88, 0.72, grain) - sparkle * 0.65);
            let h = clamp01(0.28 + rip * 0.46 + drift * 0.14 + grain * 0.10);
            Sample { albedo, height: h, rough, metal: 0.0, emit: 0.0 }
        }
        _ => Sample { albedo: [0.5; 3], height: 0.5, rough: 0.5, metal: 0.0, emit: 0.0 },
    }
}

fn eval_planks(
    u: f32,
    v: f32,
    rows: i32,
    cols: i32,
    p: &MaterialParams,
    seed: u32,
    dark: [f32; 3],
    light: [f32; 3],
    pore_amt: f32,
) -> Sample {
    let cell = brick_grid(u, v, cols, rows, 0.37, seed);
    let sd = box_sdf(cell.lx, cell.ly, 0.495, 0.480, 0.015);
    let seam = smoothstep(-0.016, 0.008, sd);
    let jx = (cell.id & 0xff) as f32 / 255.0;
    let jy = ((cell.id >> 8) & 0xff) as f32 / 255.0;
    let shade = lerp(0.80, 1.18, ((cell.id >> 16) & 0xff) as f32 / 255.0);
    let warm = ((cell.id >> 24) & 0xff) as f32 / 255.0;
    let (tone, h, pores) = wood_grain(cell.ly + jx, u * 0.5 + jy, 6.0, pore_amt, cell.id);
    let end_d = (cell.lx.abs() - 0.435).abs();
    let nail_y = (cell.ly.abs() - 0.24).abs();
    let nail = smoothstep(0.028, 0.014, (end_d * end_d + nail_y * nail_y).sqrt()) * if p.rivets > 0.0 { 1.0 } else { 0.0 };
    let base = mix3(dark, light, clamp01(tone * 0.8 + warm * 0.18));
    let end_dark = smoothstep(0.36, 0.50, cell.lx.abs()) * 0.18;
    let plank_col = [base[0] * shade * (1.0 - end_dark), base[1] * shade * lerp(0.95, 1.04, warm) * (1.0 - end_dark), base[2] * shade * (1.0 - end_dark)];
    let mut albedo = mix3(plank_col, [0.068, 0.042, 0.024], seam * 0.82);
    albedo = mix3(albedo, [0.16, 0.165, 0.175], nail * 0.9);
    let bevel = smoothstep(-0.045, 0.008, sd);
    let rough = lerp(lerp(0.68, 0.44, tone) + pores * 0.16, 0.84, seam);
    let height = lerp(h * 0.65 + 0.34 - bevel * 0.16 - nail * 0.06, 0.22, seam);
    Sample { albedo, height, rough: lerp(rough, 0.38, nail), metal: nail * 0.85, emit: 0.0 }
}
