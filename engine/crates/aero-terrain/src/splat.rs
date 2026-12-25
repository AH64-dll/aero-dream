//! Splat weight generation for up to 8 ground materials by height, slope, wetness, and paint.
use crate::heightfield::TerrainTile;

pub const MAX_MATERIALS: usize = 8;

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

/// Computes normalized 8-layer splat weights for every vertex of `tile` (each row sums to `1.0`).
pub fn compute_splat_weights(tile: &TerrainTile, rules: &[MaterialRule]) -> Vec<[f32; MAX_MATERIALS]> {
    let s = tile.size;
    let count = rules.len().min(MAX_MATERIALS);
    let mut out = vec![[0.0f32; MAX_MATERIALS]; s * s];
    for iz in 0..s {
        for ix in 0..s {
            let idx = iz * s + ix;
            let h = tile.heights[idx];
            let slope = tile.slope_at_grid(ix, iz);
            let wet = tile.wetness[idx];
            let mut w = [0.0f32; MAX_MATERIALS];
            let mut sum = 0.0f32;
            for (li, r) in rules.iter().take(count).enumerate() {
                let bh = band(h, r.min_height, r.max_height, 2.0);
                let bs = band(slope, r.min_slope, r.max_slope, 0.08);
                let bw = if r.min_wetness <= 0.0 {
                    1.0
                } else {
                    ((wet - (r.min_wetness - 0.15)) / 0.25).clamp(0.0, 1.0)
                };
                let score = bh * bs * bw * r.weight.max(0.0);
                w[li] = score;
                sum += score;
            }
            if sum <= 1e-6 {
                w[0] = 1.0;
            } else {
                let inv = 1.0 / sum;
                for v in &mut w { *v *= inv; }
            }
            let pa = tile.paint_amount[idx].clamp(0.0, 1.0);
            if pa > 0.0 {
                let pl = (tile.paint_layer[idx] as usize).min(MAX_MATERIALS - 1);
                let inv = 1.0 - pa;
                for v in &mut w { *v *= inv; }
                w[pl] += pa;
            }
            out[idx] = w;
        }
    }
    out
}
