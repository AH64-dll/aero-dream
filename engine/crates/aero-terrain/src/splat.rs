//! Splat weight generation for up to 8 ground materials by kind, height, slope, aspect, wetness, and paint.
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::landforms::noise_d;
use aero_math::{Vec2, Vec3};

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

/// Default 8-material rule stack scaled to `max_height` (used by generic tests and `Hills`).
pub fn default_material_rules(max_height: f32) -> [MaterialRule; MAX_MATERIALS] {
    rules_for_kind(TerrainKind::Hills, max_height)
}

/// Biome-specific 8-material rule stack scaled to `max_height`.
pub fn rules_for_kind(kind: TerrainKind, max_height: f32) -> [MaterialRule; MAX_MATERIALS] {
    let h = max_height.max(10.0);
    match kind {
        TerrainKind::Hills | TerrainKind::Flat => [
            MaterialRule { min_height: -h, max_height: h * 0.90, max_slope: 0.24, weight: 1.25, ..Default::default() },
            MaterialRule { min_height: -h, max_height: h * 1.1, min_slope: 0.14, max_slope: 0.40, weight: 0.85, ..Default::default() },
            MaterialRule { min_slope: 0.26, max_slope: 1.0, weight: 1.45, ..Default::default() },
            MaterialRule { weight: 0.0, ..Default::default() }, // sand
            MaterialRule { weight: 0.0, ..Default::default() }, // snow
            MaterialRule { min_height: -h, max_height: h * 0.26, min_wetness: 0.62, max_slope: 0.18, weight: 0.55, ..Default::default() },
            MaterialRule { weight: 0.0, ..Default::default() }, // road (painted/carved)
            MaterialRule { min_height: -h, max_height: h * 0.22, min_wetness: 0.88, max_slope: 0.14, weight: 0.70, ..Default::default() },
        ],
        TerrainKind::Mountains => [
            // Valley grass below alpine line, yielding sharply to scree and dark granite cliffs.
            MaterialRule { min_height: -h, max_height: h * 0.44, max_slope: 0.22, weight: 1.30, ..Default::default() },
            MaterialRule { min_height: -h, max_height: h * 0.68, min_slope: 0.06, max_slope: 0.30, weight: 1.15, ..Default::default() },
            // Exposed rock on steeper faces and wind-scoured convex ridge crests.
            MaterialRule { min_slope: 0.14, max_slope: 1.0, weight: 2.35, ..Default::default() },
            MaterialRule { weight: 0.0, ..Default::default() }, // sand
            // Snow fills high concave pockets, benches, and shaded slopes; sheds sharply from cliffs.
            MaterialRule { min_height: h * 0.46, max_height: h * 2.0, max_slope: 0.20, weight: 1.55, ..Default::default() },
            MaterialRule { min_height: -h, max_height: h * 0.24, min_wetness: 0.68, max_slope: 0.15, weight: 0.45, ..Default::default() },
            MaterialRule { weight: 0.0, ..Default::default() }, // road
            MaterialRule { min_height: -h, max_height: h * 0.22, min_wetness: 0.88, max_slope: 0.12, weight: 0.65, ..Default::default() },
        ],
        TerrainKind::Islands => [
            MaterialRule { min_height: 3.5, max_height: h * 1.2, max_slope: 0.26, weight: 1.25, ..Default::default() },
            MaterialRule { min_height: 3.0, max_height: h * 1.2, min_slope: 0.18, max_slope: 0.40, weight: 0.85, ..Default::default() },
            MaterialRule { min_height: 1.0, max_height: h * 2.0, min_slope: 0.28, max_slope: 1.0, weight: 1.5, ..Default::default() },
            // Sandy seabed and coastal beach up past the waterline.
            MaterialRule { min_height: -h * 2.0, max_height: 4.5, max_slope: 0.36, weight: 1.8, ..Default::default() },
            MaterialRule { weight: 0.0, ..Default::default() }, // snow
            MaterialRule { weight: 0.0, ..Default::default() }, // mud (keep beaches clean)
            MaterialRule { weight: 0.0, ..Default::default() }, // road
            MaterialRule { weight: 0.0, ..Default::default() }, // river
        ],
        TerrainKind::Canyon => [
            MaterialRule { weight: 0.0, ..Default::default() }, // no lush green grass in desert canyon
            MaterialRule { min_height: -h, max_height: h * 1.5, max_slope: 0.34, weight: 1.1, ..Default::default() }, // ochre benches/dirt
            MaterialRule { min_slope: 0.22, max_slope: 1.0, weight: 1.65, ..Default::default() }, // sandstone cliffs
            MaterialRule { min_height: -h, max_height: h * 0.35, max_slope: 0.22, weight: 1.35, ..Default::default() }, // canyon floor sand
            MaterialRule { weight: 0.0, ..Default::default() }, // no snow
            MaterialRule { min_height: -h, max_height: h * 0.18, min_wetness: 0.65, max_slope: 0.18, weight: 0.9, ..Default::default() },
            MaterialRule { weight: 0.0, ..Default::default() }, // road
            MaterialRule { min_height: -h, max_height: h * 0.14, min_wetness: 0.85, max_slope: 0.14, weight: 1.0, ..Default::default() },
        ],
        TerrainKind::Dunes => [
            MaterialRule { weight: 0.0, ..Default::default() }, // no grass
            MaterialRule { min_height: -h, max_height: h * 0.26, max_slope: 0.14, weight: 0.45, ..Default::default() }, // gravel trough
            MaterialRule { weight: 0.0, ..Default::default() }, // no rock
            MaterialRule { min_height: -h, max_height: h * 2.0, max_slope: 1.0, weight: 1.6, ..Default::default() }, // sand everywhere
            MaterialRule { weight: 0.0, ..Default::default() }, // no snow
            MaterialRule { weight: 0.0, ..Default::default() }, // no mud
            MaterialRule { weight: 0.0, ..Default::default() }, // no road
            MaterialRule { weight: 0.0, ..Default::default() }, // no river
        ],
    }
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

#[inline(always)]
fn band(val: f32, lo: f32, hi: f32, feather: f32) -> f32 {
    if val < lo - feather || val > hi + feather {
        return 0.0;
    }
    let up = if val < lo {
        let t = ((val - (lo - feather)) / feather.max(1e-4)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    } else {
        1.0
    };
    let dn = if val > hi {
        let t = (((hi + feather) - val) / feather.max(1e-4)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    } else {
        1.0
    };
    up.min(dn)
}

/// Computes normalized weights for one sample with natural noise, aspect-aware snowline, and scree aprons.
fn weights_at(
    tile: &TerrainTile,
    ix: usize,
    iz: usize,
    rules: &[MaterialRule],
    kind: TerrainKind,
    max_height: f32,
    uneven: f32,
    sun_xz: Vec2,
) -> [f32; MAX_MATERIALS] {
    let idx = iz * tile.size + ix;
    let h_raw = tile.heights[idx];
    let h = h_raw + uneven * (max_height * 0.08).clamp(2.5, 14.0);
    let slope_raw = tile.slope_at_grid(ix, iz);
    let slope = (slope_raw + uneven * 0.08).clamp(0.0, 1.0);
    let wet = tile.wetness[idx];
    let dep = tile.deposit[idx];
    let flw = tile.flow[idx];
    let curv = tile.curvature[idx]; // + convex crest, - concave gully/cirque

    // Slope aspect relative to sun direction: sun-facing slopes melt snow higher; shaded faces hold snow lower.
    let x0 = ix.saturating_sub(1);
    let x1 = (ix + 1).min(tile.size - 1);
    let z0 = iz.saturating_sub(1);
    let z1 = (iz + 1).min(tile.size - 1);
    let dx = (tile.heights[iz * tile.size + x1] - tile.heights[iz * tile.size + x0])
        / ((x1 - x0).max(1) as f32 * tile.cell_size);
    let dz = (tile.heights[z1 * tile.size + ix] - tile.heights[z0 * tile.size + ix])
        / ((z1 - z0).max(1) as f32 * tile.cell_size);
    let n = Vec3::new(-dx, 1.0, -dz).normalize_or(Vec3::Y);
    let sun_face = (n.x * sun_xz.x + n.z * sun_xz.y).clamp(-1.0, 1.0);

    let h_feather = (max_height * 0.045).clamp(1.5, 9.0);
    let mut w = [0.0f32; MAX_MATERIALS];
    let mut sum = 0.0f32;
    for (li, (to, r)) in w.iter_mut().zip(rules).enumerate() {
        if r.weight <= 0.0 {
            continue;
        }
        let is_wet = if r.min_wetness <= 0.0 {
            1.0
        } else {
            let t = ((wet - (r.min_wetness - 0.16)) / 0.28).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let mut lh = h;
        let mut ls = slope;
        if li == MAT_SNOW as usize {
            // Shaded slopes hold snow much lower; concave gullies trap wind-drifted snow;
            // convex ridge crests scour bare to expose dark granite arêtes.
            lh -= sun_face * (max_height * 0.13);
            lh += curv * (max_height * 0.11);
            ls = slope_raw + curv.max(0.0) * 0.07 + uneven * 0.03;
        } else if li == MAT_ROCK as usize {
            // Convex ribs and eroded drainage chutes expose bedrock sharply.
            ls = slope_raw + curv.max(0.0) * 0.10 + flw * 0.06 + uneven * 0.035;
        }
        let hf = if li == MAT_SAND as usize && matches!(kind, TerrainKind::Islands) { 1.8 } else { h_feather };
        let sf = if li == MAT_SNOW as usize { 0.055 } else { 0.065 };
        let mut val = band(lh, r.min_height, r.max_height, hf)
            * band(ls, r.min_slope, r.max_slope, sf)
            * is_wet
            * r.weight.max(0.0);
        // Talus deposit aprons beneath cliffs favor dirt/scree over lush valley grass.
        if li == MAT_DIRT as usize && dep > 0.12 {
            val += dep * 1.15;
        } else if li == MAT_ROCK as usize && dep > 0.34 && !matches!(kind, TerrainKind::Dunes) {
            val += (dep - 0.34) * 0.65;
        } else if li == MAT_GRASS as usize && dep > 0.22 {
            val *= (1.0 - (dep - 0.22) * 0.85).clamp(0.15, 1.0);
        }
        // High river drainage channels cut gravel/riverbed clearly through valley floors.
        if li == MAT_RIVER as usize && flw > 0.64 && slope_raw < 0.11 && !matches!(kind, TerrainKind::Dunes) {
            val += (flw - 0.64) * 2.1;
        }
        *to = val;
        sum += val;
    }
    // Never let high-altitude snow get overlaid by mud or river tracks.
    if w[MAT_SNOW as usize] > 0.05 && matches!(kind, TerrainKind::Mountains) {
        let damp = (1.0 - (w[MAT_SNOW as usize] * 2.2).clamp(0.0, 1.0)).max(0.0);
        sum -= w[MAT_MUD as usize] * (1.0 - damp) + w[MAT_RIVER as usize] * (1.0 - damp);
        w[MAT_MUD as usize] *= damp;
        w[MAT_RIVER as usize] *= damp;
    }
    if sum <= 1e-6 {
        let fallback = match kind {
            TerrainKind::Dunes | TerrainKind::Islands => MAT_SAND as usize,
            TerrainKind::Canyon => MAT_DIRT as usize,
            _ => MAT_GRASS as usize,
        };
        w[fallback] = 1.0;
    } else {
        let inv = 1.0 / sum;
        w.iter_mut().for_each(|v| *v *= inv);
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
    let sun_xz = Vec2::new(0.7, 0.7).normalize();
    (0..s * s).map(|i| weights_at(tile, i % s, i / s, rules, TerrainKind::Hills, 80.0, 0.0, sun_xz)).collect()
}

/// Legacy wrapper for `Hills` rules.
pub fn looks(wide: &TerrainTile, max_height: f32) -> Vec<[u8; MAX_MATERIALS]> {
    looks_for_kind(wide, max_height, TerrainKind::Hills)
}

/// See `ground_weights` in `ground.glsl`.
const PAINTED: f32 = 0.25;

/// Biome-aware normalized 255-sum splat looks for every interior vertex of `wide`.
pub fn looks_for_kind(wide: &TerrainTile, max_height: f32, kind: TerrainKind) -> Vec<[u8; MAX_MATERIALS]> {
    let (m, size, from) = (wide.margin, wide.size - 2 * wide.margin, wide.world_origin());
    let rules = rules_for_kind(kind, max_height);
    // Morning/midday sun from SE pushes snowline slightly higher on south-east slopes.
    let sun_xz = Vec2::new(0.65, 0.76).normalize();
    let mut out = Vec::with_capacity(size * size);
    for z in m..m + size {
        let wz = from.z + z as f32 * wide.cell_size;
        for x in m..m + size {
            let wx = from.x + x as f32 * wide.cell_size;
            let (n1, _, _) = noise_d(wx * 0.025, wz * 0.025, 7);
            let (n2, _, _) = noise_d(wx * 0.085 + 11.3, wz * 0.085 - 4.7, 19);
            let uneven = (n1 * 0.65 + n2 * 0.35) * 0.55;
            let w = weights_at(wide, x, z, &rules, kind, max_height, uneven, sun_xz);
            let mut row = w.map(|v| (v * 255.0) as u8);
            // Exactly 255 together, or it would be darker there.
            let rest = 255 - row.iter().map(|v| *v as u32).sum::<u32>().min(255);
            let most = (0..row.len()).max_by_key(|i| row[*i]).unwrap_or(0);
            row[most] += rest as u8;
            // What was painted by hand takes up to a quarter off all of them. The shader knows it by that, and does as told.
            let kept = 1.0 - PAINTED * wide.paint_amount[z * wide.size + x].clamp(0.0, 1.0);
            row.iter_mut().for_each(|v| *v = (*v as f32 * kept + 0.5) as u8);
            out.push(row);
        }
    }
    out
}
