//! Seamless periodic procedural texture/material DSL: noise, bricks, planks, stone, scratches, moss, rust.
use crate::types::{AssetError, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcPattern {
    Noise,
    Bricks,
    Planks,
    Stone,
    Scratches,
    Moss,
    Rust,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcLayer {
    pub pattern: ProcPattern,
    pub amount: f32,
    pub scale: u32,
    pub color: Option<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcSpec {
    pub size: u32,
    pub seed: u32,
    pub normal_strength: f32,
    pub base: ProcLayer,
    pub overlays: Vec<ProcLayer>,
}

/// Generated seamless tileable material maps (`size x size`).
#[derive(Clone, Debug)]
pub struct ProcMaps {
    pub width: u32,
    pub height: u32,
    pub albedo: Vec<u8>,
    pub normal: Vec<u8>,
    pub roughness: Vec<u8>,
    pub height_map: Vec<u8>,
}

/// Parses a compact agent-friendly material recipe.
///
/// Example:
/// ```text
/// proc 256 seed=7 strength=2.5
/// bricks scale=4
/// moss 0.35 scale=8
/// rust 0.2
/// ```
pub fn parse_proc_spec(text: &str) -> Result<ProcSpec> {
    let mut size = 128u32;
    let mut seed = 1u32;
    let mut normal_strength = 2.0f32;
    let mut layers = Vec::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let head = tokens[0].to_ascii_lowercase();
        if head == "proc" || head == "material" {
            for &tok in &tokens[1..] {
                if let Ok(n) = tok.parse::<u32>() {
                    size = n.clamp(16, 1024);
                } else if let Some((k, v)) = tok.split_once('=') {
                    match k {
                        "size" => size = v.parse::<u32>().unwrap_or(size).clamp(16, 1024),
                        "seed" => seed = v.parse::<u32>().unwrap_or(seed),
                        "strength" => normal_strength = v.parse::<f32>().unwrap_or(2.0).clamp(0.1, 16.0),
                        _ => {}
                    }
                }
            }
            continue;
        }
        let pat_str = head.strip_prefix("pattern=").unwrap_or(&head);
        let pattern = parse_pattern(pat_str).ok_or_else(|| {
            AssetError::new(
                format!("unknown procedural pattern '{tok}'", tok = tokens[0]),
                "use one of: noise, bricks, planks, stone, scratches, moss, rust",
            )
        })?;
        let mut amount = 1.0f32;
        let mut scale = 4u32;
        let mut color = None;
        for &tok in &tokens[1..] {
            if let Some((k, v)) = tok.split_once('=') {
                match k {
                    "scale" => scale = v.parse::<u32>().unwrap_or(scale).clamp(1, 32),
                    "amount" => amount = v.parse::<f32>().unwrap_or(amount).clamp(0.0, 1.0),
                    "color" => color = parse_rgb(v),
                    _ => {}
                }
            } else if let Ok(a) = tok.parse::<f32>() {
                amount = a.clamp(0.0, 1.0);
            }
        }
        layers.push(ProcLayer { pattern, amount, scale, color });
    }
    if layers.is_empty() {
        return Err(AssetError::new(
            "procedural material has no pattern layers",
            "add at least one layer such as 'bricks scale=4' or 'stone'",
        ));
    }
    let base = layers.remove(0);
    Ok(ProcSpec { size, seed, normal_strength, base, overlays: layers })
}

fn parse_pattern(s: &str) -> Option<ProcPattern> {
    match s {
        "noise" => Some(ProcPattern::Noise),
        "bricks" | "brick" => Some(ProcPattern::Bricks),
        "planks" | "plank" | "wood" => Some(ProcPattern::Planks),
        "stone" | "cobble" => Some(ProcPattern::Stone),
        "scratches" | "metal" | "scratch" => Some(ProcPattern::Scratches),
        "moss" => Some(ProcPattern::Moss),
        "rust" => Some(ProcPattern::Rust),
        _ => None,
    }
}

fn parse_rgb(s: &str) -> Option<[f32; 3]> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 3 {
        return None;
    }
    Some([
        parts[0].parse::<f32>().ok()?.clamp(0.0, 1.0),
        parts[1].parse::<f32>().ok()?.clamp(0.0, 1.0),
        parts[2].parse::<f32>().ok()?.clamp(0.0, 1.0),
    ])
}

/// Generates seamless periodic albedo (RGBA8), normal (RGBA8), roughness (u8), and height (u8).
pub fn generate_proc_maps(spec: &ProcSpec) -> ProcMaps {
    let s = spec.size as usize;
    let total = s * s;
    let mut albedo = vec![0u8; total * 4];
    let mut roughness = vec![0u8; total];
    let mut height_f = vec![0.0f32; total];
    let mut height_map = vec![0u8; total];

    for y in 0..s {
        let v = (y as f32 + 0.5) / s as f32;
        for x in 0..s {
            let u = (x as f32 + 0.5) / s as f32;
            let (mut col, mut h, mut r) = eval_layer(u, v, &spec.base, spec.seed);
            for (li, layer) in spec.overlays.iter().enumerate() {
                let (lc, lh, lr) = eval_layer(u, v, layer, spec.seed.wrapping_add((li as u32 + 1) * 97));
                let mask = (lh * layer.amount).clamp(0.0, 1.0);
                for c in 0..3 {
                    col[c] = col[c] * (1.0 - mask) + lc[c] * mask;
                }
                h = h * (1.0 - mask * 0.5) + lh * mask * 0.5;
                r = r * (1.0 - mask) + lr * mask;
            }
            let i = y * s + x;
            height_f[i] = h.clamp(0.0, 1.0);
            height_map[i] = (height_f[i] * 255.0).round() as u8;
            roughness[i] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
            let o = i * 4;
            albedo[o] = (col[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            albedo[o + 1] = (col[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            albedo[o + 2] = (col[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            albedo[o + 3] = 255;
        }
    }

    // Wrap-around Sobel derivative ensures seamless normal map edges.
    let mut normal = vec![0u8; total * 4];
    let at = |x: isize, y: isize| {
        let wx = x.rem_euclid(s as isize) as usize;
        let wy = y.rem_euclid(s as isize) as usize;
        height_f[wy * s + wx]
    };
    let str_k = spec.normal_strength;
    for y in 0..s as isize {
        for x in 0..s as isize {
            let tl = at(x - 1, y - 1);
            let tc = at(x, y - 1);
            let tr = at(x + 1, y - 1);
            let ml = at(x - 1, y);
            let mr = at(x + 1, y);
            let bl = at(x - 1, y + 1);
            let bc = at(x, y + 1);
            let br = at(x + 1, y + 1);
            let dx = (tr + 2.0 * mr + br - (tl + 2.0 * ml + bl)) * str_k;
            let dy = (bl + 2.0 * bc + br - (tl + 2.0 * tc + tr)) * str_k;
            let inv = 1.0 / (dx * dx + dy * dy + 1.0).sqrt();
            let o = (y as usize * s + x as usize) * 4;
            normal[o] = ((-dx * inv * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal[o + 1] = ((-dy * inv * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal[o + 2] = ((inv * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            normal[o + 3] = 255;
        }
    }
    ProcMaps { width: spec.size, height: spec.size, albedo, normal, roughness, height_map }
}

fn eval_layer(u: f32, v: f32, layer: &ProcLayer, seed: u32) -> ([f32; 3], f32, f32) {
    let sc = layer.scale.max(1) as i32;
    let (mut col, h, r) = match layer.pattern {
        ProcPattern::Noise => {
            let n = fbm_tile(u, v, sc, 4, seed);
            ([n, n, n], n, 0.5 + 0.4 * (1.0 - n))
        }
        ProcPattern::Bricks => {
            let rows = sc.max(2);
            let cols = (rows / 2).max(1);
            let gy = v * rows as f32;
            let row = gy.floor() as i32;
            let shift = if row & 1 == 1 { 0.5 } else { 0.0 };
            let gx = u * cols as f32 + shift;
            let col_i = gx.floor() as i32;
            let fx = gx.fract();
            let fy = gy.fract();
            let mortar = fx < 0.06 || fx > 0.94 || fy < 0.09 || fy > 0.91;
            let cell_h = hash2(col_i.rem_euclid(cols), row.rem_euclid(rows), seed);
            let grit = fbm_tile(u, v, sc * 4, 3, seed ^ 17);
            if mortar {
                ([0.55 + grit * 0.1, 0.53 + grit * 0.1, 0.49 + grit * 0.08], 0.15 + grit * 0.1, 0.92)
            } else {
                let c = [0.58 + cell_h * 0.18, 0.24 + cell_h * 0.08, 0.16 + cell_h * 0.06];
                ([c[0] * (0.85 + 0.25 * grit), c[1] * (0.85 + 0.25 * grit), c[2] * 0.9],
                 0.68 + grit * 0.24, 0.68 + (1.0 - grit) * 0.2)
            }
        }
        ProcPattern::Planks => {
            let bands = sc.max(2);
            let gy = v * bands as f32;
            let row = gy.floor() as i32;
            let fy = gy.fract();
            let seam = fy < 0.05 || fy > 0.95;
            let tone = hash2(0, row.rem_euclid(bands), seed ^ 33);
            let grain = fbm_tile(u, v * 4.0, sc * 2, 4, seed ^ (row.rem_euclid(bands) as u32 * 13));
            let ring = aero_math::sin(grain * 10.0).abs();
            if seam {
                ([0.16, 0.11, 0.07], 0.1, 0.9)
            } else {
                let w = 0.72 + 0.28 * ring;
                ([(0.44 + tone * 0.18) * w, (0.29 + tone * 0.12) * w, (0.16 + tone * 0.07) * w],
                 0.6 + ring * 0.25, 0.55 + 0.25 * (1.0 - ring))
            }
        }
        ProcPattern::Stone => {
            let d = voronoi_tile(u, v, sc.max(2), seed);
            let grit = fbm_tile(u, v, sc * 3, 4, seed ^ 51);
            let gap = (d * 3.5).clamp(0.0, 1.0);
            let h = gap * (0.65 + 0.35 * grit);
            let lum = 0.28 + 0.36 * h;
            ([lum * 0.98, lum * 0.97, lum * 0.94], h, 0.65 + 0.25 * (1.0 - grit))
        }
        ProcPattern::Scratches => {
            let base_n = fbm_tile(u, v, sc * 2, 3, seed);
            let fine = value_noise_tile(u, v, sc * 8, 1, seed ^ 71);
            let streak_a = ((fbm_tile(u * 1.0, v, sc * 3, 2, seed ^ 99) - 0.5).abs() * 14.0).clamp(0.0, 1.0);
            let streak_b = ((fbm_tile(u, v * 1.0, sc * 5, 2, seed ^ 123) - 0.5).abs() * 16.0).clamp(0.0, 1.0);
            let scratch = (1.0 - streak_a.min(streak_b)).powf(3.0);
            let h = (0.55 + base_n * 0.15 - scratch * 0.35).clamp(0.0, 1.0);
            let lum = 0.62 + 0.12 * fine - 0.18 * scratch;
            ([lum, lum * 1.01, lum * 1.03], h, 0.22 + 0.45 * scratch)
        }
        ProcPattern::Moss => {
            let n = fbm_tile(u, v, sc, 4, seed ^ 141);
            let mask = ((n - 0.42) * 2.8).clamp(0.0, 1.0);
            ([0.16 + n * 0.14, 0.34 + n * 0.24, 0.12 + n * 0.08], mask, 0.88)
        }
        ProcPattern::Rust => {
            let n = fbm_tile(u, v, sc, 4, seed ^ 177);
            let mask = ((n - 0.38) * 2.6).clamp(0.0, 1.0);
            ([0.48 + n * 0.22, 0.21 + n * 0.12, 0.09 + n * 0.05], mask, 0.84)
        }
    };
    if let Some(tint) = layer.color {
        col = [col[0] * tint[0], col[1] * tint[1], col[2] * tint[2]];
    }
    (col, h, r)
}

#[inline]
fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0x00FF_FFFF) as f32 * (1.0 / 16_777_215.0)
}

fn value_noise_tile(u: f32, v: f32, px: i32, py_mul: i32, seed: u32) -> f32 {
    let py = (px * py_mul).max(1);
    let gx = u.rem_euclid(1.0) * px as f32;
    let gy = v.rem_euclid(1.0) * py as f32;
    let x0 = gx.floor() as i32;
    let y0 = gy.floor() as i32;
    let x1 = (x0 + 1).rem_euclid(px);
    let y1 = (y0 + 1).rem_euclid(py);
    let tx = gx.fract();
    let ty = gy.fract();
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let a = hash2(x0.rem_euclid(px), y0.rem_euclid(py), seed);
    let b = hash2(x1, y0.rem_euclid(py), seed);
    let c = hash2(x0.rem_euclid(px), y1, seed);
    let d = hash2(x1, y1, seed);
    (a * (1.0 - sx) + b * sx) * (1.0 - sy) + (c * (1.0 - sx) + d * sx) * sy
}

fn fbm_tile(u: f32, v: f32, base_freq: i32, octaves: usize, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut norm = 0.0f32;
    let mut amp = 0.5f32;
    let mut freq = base_freq.max(1);
    for o in 0..octaves {
        sum += amp * value_noise_tile(u, v, freq, 1, seed.wrapping_add(o as u32 * 31));
        norm += amp;
        amp *= 0.5;
        freq = (freq * 2).min(256);
    }
    if norm > 0.0 { sum / norm } else { 0.0 }
}

fn voronoi_tile(u: f32, v: f32, cells: i32, seed: u32) -> f32 {
    let px = u.rem_euclid(1.0) * cells as f32;
    let py = v.rem_euclid(1.0) * cells as f32;
    let ix = px.floor() as i32;
    let iy = py.floor() as i32;
    let mut d1 = 9.0f32;
    let mut d2 = 9.0f32;
    for oy in -1..=1 {
        for ox in -1..=1 {
            let cx = (ix + ox).rem_euclid(cells);
            let cy = (iy + oy).rem_euclid(cells);
            let fx = (ix + ox) as f32 + hash2(cx, cy, seed);
            let fy = (iy + oy) as f32 + hash2(cx, cy, seed ^ 0x55AA);
            let dx = fx - px;
            let dy = fy - py;
            let d = (dx * dx + dy * dy).sqrt();
            if d < d1 {
                d2 = d1;
                d1 = d;
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    (d2 - d1).max(0.0)
}
