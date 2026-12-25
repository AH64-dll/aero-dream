//! Splat weight generation for up to 8 ground materials by height, slope, wetness, and paint.
use crate::heightfield::TerrainTile;
use aero_math::{noise, Vec2, Vec3};

pub const MAX_MATERIALS: usize = 8;
pub const MAT_GRASS: u8 = 0;
pub const MAT_DIRT: u8 = 1;
pub const MAT_ROCK: u8 = 2;
pub const MAT_SAND: u8 = 3;
pub const MAT_SNOW: u8 = 4;
pub const MAT_MUD: u8 = 5;
pub const MAT_ROAD: u8 = 6;
pub const MAT_RIVER: u8 = 7;

pub const MATERIAL_NAMES: [&str; MAX_MATERIALS] = [
    "grass", "dirt", "rock", "sand", "snow", "mud", "road", "river",
];

pub fn material_name(layer: usize) -> &'static str {
    MATERIAL_NAMES.get(layer).copied().unwrap_or("grass")
}

pub fn material_index(name: &str) -> Option<u8> {
    let low = name.trim().to_ascii_lowercase();
    if let Ok(n) = low.parse::<u8>() {
        return (n < MAX_MATERIALS as u8).then_some(n);
    }
    MATERIAL_NAMES.iter().position(|&m| m == low).map(|i| i as u8)
}

/// Default 8-material rule stack scaled to `max_height`.
pub fn default_material_rules(max_height: f32) -> [MaterialRule; MAX_MATERIALS] {
    let h = max_height.max(10.0);
    [
        MaterialRule { min_height: 0.5, max_height: h * 0.55, max_slope: 0.35, ..Default::default() },
        MaterialRule { min_height: -h, max_height: h * 0.70, min_slope: 0.25, max_slope: 0.55, ..Default::default() },
        MaterialRule { min_slope: 0.42, max_slope: 1.0, weight: 1.3, ..Default::default() },
        MaterialRule { min_height: -h, max_height: 2.5, max_slope: 0.30, ..Default::default() },
        MaterialRule { min_height: h * 0.58, max_height: h * 2.0, max_slope: 0.45, ..Default::default() },
        MaterialRule { min_wetness: 0.35, max_slope: 0.45, weight: 1.2, ..Default::default() },
        MaterialRule { weight: 0.0, ..Default::default() }, // road (painted/carved)
        MaterialRule { min_wetness: 0.85, weight: 1.1, ..Default::default() }, // river bed
    ]
}

/// Rule scoring one ground material layer per terrain vertex.
#[derive(Clone, Copy, Debug)]
pub struct MaterialRule {
    pub min_height: f32,
    pub max_height: f32,
    pub min_slope: f32, // 0 = flat, 1 = vertical
    pub max_slope: f32,
    pub min_wetness: f32,
    pub weight: f32,
}

impl Default for MaterialRule {
    fn default() -> Self {
        Self {
            min_height: -10_000.0,
            max_height: 10_000.0,
            min_slope: 0.0,
            max_slope: 1.0,
            min_wetness: 0.0,
            weight: 1.0,
        }
    }
}

fn band(val: f32, lo: f32, hi: f32, feather: f32) -> f32 {
    if val < lo - feather || val > hi + feather {
        return 0.0;
    }
    let up = if val < lo { ((val - (lo - feather)) / feather.max(1e-4)).clamp(0.0, 1.0) } else { 1.0 };
    let dn = if val > hi { (((hi + feather) - val) / feather.max(1e-4)).clamp(0.0, 1.0) } else { 1.0 };
    up.min(dn)
}

/// How much each look counts at one height, together 1. `uneven` from -0.5 to 0.5 moves the borders between them.
fn weights(tile: &TerrainTile, ix: usize, iz: usize, rules: &[MaterialRule], uneven: f32) -> [f32; MAX_MATERIALS] {
    let idx = iz * tile.size + ix;
    let h = tile.heights[idx] + uneven * 5.0;
    let slope = tile.slope_at_grid(ix, iz) + uneven * 0.12;
    let wet = tile.wetness[idx];
    let mut w = [0.0f32; MAX_MATERIALS];
    let mut sum = 0.0f32;
    for (to, r) in w.iter_mut().zip(rules) {
        let is_wet = if r.min_wetness <= 0.0 { 1.0 } else { ((wet - (r.min_wetness - 0.15)) / 0.25).clamp(0.0, 1.0) };
        *to = band(h, r.min_height, r.max_height, 2.0) * band(slope, r.min_slope, r.max_slope, 0.08) * is_wet * r.weight.max(0.0);
        sum += *to;
    }
    if sum <= 1e-6 {
        w[0] = 1.0;
    } else {
        w.iter_mut().for_each(|v| *v /= sum);
    }
    let painted = tile.paint_amount[idx].clamp(0.0, 1.0);
    if painted > 0.0 {
        w.iter_mut().for_each(|v| *v *= 1.0 - painted);
        w[(tile.paint_layer[idx] as usize).min(MAX_MATERIALS - 1)] += painted;
    }
    w
}

/// Computes normalized 8-layer splat weights for every vertex of `tile` (each row sums to `1.0`).
pub fn compute_splat_weights(tile: &TerrainTile, rules: &[MaterialRule]) -> Vec<[f32; MAX_MATERIALS]> {
    let s = tile.size;
    (0..s * s).map(|i| weights(tile, i % s, i / s, rules, 0.0)).collect()
}

/// How much of each look every height has, of 255, without the margin. Borders between heights and slopes are uneven.
pub fn looks(wide: &TerrainTile, max_height: f32) -> Vec<[u8; MAX_MATERIALS]> {
    let (m, size, from) = (wide.margin, wide.size - 2 * wide.margin, wide.world_origin());
    let rules = default_material_rules(max_height);
    let mut out = Vec::with_capacity(size * size);
    for z in m..m + size {
        for x in m..m + size {
            let at = Vec2::new(from.x + x as f32 * wide.cell_size, from.z + z as f32 * wide.cell_size);
            let uneven = noise::fractal(Vec3::new(at.x * 0.09, 0.5, at.y * 0.09), 3, 7) * 0.5;
            let w = weights(wide, x, z, &rules, uneven);
            let mut row = w.map(|v| (v * 255.0) as u8);
            // Exactly 255 together, or it would be darker there.
            let rest = 255 - row.iter().map(|v| *v as u32).sum::<u32>().min(255);
            let most = (0..row.len()).max_by_key(|i| row[*i]).unwrap_or(0);
            row[most] += rest as u8;
            out.push(row);
        }
    }
    out
}
