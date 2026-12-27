//! What coasts and gardens are made of: painted and weathered boards, tin roofs, cloth with patterns, fur and
//! feathers, and the bark of palms and old oaks. Those with a colour take `tint=`, and patterns a second `tint2=`.
use crate::mat::{MatKind, MaterialParams, Sample};
use crate::noise::{clamp01, hash01, lerp, mix3, p_fbm, p_noise, p_ridged, p_warp, p_worley, scale3, smoothstep, wrap_i};

/// Threads that go over and under each other, as height from 0 to 1.
fn weave(u: f32, v: f32, threads: f32) -> f32 {
    let (x, y) = (u * threads, v * threads);
    let over = (x.floor() as i32 + y.floor() as i32) & 1 == 0;
    let round = |t: f32| (t.fract() * std::f32::consts::PI).sin().max(0.0);
    if over { round(x) * 0.6 + round(y) * 0.4 } else { round(y) * 0.6 + round(x) * 0.4 }
}

/// Old grey wood with cracks along `u`.
fn grey_wood(u: f32, v: f32, seed: u32) -> ([f32; 3], f32) {
    let fibre = p_fbm(u, v, 3, 64, 3, seed);
    let broad = p_fbm(u, v, 2, 12, 3, seed.wrapping_add(7));
    let crack = smoothstep(0.80, 0.93, p_ridged(u, v, 3, 22, 2, seed.wrapping_add(31)));
    let color = mix3([0.17, 0.145, 0.120], [0.44, 0.40, 0.345], clamp01(fibre * 0.7 + broad * 0.5 - 0.1));
    (scale3(color, 1.0 - 0.65 * crack), clamp01(0.45 + fibre * 0.35 - crack * 0.5))
}

/// Boards that lie on each other, painted. `wear` lets the paint come off.
fn boards(u: f32, v: f32, p: &MaterialParams, rows: i32, laps: bool, s: u32) -> Sample {
    let y = v * rows as f32;
    let row = wrap_i(y.floor() as i32, rows);
    let t = y.fract();
    let own = hash01(row, 3, s);
    let (wood, wood_h) = grey_wood((u + own).fract(), v, s.wrapping_add(11));
    let along = p_fbm(u, v, 5, rows * 3, 3, s.wrapping_add(53));
    let flakes = p_fbm(u, v, 14, rows * 6, 3, s.wrapping_add(71));
    // Paint goes first at the lower edge, where water stays.
    let edge = smoothstep(0.75, 1.0, t) * 0.25 + smoothstep(0.12, 0.0, t) * 0.18;
    let bare = smoothstep(1.02 - p.wear * 0.75, 1.08 - p.wear * 0.72, along * 0.55 + flakes * 0.45 + edge + 0.12);
    let paint = scale3([0.86, 0.86, 0.84], lerp(0.90, 1.04, own) * (0.94 + 0.10 * along));
    let paint = match p.tint {
        Some(c) => [paint[0] * c[0], paint[1] * c[1], paint[2] * c[2]],
        None => paint,
    };
    let color = mix3(paint, wood, bare);
    let gap = if laps { smoothstep(0.045, 0.0, t) } else { smoothstep(0.035, 0.012, t.min(1.0 - t)) };
    // Each board leans out towards its lower edge.
    let form = if laps { 0.20 + 0.55 * t } else { 0.62 };
    Sample {
        albedo: scale3(color, 1.0 - 0.72 * gap),
        height: clamp01(form + 0.10 * lerp(0.5, wood_h, 0.25 + 0.75 * bare) - 0.05 * bare - 0.35 * gap),
        rough: lerp(0.52, 0.90, bare),
        metal: 0.0,
        emit: 0.0,
    }
}

pub fn eval(kind: MatKind, u: f32, v: f32, p: &MaterialParams) -> Sample {
    let s = p.seed.wrapping_mul(577).wrapping_add(101);
    let tint = p.tint.unwrap_or([1.0; 3]);
    let second = p.tint2.unwrap_or([0.90, 0.88, 0.82]);
    let matt = |albedo: [f32; 3], height: f32, rough: f32| Sample { albedo, height: clamp01(height), rough, metal: 0.0, emit: 0.0 };
    match kind {
        MatKind::Siding => boards(u, v, p, if p.rows > 0 { p.rows } else { 8 }, true, s),
        MatKind::PaintedPlanks => boards(u, v, p, if p.planks > 0 { p.planks } else { 6 }, false, s),
        MatKind::OldPlanks => {
            let rows = if p.planks > 0 { p.planks } else { 6 };
            let y = v * rows as f32;
            let row = wrap_i(y.floor() as i32, rows);
            let t = y.fract();
            let own = hash01(row, 5, s);
            let (wood, h) = grey_wood((u + own).fract(), (v + own * 0.37).fract(), s.wrapping_add(row as u32 * 17));
            let gap = smoothstep(0.045, 0.015, t.min(1.0 - t));
            let end = ((u + own * 0.7).fract() - 0.5).abs();
            let nail = smoothstep(0.0035, 0.0020, (end - 0.488).abs()) * smoothstep(0.07, 0.04, ((t - 0.5).abs() - 0.28).abs());
            let warm = mix3(wood, [wood[0] * 1.15, wood[1] * 0.94, wood[2] * 0.74], hash01(row, 9, s) * 0.8);
            let color = scale3(warm, lerp(0.76, 1.16, own) * (1.0 - 0.80 * gap));
            matt(mix3([color[0] * tint[0], color[1] * tint[1], color[2] * tint[2]], [0.07, 0.045, 0.03], nail), 0.4 + 0.45 * h - 0.6 * gap, 0.88)
        }
        MatKind::Corrugated => {
            // Waves run along `u`. Rust starts at the seams and runs with the water.
            let waves = if p.rows > 0 { p.rows } else { 10 };
            let wave = 0.5 + 0.5 * (v * waves as f32 * std::f32::consts::TAU).sin();
            let streak = p_fbm(u, v, 2, 40, 3, s);
            let spots = p_fbm(u, v, 6, 6, 4, s.wrapping_add(41));
            let seam = smoothstep(0.012, 0.004, ((u * 2.0).fract() - 0.5).abs());
            let near = smoothstep(0.34, 0.0, ((u * 2.0).fract() - 0.5).abs()) * 0.16;
            let rust = smoothstep(0.86 - p.rust * 0.55, 1.0 - p.rust * 0.50, spots * 0.62 + streak * 0.42 + near + 0.06 * (1.0 - wave));
            let tin = scale3([0.50, 0.52, 0.53], 0.85 + 0.25 * streak);
            let tin = [tin[0] * tint[0], tin[1] * tint[1], tin[2] * tint[2]];
            let brown = mix3([0.13, 0.050, 0.020], [0.36, 0.135, 0.045], p_fbm(u, v, 22, 22, 2, s.wrapping_add(5)));
            Sample {
                albedo: scale3(mix3(tin, brown, rust), 1.0 - 0.6 * seam),
                height: clamp01(0.12 + 0.76 * wave - 0.10 * seam),
                rough: lerp(0.42, 0.90, rust),
                metal: lerp(0.75, 0.0, rust),
                emit: 0.0,
            }
        }
        MatKind::WoodPanel => {
            // Smooth brown boards behind lacquer, as on the sides of old cars.
            let rows = if p.rows > 0 { p.rows } else { 4 };
            let y = v * rows as f32;
            let row = wrap_i(y.floor() as i32, rows);
            let t = y.fract();
            let (wu, wv) = p_warp(u, v, 3, 0.02, s.wrapping_add(row as u32));
            let ring = 0.5 + 0.5 * ((wv * 26.0 + p_fbm(wu, wv, 2, 5, 3, s) * 7.0) * std::f32::consts::TAU).sin();
            let fibre = p_fbm(u, v, 3, 90, 2, s.wrapping_add(3));
            let color = mix3([0.20, 0.085, 0.030], [0.46, 0.235, 0.090], clamp01(ring * 0.5 + fibre * 0.6 - 0.05));
            let gap = smoothstep(0.03, 0.01, t.min(1.0 - t));
            let color = scale3(color, lerp(0.88, 1.10, hash01(row, 1, s)) * (1.0 - 0.75 * gap));
            matt([color[0] * tint[0], color[1] * tint[1], color[2] * tint[2]], 0.6 - 0.4 * gap, 0.34)
        }
        MatKind::Stripes => {
            // As wide as each other, but for `age`, which makes the second kind narrower.
            let count = if p.cols > 0 { p.cols } else { 6 };
            let t = (u * count as f32).fract();
            let part = 0.5 * (1.0 - 0.8 * p.age);
            let is_second = smoothstep(0.0, 0.012, t) * smoothstep(part, part - 0.012, t);
            let thread = weave(u, v, 128.0);
            let color = scale3(mix3(tint, second, is_second), 0.72 + 0.34 * thread);
            matt(scale3(color, 0.92 + 0.14 * p_fbm(u, v, 4, 4, 3, s)), 0.35 + 0.4 * thread, 0.93)
        }
        MatKind::Checks => {
            // Where two coloured stripes cross it is dark, where one is it is half as dark.
            let count = if p.cols > 0 { p.cols } else { 8 };
            let on = |t: f32| smoothstep(0.0, 0.02, t.fract()) * smoothstep(0.5, 0.48, t.fract());
            let (a, b) = (on(u * count as f32), on(v * count as f32));
            let thread = weave(u, v, 128.0);
            let color = scale3(mix3(second, tint, (a + b) * 0.5), 0.74 + 0.32 * thread);
            matt(scale3(color, 0.92 + 0.14 * p_fbm(u, v, 4, 4, 3, s)), 0.35 + 0.4 * thread, 0.93)
        }
        MatKind::Net | MatKind::ChainLink | MatKind::Screen => {
            // Two sets of threads that cross, each going over and under the other. `cols` is how many holes there are.
            let (count, thick, slants) = match kind {
                MatKind::Net => (12, 0.13, true),
                MatKind::ChainLink => (8, 0.07, true),
                _ => (32, 0.22, false),
            };
            let count = if p.cols > 0 { p.cols } else { count } as f32;
            let (a, b) = if slants { ((u + v) * count, (u - v) * count) } else { (u * count, v * count) };
            let off = |t: f32| (t - t.round()).abs();
            let round = |t: f32| (1.0 - (off(t) / thick).powi(2)).max(0.0).sqrt();
            let lifts = |t: f32, n: f32| 0.75 + 0.25 * ((t + n.round()) * std::f32::consts::PI).cos();
            // Cord is thicker where it is tied.
            let knot = if kind == MatKind::Net { (1.0 - (off(a).hypot(off(b)) / (thick * 1.7)).powi(2)).max(0.0).sqrt() } else { 0.0 };
            let height = (round(a) * lifts(b, a)).max(round(b) * lifts(a, b)).max(knot);
            let (color, rough, metal) = match kind {
                MatKind::Net => ([0.36, 0.31, 0.22], 0.9, 0.0),
                _ => ([0.55, 0.57, 0.58], 0.45, 0.8),
            };
            let twist = 0.85 + 0.15 * ((a - b) * 9.0 * std::f32::consts::PI).sin();
            let color = [color[0] * tint[0], color[1] * tint[1], color[2] * tint[2]];
            Sample { albedo: scale3(color, (0.55 + 0.45 * height) * twist), height, rough, metal, emit: 0.0 }
        }
        MatKind::Fur => {
            // Hairs along `u`.
            let (wu, wv) = p_warp(u, v, 5, 0.035, s);
            let hair = p_ridged(wu, wv, 7, 72, 3, s.wrapping_add(3));
            let fine = p_noise(wu, wv, 14, 160, s.wrapping_add(17));
            let tuft = p_fbm(wu, wv, 5, 14, 3, s.wrapping_add(23));
            let light = 0.45 + 0.42 * hair + 0.22 * fine + 0.30 * tuft;
            matt([light * tint[0], light * tint[1], light * tint[2]].map(clamp01), 0.2 + 0.5 * hair + 0.3 * tuft, 0.88)
        }
        MatKind::Feathers => {
            // Rows of feathers that cover each other, with their tips at the higher `u`.
            let (cols, rows) = (if p.cols > 0 { p.cols } else { 8 }, if p.rows > 0 { p.rows } else { 8 });
            let (mut color, mut height) = ([0.0; 3], 0.0);
            // The one from the row before lies on top.
            for back in 0..2 {
                let x = u * cols as f32 + back as f32;
                let col = x.floor() as i32;
                let shift = if wrap_i(col, 2) == 1 { 0.5 } else { 0.0 };
                let y = v * rows as f32 + shift;
                let along = (x.fract() + 1.0 - back as f32) * 0.5;
                let across = y.fract() - 0.5;
                let wide = 0.56 * (1.0 - ((along - 0.45).max(0.0) / 0.52).powi(3)).max(0.0);
                if across.abs() > wide || (back == 1 && height > 0.0) {
                    continue;
                }
                let own = hash01(wrap_i(col, cols), wrap_i(y.floor() as i32, rows), s);
                let barb = 0.5 + 0.5 * ((along * 26.0 - across.abs() * 16.0) * std::f32::consts::TAU).sin();
                let rib = smoothstep(0.05, 0.015, across.abs());
                let edge = smoothstep(wide - 0.16, wide, across.abs());
                let light = (0.72 + 0.12 * barb + 0.22 * own) * (0.62 + 0.45 * along) * (1.0 - 0.28 * edge);
                color = mix3(scale3(tint, light), second, rib * 0.35);
                height = 0.25 + 0.5 * along + 0.10 * rib + 0.05 * barb;
            }
            matt(color.map(clamp01), height, 0.72)
        }
        MatKind::PalmBark => {
            // Rings that old leaves have left, along `v`.
            let rings = if p.rows > 0 { p.rows } else { 9 };
            let y = v * rings as f32 + 0.35 * p_fbm(u, v, 4, 3, 2, s);
            let t = y.fract();
            let ring = smoothstep(0.0, 0.10, t) * smoothstep(1.0, 0.82, t);
            let fibre = p_fbm(u, v, 40, 6, 3, s.wrapping_add(7));
            let color = mix3([0.16, 0.125, 0.095], [0.42, 0.355, 0.285], clamp01(0.30 + fibre * 0.6 + ring * 0.25 - 0.2 * t));
            matt([color[0] * tint[0], color[1] * tint[1], color[2] * tint[2]].map(|c| c * lerp(0.55, 1.0, ring)), 0.25 + 0.45 * ring - 0.18 * t + 0.2 * fibre, 0.92)
        }
        _ => {
            // Deep furrows along `v` that meet and part, with grey lichen on the blocks between them.
            let (wu, wv) = p_warp(u, v, 5, 0.05, s);
            let block = p_worley(wu, wv, 9, 3, 0.95, s.wrapping_add(19));
            let ridge = p_ridged(wu, wv, 11, 3, 3, s.wrapping_add(29));
            let grit = p_fbm(u, v, 30, 16, 3, s.wrapping_add(37));
            let high = clamp01(smoothstep(0.02, 0.24, block.edge) * 0.62 + ridge * 0.24 + grit * 0.20);
            let lichen = smoothstep(0.52, 0.72, p_fbm(u, v, 5, 4, 4, s.wrapping_add(43))) * smoothstep(0.35, 0.7, high);
            let color = mix3([0.052, 0.038, 0.028], [0.235, 0.185, 0.140], high);
            let color = mix3(color, [0.33, 0.34, 0.28], lichen * 0.6);
            matt([color[0] * tint[0], color[1] * tint[1], color[2] * tint[2]], high, 0.93)
        }
    }
}
