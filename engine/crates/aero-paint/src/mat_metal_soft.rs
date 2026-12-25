//! Metals (6) and soft/organic/manufactured (7) procedural PBR materials.
use crate::mat::{MatKind, MaterialParams, Sample};
use crate::noise::{
    box_sdf, brick_grid, clamp01, lerp, mix3, p_fbm, p_noise, p_warp, p_worley,
    smoothstep,
};

pub fn eval(kind: MatKind, u: f32, v: f32, p: &MaterialParams) -> Sample {
    let s = p.seed.wrapping_mul(313).wrapping_add(59);
    match kind {
        MatKind::BrushedSteel => {
            let streak = p_fbm(u, v, 2, 96, 3, s);
            let macro_n = p_fbm(u, v, 3, 3, 2, s.wrapping_add(73));
            let albedo = mix3([0.52, 0.54, 0.57], [0.70, 0.72, 0.75], streak * 0.65 + macro_n * 0.35);
            let rough = clamp01(0.16 + streak * 0.18 + macro_n * 0.08);
            Sample { albedo, height: clamp01(0.45 + streak * 0.16), rough, metal: 1.0, emit: 0.0 }
        }
        MatKind::RustyIron => {
            // Broad organic oxidation with fine iron pitting (low contrast across 4x4 tiles).
            let (wu, wv) = p_warp(u, v, 2, 0.14, s.wrapping_add(17));
            let n = p_fbm(wu, wv, 2, 2, 3, s);
            let pit = p_fbm(u, v, 18, 18, 2, s.wrapping_add(83));
            let iron = mix3([0.20, 0.21, 0.23], [0.34, 0.36, 0.38], n * 0.55 + pit * 0.45);
            let rm = smoothstep(0.32 - p.rust * 0.25, 0.68 - p.rust * 0.22, n * 0.68 + pit * 0.32);
            let rust_col = mix3([0.13, 0.048, 0.018], [0.31, 0.115, 0.036], pit * 0.65 + n * 0.35);
            let albedo = mix3(iron, rust_col, rm);
            let rough = lerp(0.30 + pit * 0.16, 0.86 + pit * 0.10, rm);
            let h = clamp01(lerp(0.56 + n * 0.10 - pit * 0.08, 0.44 - pit * 0.16, rm));
            Sample { albedo, height: h, rough, metal: lerp(0.95, 0.05, rm), emit: 0.0 }
        }
        MatKind::Copper => {
            let streak = p_fbm(u, v, 2, 48, 2, s);
            let (wu, wv) = p_warp(u, v, 2, 0.09, s.wrapping_add(19));
            let n = p_fbm(wu, wv, 2, 2, 3, s.wrapping_add(67));
            let patina = smoothstep(0.84 - p.age * 0.52, 0.96 - p.age * 0.42, n);
            let cu = mix3([0.74, 0.28, 0.17], [0.95, 0.42, 0.27], streak * 0.45 + n * 0.55);
            let verdigris = mix3([0.14, 0.34, 0.28], [0.24, 0.48, 0.40], n);
            let albedo = mix3(cu, verdigris, patina);
            let rough = lerp(0.16 + streak * 0.14, 0.78, patina);
            let metal = lerp(1.0, 0.05, patina);
            Sample { albedo, height: clamp01(0.5 + streak * 0.08 - patina * 0.08), rough, metal, emit: 0.0 }
        }
        MatKind::Gold => {
            let streak = p_fbm(u, v, 3, 36, 2, s);
            let micro = p_fbm(u, v, 8, 8, 2, s.wrapping_add(101));
            let albedo = mix3([0.88, 0.46, 0.075], [1.0, 0.62, 0.13], micro * 0.55 + streak * 0.45);
            let rough = clamp01(0.10 + streak * 0.10 + micro * 0.06);
            Sample { albedo, height: clamp01(0.5 + micro * 0.08), rough, metal: 1.0, emit: 0.0 }
        }
        MatKind::PaintedMetal => {
            let chips = p.chips.clamp(0.15, 0.95);
            let (wu, wv) = p_warp(u, v, 2, 0.10, s.wrapping_add(37));
            let n_macro = p_fbm(wu, wv, 2, 2, 3, s);
            let n_fine = p_fbm(u, v, 14, 14, 2, s.wrapping_add(109));
            let speck = p_noise(u, v, 32, 32, s.wrapping_add(149));
            let wear_f = n_macro * 0.36 + n_fine * 0.38 + speck * 0.34;
            let chip_m = smoothstep(0.80 - chips * 0.34, 0.85 - chips * 0.32, wear_f);
            let paint_c = mix3([0.10, 0.22, 0.30], [0.16, 0.32, 0.41], n_macro);
            let bare_steel = mix3([0.56, 0.58, 0.62], [0.72, 0.74, 0.77], n_fine);
            let primer = [0.28, 0.14, 0.10];
            let rim = smoothstep(0.0, 0.45, chip_m) * (1.0 - smoothstep(0.55, 1.0, chip_m));
            let albedo = mix3(mix3(paint_c, primer, rim * 0.55), bare_steel, chip_m);
            let rough = lerp(0.28 + n_macro * 0.10, 0.24, chip_m);
            let h = clamp01(lerp(0.66 + n_macro * 0.06, 0.32 + n_fine * 0.08, chip_m));
            Sample { albedo, height: h, rough, metal: chip_m, emit: 0.0 }
        }
        MatKind::SheetMetal => {
            let cols = if p.cols > 0 { p.cols } else { 2 };
            let rows = if p.rows > 0 { p.rows } else { 2 };
            let cell = brick_grid(u, v, cols, rows, 0.0, s);
            let sd = box_sdf(cell.lx, cell.ly, 0.488, 0.488, 0.018);
            let seam = smoothstep(-0.016, 0.008, sd);
            let rx = (cell.lx.abs() - 0.432).abs();
            let ry = (cell.ly.abs() - 0.432).abs();
            let tx = ((cell.lx * 6.0).fract() - 0.5).abs();
            let ty = ((cell.ly * 6.0).fract() - 0.5).abs();
            let d_h = (ry * ry + (tx / 6.0).powi(2)).sqrt();
            let d_v = (rx * rx + (ty / 6.0).powi(2)).sqrt();
            let rivet_d = d_h.min(d_v);
            let rivet = if p.rivets > 0.0 { smoothstep(0.026, 0.009, rivet_d) } else { 0.0 };
            let brush = p_fbm(u, v, 2, 48, 2, s.wrapping_add(53));
            let oil_can = p_fbm(u, v, 3, 3, 2, s.wrapping_add(89));
            let var = lerp(0.90, 1.10, (cell.id & 0xff) as f32 / 255.0);
            let steel = mix3([0.39, 0.41, 0.44], [0.56, 0.58, 0.62], brush * 0.55 + oil_can * 0.45);
            let mut albedo = [steel[0] * var, steel[1] * var, steel[2] * var];
            albedo = mix3(albedo, [0.10, 0.11, 0.12], seam * 0.80);
            albedo = mix3(albedo, [0.64, 0.66, 0.69], rivet * 0.45);
            let h = clamp01(lerp(0.54 + oil_can * 0.09 + brush * 0.04 + rivet * 0.36, 0.18, seam));
            Sample { albedo, height: h, rough: lerp(0.24 + brush * 0.14, 0.68, seam), metal: 1.0 - seam * 0.45, emit: 0.0 }
        }
        MatKind::Plastic => {
            let macro_n = p_fbm(u, v, 4, 4, 2, s);
            let micro = p_noise(u, v, 128, 128, s.wrapping_add(97));
            let albedo = mix3([0.14, 0.34, 0.60], [0.19, 0.41, 0.68], macro_n * 0.5 + micro * 0.5);
            Sample { albedo, height: clamp01(0.5 + micro * 0.04), rough: 0.22 + micro * 0.08, metal: 0.0, emit: 0.0 }
        }
        MatKind::Rubber => {
            let n = p_fbm(u, v, 12, 12, 3, s);
            let micro = p_noise(u, v, 96, 96, s.wrapping_add(149));
            let albedo = mix3([0.036, 0.036, 0.038], [0.068, 0.068, 0.072], n * 0.6 + micro * 0.4);
            Sample { albedo, height: clamp01(0.45 + n * 0.14 + micro * 0.1), rough: 0.62 + micro * 0.18, metal: 0.0, emit: 0.0 }
        }
        MatKind::Leather => {
            let (wu, wv) = p_warp(u, v, 5, 0.025, s);
            let cells = p_worley(wu, wv, 18, 18, 0.88, s.wrapping_add(29));
            let macro_n = p_fbm(u, v, 2, 2, 3, s.wrapping_add(89));
            let crease = smoothstep(0.055, 0.0, cells.edge);
            let dome = (1.0 - cells.f1.min(1.0)).max(0.0);
            let base = mix3([0.12, 0.056, 0.026], [0.26, 0.135, 0.062], macro_n * 0.6 + dome * 0.4);
            let albedo = mix3(base, [0.068, 0.034, 0.016], crease * 0.48);
            let h = clamp01(0.36 + dome * 0.40 - crease * 0.18 + macro_n * 0.10);
            Sample { albedo, height: h, rough: clamp01(0.40 + crease * 0.22 + (1.0 - macro_n) * 0.18), metal: 0.0, emit: 0.0 }
        }
        MatKind::Linen => {
            let freq = if p.cols > 0 { p.cols as f32 * 4.0 } else { 28.0 };
            let wx = (u * freq * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let wy = (v * freq * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let over = ((u * freq).floor() as i32 + (v * freq).floor() as i32) & 1;
            let weave = if over == 0 { wx * 0.78 + wy * 0.22 } else { wy * 0.78 + wx * 0.22 };
            let slub = p_fbm(u, v, 4, 24, 2, s) * 0.5 + p_fbm(u, v, 24, 4, 2, s.wrapping_add(47)) * 0.5;
            let albedo = mix3([0.46, 0.41, 0.34], [0.64, 0.59, 0.50], weave * 0.55 + slub * 0.45);
            Sample { albedo, height: clamp01(0.36 + weave * 0.42 + slub * 0.14), rough: 0.86 + (1.0 - weave) * 0.1, metal: 0.0, emit: 0.0 }
        }
        MatKind::Wool => {
            // Soft knitted wool loops without periodic blotch stains.
            let freq = 14.0;
            let (wu, wv) = p_warp(u, v, 6, 0.012, s);
            let knot_x = ((wu * freq + (wv * freq * 0.5).sin() * 0.35) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let knot_y = (wv * freq * 2.0 * std::f32::consts::TAU).cos() * 0.5 + 0.5;
            let fluff = p_fbm(u, v, 28, 28, 3, s.wrapping_add(79));
            let knit = clamp01(knot_x * 0.48 + knot_y * 0.32 + fluff * 0.30);
            let albedo = mix3([0.30, 0.31, 0.33], [0.50, 0.49, 0.46], knit);
            Sample { albedo, height: clamp01(0.32 + knit * 0.48), rough: 0.94, metal: 0.0, emit: 0.0 }
        }
        MatKind::Carpet => {
            let tuft = p_worley(u, v, 34, 34, 0.72, s);
            let macro_n = p_fbm(u, v, 3, 3, 3, s.wrapping_add(113));
            let pile = clamp01((1.0 - tuft.f1 * 1.4).max(0.0) * 0.65 + ((tuft.id & 0xff) as f32 / 255.0) * 0.35);
            let albedo = mix3([0.15, 0.11, 0.095], [0.28, 0.21, 0.18], pile * 0.72 + macro_n * 0.28);
            Sample { albedo, height: clamp01(0.24 + pile * 0.62), rough: 0.95, metal: 0.0, emit: 0.0 }
        }
        MatKind::Cardboard => {
            let rib = ((u * 20.0) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let pulp = p_fbm(u, v, 14, 14, 3, s);
            let fleck = smoothstep(0.84, 0.96, p_noise(u, v, 40, 40, s.wrapping_add(191)));
            let base = mix3([0.29, 0.20, 0.118], [0.43, 0.315, 0.195], pulp * 0.68 + rib * 0.32);
            let albedo = mix3(base, [0.16, 0.11, 0.065], fleck * 0.45);
            Sample { albedo, height: clamp01(0.36 + rib * 0.28 + pulp * 0.22), rough: 0.88 + pulp * 0.08, metal: 0.0, emit: 0.0 }
        }
        _ => Sample { albedo: [0.5; 3], height: 0.5, rough: 0.5, metal: 0.0, emit: 0.0 },
    }
}
