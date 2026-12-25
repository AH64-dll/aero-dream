//! Ground/nature (7) and masonry/architectural (9) procedural PBR materials.
use crate::mat::{MatKind, MaterialParams, Sample};
use crate::noise::{
    box_sdf, brick_grid, clamp01, hex_grid, lerp, mix3, p_fbm, p_noise, p_ridged, p_warp,
    p_worley, smoothstep,
};

pub fn eval(kind: MatKind, u: f32, v: f32, p: &MaterialParams) -> Sample {
    let s = p.seed.wrapping_mul(257).wrapping_add(31);
    match kind {
        MatKind::Mud => {
            let (wu, wv) = p_warp(u, v, 3, 0.075, s);
            let macro_n = p_fbm(wu, wv, 2, 2, 4, s);
            let damp_n = p_fbm(u, v, 3, 3, 3, s.wrapping_add(23));
            let globs = p_worley(wu, wv, 6, 6, 0.85, s.wrapping_add(47));
            let grit = p_fbm(u, v, 24, 24, 2, s.wrapping_add(131));
            let cracks = p_ridged(wu, wv, 5, 5, 3, s.wrapping_add(97));
            let pool = smoothstep(0.36, 0.16, macro_n * 0.65 + damp_n * 0.35);
            let h = clamp01(lerp(0.34 + (1.0 - globs.f1) * 0.28 + grit * 0.18 - cracks * 0.12, 0.26, pool * 0.65));
            let base = mix3([0.088, 0.056, 0.032], [0.168, 0.114, 0.068], macro_n * 0.6 + grit * 0.4);
            let albedo = mix3(base, [0.052, 0.034, 0.020], pool * 0.48);
            let rough = lerp(0.56 + grit * 0.12, 0.08, pool);
            Sample { albedo, height: h, rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Dirt => {
            let macro_n = p_fbm(u, v, 2, 2, 4, s);
            let clods = p_worley(u, v, 10, 10, 0.9, s.wrapping_add(53));
            let grit = p_fbm(u, v, 32, 32, 3, s.wrapping_add(131));
            let pebbles = smoothstep(0.16, 0.05, p_worley(u, v, 18, 18, 0.92, s.wrapping_add(191)).f1);
            let base = mix3([0.11, 0.072, 0.042], [0.24, 0.165, 0.102], macro_n * 0.55 + grit * 0.45);
            let albedo = mix3(base, [0.28, 0.25, 0.21], pebbles * 0.45);
            let h = clamp01(0.32 + (1.0 - clods.f1).max(0.0) * 0.30 + grit * 0.24 + pebbles * 0.14);
            Sample { albedo, height: h, rough: clamp01(0.86 + grit * 0.12 - pebbles * 0.14), metal: 0.0, emit: 0.0 }
        }
        MatKind::Grass => {
            // Fine anisotropic overlapping blades with organic dry/clover color shifts (no dimpled grid).
            let patch = p_fbm(u, v, 2, 2, 3, s);
            let (wu, wv) = p_warp(u, v, 4, 0.06, s.wrapping_add(17));
            let blades_a = p_fbm(wu, wv, 36, 10, 3, s.wrapping_add(37));
            let blades_b = p_fbm(wu * 0.7 + wv * 0.7, wv * 0.7 - wu * 0.7, 12, 42, 2, s.wrapping_add(89));
            let tip = clamp01(blades_a * 0.58 + blades_b * 0.52);
            let soil_m = smoothstep(0.32, 0.12, patch * 0.55 + tip * 0.55) * 0.55;
            let lush = mix3([0.045, 0.088, 0.020], [0.150, 0.240, 0.048], tip);
            let dry = mix3([0.120, 0.145, 0.038], [0.225, 0.215, 0.068], tip);
            let grass_c = mix3(lush, dry, smoothstep(0.45, 0.85, patch));
            let albedo = mix3(grass_c, [0.105, 0.075, 0.040], soil_m);
            let h = clamp01(lerp(0.28 + tip * 0.62, 0.18, soil_m));
            Sample { albedo, height: h, rough: lerp(0.74, 0.92, soil_m), metal: 0.0, emit: 0.0 }
        }
        MatKind::Moss => {
            let mound = p_fbm(u, v, 4, 4, 4, s);
            let clump = p_worley(u, v, 14, 14, 0.9, s.wrapping_add(73));
            let velvet = p_fbm(u, v, 40, 40, 3, s.wrapping_add(163));
            let fleck = smoothstep(0.78, 0.95, p_noise(u, v, 24, 24, s.wrapping_add(239)));
            let h = clamp01(0.18 + mound * 0.42 + (1.0 - clump.f1).max(0.0) * 0.30 + velvet * 0.18);
            let dark = [0.028, 0.056, 0.014];
            let bright = [0.145, 0.230, 0.036];
            let albedo = mix3(mix3(dark, bright, clamp01(h * 0.92)), [0.18, 0.13, 0.045], fleck * 0.32);
            Sample { albedo, height: h, rough: 0.93, metal: 0.0, emit: 0.0 }
        }
        MatKind::Snow => {
            // Diagonal warped wind sastrugi with subtle cool crevices and fine sparkle.
            let (wu, wv) = p_warp(u, v, 2, 0.11, s);
            let drift = (((wu + wv * 2.0) + p_fbm(wu, wv, 2, 2, 3, s) * 1.1) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let soft = p_fbm(wu, wv, 8, 8, 2, s.wrapping_add(61));
            let sparkle = smoothstep(0.968, 1.0, p_noise(u, v, 200, 200, s.wrapping_add(271)));
            let albedo = mix3([0.64, 0.72, 0.84], [0.89, 0.90, 0.92], clamp01(drift * 0.52 + soft * 0.48));
            let rough = clamp01(lerp(0.66, 0.84, soft) - sparkle * 0.62);
            Sample { albedo, height: clamp01(0.18 + drift * 0.50 + soft * 0.28), rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Ice => {
            let (wu, wv) = p_warp(u, v, 3, 0.08, s);
            let crack_a = p_ridged(wu, wv, 3, 3, 3, s.wrapping_add(19));
            let crack_b = p_ridged(wu, wv, 5, 5, 2, s.wrapping_add(67));
            let c_mask = smoothstep(0.89, 0.975, crack_a).max(smoothstep(0.92, 0.985, crack_b) * 0.65);
            let frost = p_fbm(wu, wv, 5, 5, 3, s.wrapping_add(149));
            let deep = mix3([0.16, 0.42, 0.62], [0.52, 0.72, 0.84], frost);
            let albedo = mix3(deep, [0.90, 0.94, 0.97], clamp01(c_mask * 0.90));
            let rough = clamp01(0.05 + frost * 0.14 + c_mask * 0.48);
            Sample { albedo, height: clamp01(0.80 + frost * 0.08 - c_mask * 0.42), rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::Lava => {
            // Flowing molten fissure network through dark basalt crust (no single-spot dragon repeat).
            let (wu, wv) = p_warp(u, v, 2, 0.14, s);
            let r1 = p_ridged(wu, wv, 3, 3, 3, s.wrapping_add(11));
            let r2 = p_ridged(wu, wv, 5, 5, 2, s.wrapping_add(67));
            let cr = p_fbm(wu, wv, 8, 8, 3, s.wrapping_add(97));
            let heat_raw = r1 * 0.65 + r2 * 0.45 - cr * 0.18;
            let fissure = smoothstep(0.46, 0.68, heat_raw);
            let core_hot = smoothstep(0.62, 0.84, heat_raw);
            let rock_col = mix3([0.024, 0.020, 0.024], [0.095, 0.072, 0.060], cr);
            let rim_col = [0.82, 0.12, 0.008];
            let glow_col = mix3(rim_col, [1.0, 0.86, 0.28], core_hot);
            let albedo = mix3(rock_col, glow_col, fissure);
            let h = clamp01(lerp(0.56 + cr * 0.42, 0.08, fissure));
            Sample { albedo, height: h, rough: lerp(0.88, 0.22, fissure), metal: 0.0, emit: fissure * 0.62 + core_hot * 0.38 }
        }
        MatKind::ClayBrick => {
            eval_brick(u, v, p, s, false)
        }
        MatKind::OldBrick => {
            eval_brick(u, v, p, s, true)
        }
        MatKind::Concrete => {
            // Subtle architectural concrete with soft curing blotches, faint tie seams, and sand pores.
            let macro_n = p_fbm(u, v, 2, 2, 4, s);
            let fine = p_fbm(u, v, 20, 20, 3, s.wrapping_add(73));
            let pores = smoothstep(0.84, 0.98, p_noise(u, v, 48, 48, s.wrapping_add(137)));
            let tie_x = (u - 0.5).abs();
            let tie_y = (v - 0.5).abs();
            let tie = smoothstep(0.026, 0.012, (tie_x * tie_x + tie_y * tie_y).sqrt()) * 0.0;
            let seam = smoothstep(0.492, 0.499, (u - 0.5).abs()).max(smoothstep(0.492, 0.499, (v - 0.5).abs())) * 0.25;
            let base = mix3([0.30, 0.30, 0.29], [0.46, 0.455, 0.435], macro_n * 0.55 + fine * 0.45);
            let albedo = mix3(base, [0.22, 0.22, 0.21], pores * 0.28 + seam + tie);
            let h = clamp01(0.48 + macro_n * 0.16 + fine * 0.14 - pores * 0.22 - seam * 0.2);
            Sample { albedo, height: h, rough: clamp01(0.72 + fine * 0.18 + pores * 0.08), metal: 0.0, emit: 0.0 }
        }
        MatKind::Plaster => {
            let (wu, wv) = p_warp(u, v, 2, 0.06, s);
            let trowel = p_ridged(wu, wv, 4, 3, 3, s);
            let soft = p_fbm(wu, wv, 4, 4, 4, s.wrapping_add(37));
            let grit = p_fbm(u, v, 36, 36, 2, s.wrapping_add(149));
            let albedo = mix3([0.55, 0.50, 0.43], [0.74, 0.69, 0.62], soft * 0.65 + trowel * 0.2 + grit * 0.15);
            let h = clamp01(0.32 + trowel * 0.30 + soft * 0.28 + grit * 0.10);
            Sample { albedo, height: h, rough: lerp(0.84, 0.66, soft), metal: 0.0, emit: 0.0 }
        }
        MatKind::PaintedWall => {
            let macro_n = p_fbm(u, v, 2, 2, 3, s);
            let roller = p_fbm(u, v, 40, 40, 2, s.wrapping_add(101));
            let base = mix3([0.56, 0.59, 0.61], [0.67, 0.69, 0.70], macro_n * 0.5 + roller * 0.5);
            let h = clamp01(0.42 + roller * 0.36 + macro_n * 0.10);
            Sample { albedo: base, height: h, rough: lerp(0.54, 0.36, roller), metal: 0.0, emit: 0.0 }
        }
        MatKind::RoofTiles => {
            let cols = if p.cols > 0 { p.cols } else { 4 };
            let rows = if p.rows > 0 { p.rows } else { 4 };
            let cell = brick_grid(u, v, cols, rows, 0.5, s);
            let arch = (cell.lx * std::f32::consts::PI).cos().max(0.0);
            let lap = smoothstep(-0.5, -0.32, cell.ly);
            let gap = smoothstep(0.44, 0.50, cell.lx.abs());
            let grime = p_fbm(u, v, 8, 8, 3, s.wrapping_add(199));
            let var = lerp(0.76, 1.20, (cell.id & 0xff) as f32 / 255.0);
            let terra = mix3([0.28, 0.095, 0.048], [0.47, 0.185, 0.092], arch * 0.6 + grime * 0.4);
            let tile_c = [terra[0] * var, terra[1] * var, terra[2] * var];
            let shadow_c = [0.068, 0.036, 0.022];
            let m = clamp01((1.0 - lap) * 0.68 + gap * 0.80);
            let albedo = mix3(tile_c, shadow_c, m);
            let h = clamp01(lerp(0.28 + arch * 0.54 + (0.5 - cell.ly) * 0.24, 0.10, gap) - (1.0 - lap) * 0.16);
            Sample { albedo, height: h, rough: lerp(0.66, 0.88, grime * 0.6 + m * 0.4), metal: 0.0, emit: 0.0 }
        }
        MatKind::FloorTiles => {
            let cols = if p.cols > 0 { p.cols } else { 2 };
            let rows = if p.rows > 0 { p.rows } else { 2 };
            let cell = brick_grid(u, v, cols, rows, 0.0, s);
            let sd = box_sdf(cell.lx, cell.ly, 0.484, 0.484, 0.025);
            let grout = smoothstep(-0.016, 0.009, sd);
            let (wu, wv) = p_warp(u, v, 4, 0.05, s.wrapping_add(31));
            let mottle = p_fbm(wu, wv, 5, 5, 3, s.wrapping_add(59));
            let id_f = (cell.id & 0xff) as f32 / 255.0;
            let checker = ((cell.col + cell.row) & 1) as f32;
            let tile_a = mix3([0.48, 0.45, 0.40], [0.60, 0.57, 0.51], mottle * 0.65 + id_f * 0.35);
            let tile_b = mix3([0.36, 0.35, 0.33], [0.47, 0.45, 0.42], mottle * 0.65 + id_f * 0.35);
            let tile_c = mix3(tile_a, tile_b, checker * 0.45);
            let albedo = mix3(tile_c, [0.24, 0.23, 0.215], grout);
            let rough = lerp(0.18 + mottle * 0.16, 0.88, grout);
            let h = lerp(0.80 - smoothstep(-0.055, 0.008, sd) * 0.14 + mottle * 0.04, 0.18, grout);
            Sample { albedo, height: clamp01(h), rough, metal: 0.0, emit: 0.0 }
        }
        MatKind::HexagonTiles => {
            let n = if p.cols > 0 { p.cols } else { 4 };
            let (edge, id, _, _) = hex_grid(u, v, n, n, s);
            let grout = smoothstep(0.055, 0.012, edge);
            let bevel = smoothstep(0.015, 0.12, edge);
            let id_f = (id & 0xff) as f32 / 255.0;
            let n_fine = p_fbm(u, v, 14, 14, 2, s.wrapping_add(113));
            let tile_c = mix3([0.20, 0.27, 0.31], [0.35, 0.44, 0.48], id_f * 0.6 + n_fine * 0.4);
            let albedo = mix3(tile_c, [0.54, 0.53, 0.50], grout);
            let h = clamp01(lerp(0.20, 0.58 + bevel * 0.30 + n_fine * 0.05, 1.0 - grout));
            Sample { albedo, height: h, rough: lerp(0.24 + n_fine * 0.12, 0.86, grout), metal: 0.0, emit: 0.0 }
        }
        MatKind::Asphalt => {
            let macro_n = p_fbm(u, v, 3, 3, 4, s);
            let agg = p_worley(u, v, 36, 36, 0.95, s.wrapping_add(31));
            let speck = (agg.id & 0xff) as f32 / 255.0;
            let tar = p_ridged(u, v, 4, 4, 3, s.wrapping_add(173));
            let crack = smoothstep(0.88, 0.97, tar);
            let base = mix3([0.044, 0.044, 0.048], [0.118, 0.118, 0.124], macro_n * 0.52 + speck * 0.48);
            let albedo = mix3(base, [0.020, 0.020, 0.022], crack * 0.78);
            let h = clamp01(0.38 + (1.0 - agg.f1).max(0.0) * 0.34 + macro_n * 0.18 - crack * 0.34);
            Sample { albedo, height: h, rough: clamp01(0.82 - macro_n * 0.18 + crack * 0.08), metal: 0.0, emit: 0.0 }
        }
        _ => Sample { albedo: [0.5; 3], height: 0.5, rough: 0.5, metal: 0.0, emit: 0.0 },
    }
}

fn eval_brick(u: f32, v: f32, p: &MaterialParams, seed: u32, old: bool) -> Sample {
    let cols = if p.cols > 0 { p.cols } else { 4 };
    let rows = if p.rows > 0 { p.rows } else { 10 };
    let (wu, wv) = if old { p_warp(u, v, 8, 0.012, seed) } else { (u, v) };
    let cell = brick_grid(wu, wv, cols, rows, 0.5, seed);
    let edge_noise = (p_fbm(u, v, 24, 24, 2, seed.wrapping_add(89)) - 0.5) * if old { 0.065 } else { 0.022 };
    let sd = box_sdf(cell.lx, cell.ly, 0.468, 0.422, 0.05) + edge_noise;
    let mortar = smoothstep(-0.028, 0.016, sd);
    let id1 = (cell.id & 0xff) as f32 / 255.0;
    let id2 = ((cell.id >> 8) & 0xff) as f32 / 255.0;
    let surf = p_fbm(u, v, 20, 20, 3, seed.wrapping_add(163));
    let pits = smoothstep(if old { 0.62 } else { 0.78 }, 0.94, p_noise(u, v, 44, 44, seed.wrapping_add(233)));
    let clay_dark = if old { [0.165, 0.072, 0.048] } else { [0.24, 0.078, 0.042] };
    let clay_light = if old { [0.34, 0.165, 0.105] } else { [0.43, 0.155, 0.082] };
    let mut brick_c = mix3(clay_dark, clay_light, id1 * 0.65 + surf * 0.35);
    if old {
        // Soot, efflorescence, and faded lime variation on aged brick.
        let soot = smoothstep(0.6, 0.85, id2);
        brick_c = mix3(brick_c, [0.11, 0.09, 0.075], soot * 0.48);
        let eff = smoothstep(0.72, 0.92, p_fbm(u, v, 6, 6, 3, seed.wrapping_add(317)));
        brick_c = mix3(brick_c, [0.48, 0.45, 0.41], eff * 0.35);
    }
    brick_c = mix3(brick_c, [brick_c[0] * 0.68, brick_c[1] * 0.68, brick_c[2] * 0.68], pits * 0.42);
    let mortar_c = mix3(
        if old { [0.24, 0.22, 0.185] } else { [0.34, 0.32, 0.285] },
        [0.44, 0.41, 0.36],
        surf,
    );
    let albedo = mix3(brick_c, mortar_c, mortar);
    let chip = if old { pits * 0.28 } else { pits * 0.10 };
    let h = clamp01(lerp(0.66 + surf * 0.22 - chip - smoothstep(-0.08, 0.01, sd) * 0.18, 0.14 + surf * 0.1, mortar));
    let rough = clamp01(lerp(if old { 0.84 } else { 0.76 } + surf * 0.12, 0.94, mortar));
    Sample { albedo, height: h, rough, metal: 0.0, emit: 0.0 }
}
