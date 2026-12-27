//! Deterministic biome-aware scattering of 6 tree species, 4 bush variants, stones, flowers,
//! grass patches, and compact 16-byte far impostor records reaching the horizon.
use crate::edits::{plant_name, TerrainEdit};
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::landforms::noise_d;
use crate::splat::{MAT_DIRT, MAT_GRASS, MAT_RIVER, MAT_ROAD, MAT_ROCK, MAT_SAND, MAT_SNOW, MAX_MATERIALS};
use aero_math::{Vec2, Vec3, TAU};

/// Near 3D plant/stone instance in world space.
/// `kind`: 0 pine, 1 oak, 2 birch, 3 bush(variant=age), 4 stone, 5 boulder, 6 flower,
///         7 spruce, 8 palm, 9 dead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantInstance {
    pub position: Vec3,
    pub yaw: f32,
    pub scale: f32,
    pub kind: u8,
    /// Growth age `0..=2` for trees, or bush variant `0..=3` (hazel/fern/juniper/dry), or flower color `0..=2`.
    pub age: u8,
    /// True when `terrain style=simple` asks for low-poly classic geometry.
    pub simple: bool,
}

impl PlantInstance {
    /// Built-in `aero-shape` name for this plant instance.
    pub fn shape_name(&self) -> &'static str {
        if self.simple {
            return match (self.kind, self.age) {
                (0, 0) => "plant_simple_pine_0",
                (0, 1) => "plant_simple_pine_1",
                (0, _) => "plant_simple_pine_2",
                (1, 0) => "plant_simple_oak_0",
                (1, 1) => "plant_simple_oak_1",
                (1, _) => "plant_simple_oak_2",
                (2, 0) => "plant_simple_birch_0",
                (2, 1) => "plant_simple_birch_1",
                (2, _) => "plant_simple_birch_2",
                (7, 0) => "plant_simple_spruce_0",
                (7, 1) => "plant_simple_spruce_1",
                (7, _) => "plant_simple_spruce_2",
                (9, 0) => "plant_dead_0",
                (9, 1) => "plant_dead_1",
                (9, _) => "plant_dead_2",
                (3, _) => "plant_simple_bush",
                (4, _) => "plant_stone",
                (5, _) => "plant_boulder",
                (6, 0) => "plant_flower_0",
                (6, 1) => "plant_flower_1",
                _ => "plant_flower_2",
            };
        }
        match (self.kind, self.age) {
            (0, 0) => "plant_pine_0",
            (0, 1) => "plant_pine_1",
            (0, _) => "plant_pine_2",
            (1, 0) => "plant_oak_0",
            (1, 1) => "plant_oak_1",
            (1, _) => "plant_oak_2",
            (2, 0) => "plant_birch_0",
            (2, 1) => "plant_birch_1",
            (2, _) => "plant_birch_2",
            (3, 0) => "plant_bush_hazel",
            (3, 1) => "plant_bush_fern",
            (3, 2) => "plant_bush_juniper",
            (3, _) => "plant_bush_dry",
            (4, _) => "plant_stone",
            (5, _) => "plant_boulder",
            (6, 0) => "plant_flower_0",
            (6, 1) => "plant_flower_1",
            (6, _) => "plant_flower_2",
            (7, 0) => "plant_spruce_0",
            (7, 1) => "plant_spruce_1",
            (7, _) => "plant_spruce_2",
            (8, 0) => "plant_palm_0",
            (8, 1) => "plant_palm_1",
            (8, _) => "plant_palm_2",
            (9, 0) => "plant_dead_0",
            (9, 1) => "plant_dead_1",
            _ => "plant_dead_2",
        }
    }

    /// Impostor atlas row (`0` pine, `1` oak, `2` birch, `3` spruce, `4` palm, `5` dead).
    pub fn impostor_species(&self) -> Option<u8> {
        match self.kind {
            0 => Some(0),
            1 => Some(1),
            2 => Some(2),
            7 => Some(3),
            8 => Some(4),
            9 => Some(5),
            _ => None,
        }
    }

    /// Solid trunk collider radius in metres, or `None` for non-solid plants.
    pub fn solid_radius(&self) -> Option<f32> {
        let age_k = match self.age { 0 => 0.65, 1 => 1.0, _ => 1.28 };
        let base = match self.kind {
            0 | 7 => 0.24 * age_k,
            1 => 0.34 * age_k,
            2 | 8 | 9 => 0.19 * age_k,
            5 => 1.45,
            _ => return None,
        };
        Some(base * self.scale)
    }

    /// Solid collider height in metres.
    pub fn solid_height(&self) -> f32 {
        let age_k = match self.age { 0 => 0.6, 1 => 1.0, _ => 1.25 };
        let base = match self.kind {
            0 | 7 => 6.0 * age_k,
            1 => 4.2 * age_k,
            2 | 8 => 5.0 * age_k,
            9 => 4.4 * age_k,
            5 => 1.8,
            _ => 0.0,
        };
        base * self.scale
    }
}

/// Compact 16-byte GPU record for a far horizon forest impostor tree.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImpostorTree {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Bits `0..8`: species (`0..6`), `8..16`: scale (`0.5..2.0`), `16..24`: yaw (`0..TAU`), `24..32`: tint seed.
    pub packed: u32,
}

impl ImpostorTree {
    pub fn pack(pos: Vec3, species: u8, scale: f32, yaw: f32, tint: f32) -> Self {
        let s = (((scale - 0.5) / 1.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        let y_b = ((yaw.rem_euclid(TAU) / TAU) * 255.0 + 0.5) as u32 & 255;
        let t_b = (tint.clamp(0.0, 1.0) * 255.0 + 0.5) as u32 & 255;
        Self { x: pos.x, y: pos.y, z: pos.z, packed: (species as u32 & 255) | (s << 8) | (y_b << 16) | (t_b << 24) }
    }
}

/// Solid tree trunk or boulder description handed out for physics (`aero-mech`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeCollider {
    pub position: Vec3,
    pub radius: f32,
    pub height: f32,
    /// A boulder otherwise.
    pub is_tree: bool,
}

/// Tightly bounded patch of grass blades for GPU mesh-shader culling and rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassPatch {
    pub corner: Vec2,
    pub span: f32,
    pub min_y: f32,
    pub max_y: f32,
    pub density: f32,
    pub seed: u32,
    pub heights: [f32; 81],
    /// Packed 5x5 road/path weights (`0..=255`) so grass shortens and clears smoothly along paths.
    pub path_mask: [u32; 21],
}

#[inline(always)]
fn hash3(seed: u32, salt: u32, cx: i32, cz: i32) -> u32 {
    let mut h = (cx as u32).wrapping_mul(0x27D4_EB2D)
        ^ (cz as u32).wrapping_mul(0x1656_67B1)
        ^ seed.wrapping_mul(0x9E37_79B9)
        ^ salt.wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0x85EB_CA6B);
    h ^ (h >> 13)
}

#[inline(always)]
fn u01(h: u32) -> f32 {
    (h & 0xFFFF) as f32 / 65536.0
}

fn cleared_at(wx: f32, wz: f32, edits: &[TerrainEdit]) -> bool {
    let mut cleared = false;
    for e in edits {
        match e {
            TerrainEdit::ClearPlants { center, radius } => {
                let (dx, dz) = (wx - center.x, wz - center.y);
                if dx * dx + dz * dz <= radius * radius { cleared = true; }
            }
            TerrainEdit::PlantArea { center, radius, .. } => {
                let (dx, dz) = (wx - center.x, wz - center.y);
                if dx * dx + dz * dz <= radius * radius { cleared = false; }
            }
            _ => {}
        }
    }
    cleared
}

fn sample_look(looks: &[[u8; MAX_MATERIALS]], tile: &TerrainTile, lx: f32, lz: f32) -> [u8; MAX_MATERIALS] {
    let ix = ((lx / tile.cell_size).round() as usize).min(tile.size - 1);
    let iz = ((lz / tile.cell_size).round() as usize).min(tile.size - 1);
    looks[iz * tile.size + ix]
}

fn tree_specs(kind: TerrainKind) -> &'static [(u8, f32, f32, u32)] {
    // (plant_kind, cell_metres, base_probability, salt) — closed woods hit 350-700 trees/ha.
    match kind {
        TerrainKind::Hills => &[
            (1, 5.8, 0.72, 11), // oak canopy (~215/ha)
            (2, 6.8, 0.68, 17), // birch mix (~145/ha)
            (0, 10.5, 0.52, 19), // pine accent (~47/ha)
            (9, 44.0, 0.10, 21), // rare snag
        ],
        TerrainKind::Mountains => &[
            (7, 5.0, 0.80, 41),  // dense alpine spruce (~320/ha)
            (0, 6.0, 0.72, 45),  // mountain pine (~200/ha)
            (2, 13.0, 0.42, 49), // valley birch (~25/ha)
            (9, 28.0, 0.18, 51), // timberline snag
        ],
        TerrainKind::Islands => &[
            (8, 7.6, 0.68, 57), // coastal palm groves
            (1, 6.8, 0.66, 59), // oak
            (7, 9.0, 0.52, 61), // spruce
            (9, 36.0, 0.10, 63), // snag
        ],
        _ => &[],
    }
}

/// Large-scale forest density in `[0, 1]`: lush closed woods (~55-70% cover) with open clearings.
/// Driven by multi-scale noise, moisture, slope, and elevation so edges read organically.
fn forest_density(wx: f32, wz: f32, wet: f32, slope: f32, y: f32, max_h: f32, kind: TerrainKind, seed: u32) -> f32 {
    let (warp_x, _, _) = noise_d(wx * 0.008 + 11.1, wz * 0.008 - 7.3, seed ^ 2111);
    let (warp_z, _, _) = noise_d(wx * 0.008 - 5.4, wz * 0.008 + 13.8, seed ^ 3571);
    let px = wx + warp_x * 42.0;
    let pz = wz + warp_z * 42.0;
    let (macro_n, _, _) = noise_d(px * 0.0038 + 3.7, pz * 0.0038 - 1.9, seed ^ 1337);
    let (edge_n, _, _) = noise_d(px * 0.015 - 4.3, pz * 0.015 + 8.2, seed ^ 4999);
    // Shift so closed woods dominate (~60%) while preserving distinct open sunlit meadow clearings.
    let wet_bias = if matches!(kind, TerrainKind::Mountains) { (wet - 0.14) * 0.30 } else { (wet - 0.22) * 0.32 };
    let raw = macro_n * 0.74 + edge_n * 0.26 + wet_bias;
    let t = ((raw + 0.30) / 0.44).clamp(0.0, 1.0);
    let mut d = t * t * (3.0 - 2.0 * t);
    d *= ((0.26 - slope) / 0.09).clamp(0.0, 1.0);
    if matches!(kind, TerrainKind::Mountains) {
        let rel = y / max_h.max(10.0);
        d *= ((0.54 - rel) / 0.14).clamp(0.0, 1.0);
    }
    d
}

fn is_tree_valid(kind: TerrainKind, pk: u8, h: f32, slope: f32, look: [u8; MAX_MATERIALS], max_height: f32) -> bool {
    if look[MAT_ROAD as usize] > 70 || look[MAT_RIVER as usize] > 70 {
        return false;
    }
    match kind {
        TerrainKind::Islands => {
            if pk == 8 { return (0.8..=7.5).contains(&h) && slope < 0.22; }
            h > 4.0 && slope < 0.25 && (look[MAT_GRASS as usize] as u32 + look[MAT_DIRT as usize] as u32) > 120
        }
        TerrainKind::Mountains => {
            if pk == 9 { return h > max_height * 0.32 && h < max_height * 0.56 && slope < 0.24; }
            slope < 0.22 && look[MAT_SNOW as usize] < 32 && h < max_height * 0.52
                && (look[MAT_GRASS as usize] as u32 + look[MAT_DIRT as usize] as u32) > 100
        }
        TerrainKind::Hills | TerrainKind::Flat => {
            slope < 0.26 && (look[MAT_GRASS as usize] as u32 + look[MAT_DIRT as usize] as u32) > 130
        }
        _ => false,
    }
}

/// Scatters near 3D trees, bushes (4 variants), stones, boulders, and flowers on a cropped tile.
pub fn scatter_plants(
    tile: &TerrainTile,
    looks: &[[u8; MAX_MATERIALS]],
    kind: TerrainKind,
    max_height: f32,
    seed: u32,
    edits: &[TerrainEdit],
) -> Vec<PlantInstance> {
    scatter_plants_styled(tile, looks, kind, max_height, seed, edits, false)
}

/// Styled scatter supporting `terrain style=simple`.
pub fn scatter_plants_styled(
    tile: &TerrainTile,
    looks: &[[u8; MAX_MATERIALS]],
    kind: TerrainKind,
    max_height: f32,
    seed: u32,
    edits: &[TerrainEdit],
    simple: bool,
) -> Vec<PlantInstance> {
    if matches!(kind, TerrainKind::Flat) && edits.is_empty() {
        return Vec::new();
    }
    if tile.cell_size > 2.5 {
        return Vec::new();
    }
    let origin = tile.world_origin();
    let span = tile.tile_span();
    let mut out = Vec::new();
    let extras: &[(u8, f32, f32, u32)] = match kind {
        TerrainKind::Hills => &[(3, 5.2, 0.42, 23), (4, 5.0, 0.38, 29), (5, 16.0, 0.22, 31), (6, 4.8, 0.34, 37)],
        TerrainKind::Mountains => &[(3, 5.4, 0.44, 43), (4, 4.5, 0.54, 47), (5, 12.0, 0.38, 53)],
        TerrainKind::Islands => &[(3, 6.4, 0.38, 67), (4, 7.2, 0.34, 71), (5, 16.0, 0.24, 73), (6, 6.0, 0.24, 79)],
        TerrainKind::Canyon => &[(3, 12.0, 0.24, 83), (4, 4.8, 0.58, 89), (5, 11.0, 0.48, 97)],
        TerrainKind::Dunes => &[(4, 24.0, 0.08, 101)],
        TerrainKind::Flat => &[],
    };
    for &(pk, step, prob, salt) in tree_specs(kind).iter().chain(extras) {
        let cx0 = (origin.x / step).floor() as i32;
        let cx1 = ((origin.x + span) / step).floor() as i32;
        let cz0 = (origin.z / step).floor() as i32;
        let cz1 = ((origin.z + span) / step).floor() as i32;
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let roll = u01(hash3(seed, salt ^ 99, cx, cz));
                if roll > (prob * 1.18).min(0.95) { continue; }
                let h0 = hash3(seed, salt, cx, cz);
                let wx = (cx as f32 + 0.12 + u01(h0) * 0.76) * step;
                let wz = (cz as f32 + 0.12 + u01(h0 >> 8) * 0.76) * step;
                if wx < origin.x || wx >= origin.x + span || wz < origin.z || wz >= origin.z + span { continue; }
                if cleared_at(wx, wz, edits) { continue; }
                let (lx, lz) = (wx - origin.x, wz - origin.z);
                let y = tile.height_at_local(lx, lz);
                let slope = (1.0 - tile.normal_at_local(lx, lz).y).clamp(0.0, 1.0);
                let ix = ((lx / tile.cell_size).round() as usize).min(tile.size - 1);
                let iz = ((lz / tile.cell_size).round() as usize).min(tile.size - 1);
                let idx = iz * tile.size + ix;
                let dep = tile.deposit[idx];
                let wet = tile.wetness[idx];
                let look = sample_look(looks, tile, lx, lz);
                let is_tree = matches!(pk, 0 | 1 | 2 | 7 | 8 | 9);
                let fd = if is_tree || pk == 3 {
                    forest_density(wx, wz, wet, slope, y, max_height, kind, seed)
                } else { 1.0 };
                let clump = if is_tree {
                    if fd < 0.12 { 0.0 } else { fd * 1.15 }
                } else if pk == 3 {
                    // Dense shrubs hug forest edges (fd 0.18..0.58) and woodland understory.
                    let edge_boost = 1.0 - ((fd - 0.36).abs() * 2.2).clamp(0.0, 0.55);
                    if matches!(kind, TerrainKind::Canyon) { 1.0 } else { 0.35 + edge_boost * 1.05 }
                } else { 1.0 };
                if roll > (prob * clump).clamp(0.0, 0.96) { continue; }
                let ok = match pk {
                    0 | 1 | 2 | 7 | 8 | 9 => is_tree_valid(kind, pk, y, slope, look, max_height),
                    3 => {
                        slope < 0.30 && look[MAT_SNOW as usize] < 35 && look[MAT_ROAD as usize] <= 70
                            && match kind {
                                TerrainKind::Dunes => false,
                                TerrainKind::Canyon => slope < 0.22 && look[MAT_DIRT as usize] > 90 && h_below(y, max_height, 0.45),
                                _ => (look[MAT_GRASS as usize] as u32 + look[MAT_DIRT as usize] as u32) > 110,
                            }
                    }
                    4 | 5 => {
                        if look[MAT_SNOW as usize] >= 24 || matches!(kind, TerrainKind::Dunes) {
                            false
                        } else if matches!(kind, TerrainKind::Canyon | TerrainKind::Mountains) {
                            let (grp, _, _) = noise_d(wx * 0.036 - 4.1, wz * 0.036 + 7.2, seed ^ 421);
                            let near_cliff = slope > 0.075 || dep > 0.16 || look[MAT_ROCK as usize] > 28;
                            let max_s = if pk == 4 { 0.58 } else { 0.46 };
                            near_cliff && slope < max_s && grp > -0.24
                                && (look[MAT_ROCK as usize] > 24 || look[MAT_DIRT as usize] > 48 || dep > 0.18)
                        } else {
                            let max_s = if pk == 4 { 0.56 } else { 0.44 };
                            let near_edge = look[MAT_ROAD as usize] > 35 || look[MAT_ROCK as usize] > 28;
                            slope < max_s && (near_edge || look[MAT_DIRT as usize] > 65 || look[MAT_SAND as usize] > 80)
                        }
                    }
                    6 => matches!(kind, TerrainKind::Hills | TerrainKind::Islands | TerrainKind::Flat) && slope < 0.16 && look[MAT_GRASS as usize] > 165 && look[MAT_ROAD as usize] < 40,
                    _ => false,
                };
                if !ok { continue; }
                let h1 = hash3(seed, salt ^ 0x5555, cx, cz);
                let yaw = u01(h1) * TAU;
                let s_raw = u01(h1 >> 8);
                // Forest edges hold younger, lower trees; interior grows tall 15-30 m old-growth canopy.
                let edge_k = if is_tree { (0.68 + fd * 0.50).clamp(0.68, 1.18) } else { 1.0 };
                let scale = match pk {
                    0 | 1 | 2 | 7 | 8 | 9 => (0.76 + s_raw * 0.48) * edge_k,
                    3 => 0.72 + s_raw * 0.72,
                    4 => 0.34 + s_raw * s_raw * 1.48,
                    5 => 0.42 + s_raw * s_raw * 1.85,
                    _ => 0.75 + s_raw * 0.52,
                };
                let sink = match pk {
                    4 => 0.14 * scale + slope * 0.16 * scale,
                    5 => 0.46 * scale + slope * 0.38 * scale,
                    _ => 0.0,
                };
                let age = if pk == 3 {
                    if matches!(kind, TerrainKind::Canyon) { 3 } else { ((h1 >> 16) % 3) as u8 }
                } else if is_tree && fd < 0.40 {
                    0
                } else if is_tree && fd > 0.76 && ((h1 >> 16) % 3) != 0 {
                    2
                } else {
                    ((h1 >> 16) % 3) as u8
                };
                out.push(PlantInstance { position: Vec3::new(wx, y - sink, wz), yaw, scale, kind: pk, age, simple });
            }
        }
    }
    apply_plant_edits(&mut out, tile, seed, edits, simple);
    out
}

#[inline(always)]
fn h_below(y: f32, max_height: f32, frac: f32) -> bool {
    y < max_height * frac
}

fn apply_plant_edits(out: &mut Vec<PlantInstance>, tile: &TerrainTile, seed: u32, edits: &[TerrainEdit], simple: bool) {
    let origin = tile.world_origin();
    let span = tile.tile_span();
    for (ei, e) in edits.iter().enumerate() {
        let TerrainEdit::PlantArea { center, radius, kind: pk } = *e else { continue };
        if pk >= 7 { continue; }
        let step = match pk { 0..=2 => 5.5f32, 3 => 3.5, 4 => 3.0, 5 => 7.0, _ => 1.8 };
        let min_x = (center.x - radius).max(origin.x);
        let max_x = (center.x + radius).min(origin.x + span - 0.01);
        let min_z = (center.y - radius).max(origin.z);
        let max_z = (center.y + radius).min(origin.z + span - 0.01);
        if min_x > max_x || min_z > max_z { continue; }
        let salt = 1000u32.wrapping_add(ei as u32 * 31);
        for cz in (min_z / step).floor() as i32..=(max_z / step).floor() as i32 {
            for cx in (min_x / step).floor() as i32..=(max_x / step).floor() as i32 {
                let h0 = hash3(seed, salt, cx, cz);
                let wx = (cx as f32 + 0.15 + u01(h0) * 0.70) * step;
                let wz = (cz as f32 + 0.15 + u01(h0 >> 8) * 0.70) * step;
                let (dx, dz) = (wx - center.x, wz - center.y);
                if dx * dx + dz * dz > radius * radius || wx < origin.x || wx >= origin.x + span || wz < origin.z || wz >= origin.z + span {
                    continue;
                }
                if cleared_at(wx, wz, &edits[ei + 1..]) { continue; }
                let (lx, lz) = (wx - origin.x, wz - origin.z);
                let h1 = hash3(seed, salt ^ 77, cx, cz);
                let _ = plant_name(pk);
                out.push(PlantInstance {
                    position: Vec3::new(wx, tile.height_at_local(lx, lz), wz),
                    yaw: u01(h1) * TAU,
                    scale: 0.8 + u01(h1 >> 8) * 0.45,
                    kind: pk,
                    age: ((h1 >> 16) % 3) as u8,
                    simple,
                });
            }
        }
    }
}

/// Scatters compact 16-byte impostor tree entries across tiles up to the horizon (~1.6 km).
pub fn scatter_impostors(
    tile: &TerrainTile,
    looks: &[[u8; MAX_MATERIALS]],
    kind: TerrainKind,
    max_height: f32,
    seed: u32,
    edits: &[TerrainEdit],
) -> Vec<ImpostorTree> {
    let specs = tree_specs(kind);
    if specs.is_empty() || tile.cell_size > 17.0 {
        return Vec::new();
    }
    let origin = tile.world_origin();
    let span = tile.tile_span();
    let mut out = Vec::new();
    // Scale cell stride slightly on far coarse tiles to stay fast and keep total horizon count ~45k trees.
    let stride_mul = if tile.cell_size <= 2.5 { 1.0 } else if tile.cell_size <= 5.0 { 1.45 } else if tile.cell_size <= 9.0 { 2.0 } else { 2.8 };
    for &(pk, base_step, prob, salt) in specs {
        let species = match pk { 0 => 0, 1 => 1, 2 => 2, 7 => 3, 8 => 4, 9 => 5, _ => continue };
        let step = base_step * stride_mul;
        let cx0 = (origin.x / step).floor() as i32;
        let cx1 = ((origin.x + span) / step).floor() as i32;
        let cz0 = (origin.z / step).floor() as i32;
        let cz1 = ((origin.z + span) / step).floor() as i32;
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let roll = u01(hash3(seed, salt ^ 99, cx, cz));
                if roll > (prob * 1.18).min(0.95) { continue; }
                let h0 = hash3(seed, salt, cx, cz);
                let wx = (cx as f32 + 0.12 + u01(h0) * 0.76) * step;
                let wz = (cz as f32 + 0.12 + u01(h0 >> 8) * 0.76) * step;
                if wx < origin.x || wx >= origin.x + span || wz < origin.z || wz >= origin.z + span { continue; }
                if !edits.is_empty() && cleared_at(wx, wz, edits) { continue; }
                let (lx, lz) = (wx - origin.x, wz - origin.z);
                let y = tile.height_at_local(lx, lz);
                let slope = (1.0 - tile.normal_at_local(lx, lz).y).clamp(0.0, 1.0);
                let ix = ((lx / tile.cell_size).round() as usize).min(tile.size - 1);
                let iz = ((lz / tile.cell_size).round() as usize).min(tile.size - 1);
                let wet = tile.wetness[iz * tile.size + ix];
                let fd = forest_density(wx, wz, wet, slope, y, max_height, kind, seed);
                if fd < 0.12 || roll > (prob * fd * 1.15).clamp(0.0, 0.96) { continue; }
                let look = sample_look(looks, tile, lx, lz);
                if !is_tree_valid(kind, pk, y, slope, look, max_height) { continue; }
                let h1 = hash3(seed, salt ^ 0x5555, cx, cz);
                let yaw = u01(h1) * TAU;
                let edge_k = (0.68 + fd * 0.50).clamp(0.68, 1.18);
                let scale = (0.76 + u01(h1 >> 8) * 0.48) * edge_k;
                let tint = u01(h1 >> 16);
                out.push(ImpostorTree::pack(Vec3::new(wx, y, wz), species, scale, yaw, tint));
            }
        }
    }
    out
}

/// Builds tightly bounded grass patches (16 m cells) for near GPU mesh-shader grass rendering.
pub fn build_grass_patches(
    tile: &TerrainTile,
    looks: &[[u8; MAX_MATERIALS]],
    kind: TerrainKind,
    seed: u32,
    edits: &[TerrainEdit],
) -> Vec<GrassPatch> {
    if tile.cell_size > 1.5 || matches!(kind, TerrainKind::Dunes | TerrainKind::Canyon) {
        return Vec::new();
    }
    let origin = tile.world_origin();
    let span = tile.tile_span();
    // Eight squares along each side, whose corners are corners of the ground, so that blades stand right on it.
    let patch_span = 8.0 * tile.cell_size * (1.0 / tile.cell_size).round().max(1.0);
    let nx = (span / patch_span).ceil() as usize;
    let mut out = Vec::with_capacity(nx * nx);
    for pz in 0..nx {
        for px in 0..nx {
            let (lx0, lz0) = ((px as f32 * patch_span).min(span - patch_span).max(0.0), (pz as f32 * patch_span).min(span - patch_span).max(0.0));
            let (w, h) = (patch_span, patch_span);
            let (cx, cz) = (origin.x + lx0 + w * 0.5, origin.z + lz0 + h * 0.5);
            if cleared_at(cx, cz, edits) { continue; }
            let (mut sum_g, mut samples, mut min_y, mut max_y) = (0.0f32, 0.0f32, f32::MAX, f32::MIN);
            let mut heights = [0.0f32; 81];
            let mut path_mask = [0u32; 21];
            for j in 0..=8 {
                for i in 0..=8 {
                    let (sx, sz) = (lx0 + w * (i as f32 * 0.125), lz0 + h * (j as f32 * 0.125));
                    let y = tile.height_at_local(sx, sz);
                    let k = j * 9 + i;
                    heights[k] = y;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    let lk = sample_look(looks, tile, sx, sz);
                    sum_g += lk[MAT_GRASS as usize] as f32 / 255.0;
                    // Whatever is no meadow.
                    let pw = 255 - lk[MAT_GRASS as usize] as u32;
                    path_mask[k >> 2] |= pw << ((k & 3) * 8);
                    samples += 1.0;
                }
            }
            // Where half of it is grass, blades already stand close.
            let mut density = (sum_g / samples.max(1.0) * 1.6).min(1.0);
            for e in edits {
                if let TerrainEdit::PlantArea { center, radius, kind: 7 } = *e {
                    let (dx, dz) = (cx - center.x, cz - center.y);
                    if dx * dx + dz * dz <= (radius + patch_span * 0.5).powi(2) { density = density.max(0.95); path_mask = [0; 21]; }
                }
            }
            if density < 0.08 { continue; }
            let pseed = hash3(seed, 777, (cx / patch_span).floor() as i32, (cz / patch_span).floor() as i32);
            out.push(GrassPatch { corner: Vec2::new(origin.x + lx0, origin.z + lz0), span: patch_span, min_y, max_y: max_y + 0.75, density: density.clamp(0.0, 1.0), seed: pseed, heights, path_mask });
        }
    }
    out
}
