//! Deterministic biome-aware scattering of trees, bushes, stones, flowers, and grass patches per tile.
//! Respects terrain kind, ground material looks, slope, elevation, seed, and `clear`/`plant` edits.
use crate::edits::{plant_name, TerrainEdit};
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::landforms::noise_d;
use crate::splat::{MAT_DIRT, MAT_GRASS, MAT_RIVER, MAT_ROAD, MAT_ROCK, MAT_SAND, MAT_SNOW, MAX_MATERIALS};
use aero_math::{Vec2, Vec3, TAU};

/// One scattered tree, bush, flower, stone, or boulder instance in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantInstance {
    pub position: Vec3,
    pub yaw: f32,
    pub scale: f32,
    /// Plant index matching `edits::PLANT_NAMES`: 0 pine, 1 oak, 2 birch, 3 bush, 4 stone, 5 boulder, 6 flower.
    pub kind: u8,
    /// Growth age variant `0..=2` for trees (used to pick mesh `plant_{name}_{age}`).
    pub age: u8,
}

impl PlantInstance {
    /// Built-in `aero-shape` name for this plant instance.
    pub fn shape_name(&self) -> &'static str {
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
            (3, _) => "plant_bush",
            (4, _) => "plant_stone",
            (5, _) => "plant_boulder",
            (6, 0) => "plant_flower_0",
            (6, 1) => "plant_flower_1",
            _ => "plant_flower_2",
        }
    }

    /// Solid trunk collider radius in metres, or `None` for non-solid plants (flowers/small stones).
    pub fn solid_radius(&self) -> Option<f32> {
        let base = match self.kind {
            0 => 0.24 * match self.age { 0 => 0.65, 1 => 1.0, _ => 1.28 },
            1 => 0.34 * match self.age { 0 => 0.65, 1 => 1.0, _ => 1.32 },
            2 => 0.17 * match self.age { 0 => 0.65, 1 => 1.0, _ => 1.24 },
            5 => 1.45,
            _ => return None,
        };
        Some(base * self.scale)
    }

    /// Solid collider height in metres.
    pub fn solid_height(&self) -> f32 {
        let base = match self.kind {
            0 => 6.0 * match self.age { 0 => 0.6, 1 => 1.0, _ => 1.25 },
            1 => 4.2 * match self.age { 0 => 0.6, 1 => 1.0, _ => 1.3 },
            2 => 5.0 * match self.age { 0 => 0.62, 1 => 1.0, _ => 1.22 },
            5 => 1.8,
            _ => 0.0,
        };
        base * self.scale
    }
}

/// Solid tree trunk or boulder description handed out for physics (`aero-mech`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeCollider {
    /// Bottom center on the ground in world space.
    pub position: Vec3,
    pub radius: f32,
    pub height: f32,
}

/// Tightly bounded patch of grass blades for GPU mesh-shader culling and rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GrassPatch {
    pub corner: Vec2,
    pub span: f32,
    pub min_y: f32,
    pub max_y: f32,
    /// Relative grass coverage `0..=1` (0 means cleared or bare rock/snow/sand).
    pub density: f32,
    pub seed: u32,
    /// 5x5 bilinear height samples in world metres matching the terrain beneath this patch.
    pub heights: [f32; 25],
}

/// Deterministic cell hash invariant to tile boundaries and iteration order.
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
                if dx * dx + dz * dz <= radius * radius {
                    cleared = true;
                }
            }
            TerrainEdit::PlantArea { center, radius, .. } => {
                let (dx, dz) = (wx - center.x, wz - center.y);
                if dx * dx + dz * dz <= radius * radius {
                    cleared = false;
                }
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

fn is_valid_natural(
    kind: TerrainKind,
    plant: u8,
    h: f32,
    slope: f32,
    look: [u8; MAX_MATERIALS],
    max_height: f32,
) -> bool {
    // Never place plants on roads or rivers.
    if look[MAT_ROAD as usize] > 70 || look[MAT_RIVER as usize] > 70 {
        return false;
    }
    if matches!(kind, TerrainKind::Islands) && h < 1.2 {
        return false;
    }
    match plant {
        0..=2 => {
            // Trees need gentle-to-moderate soil/grass below snowline.
            if slope > 0.24 || look[MAT_SNOW as usize] > 40 || h > max_height * 0.54 {
                return false;
            }
            let green = look[MAT_GRASS as usize] as u32 + look[MAT_DIRT as usize] as u32;
            match kind {
                TerrainKind::Hills | TerrainKind::Flat => green > 150,
                TerrainKind::Mountains => green > 130 && h < max_height * 0.44,
                TerrainKind::Islands => green > 140 && h > 3.5,
                _ => false,
            }
        }
        3 => {
            if slope > 0.30 || look[MAT_SNOW as usize] > 35 {
                return false;
            }
            let ok_mat = look[MAT_GRASS as usize] as u32 + look[MAT_DIRT as usize] as u32;
            match kind {
                TerrainKind::Dunes => false,
                TerrainKind::Canyon => slope < 0.20 && look[MAT_DIRT as usize] > 120 && h < max_height * 0.35,
                _ => ok_mat > 120,
            }
        }
        4 => {
            // Small stones prefer slopes, rock edges, dirt, and dry ground.
            slope < 0.55 && (look[MAT_ROCK as usize] > 50 || look[MAT_DIRT as usize] > 70 || look[MAT_SAND as usize] > 80)
        }
        5 => {
            // Boulders settle beneath cliffs, on rocky slopes, and canyon floors.
            slope < 0.42 && !matches!(kind, TerrainKind::Dunes)
                && (look[MAT_ROCK as usize] > 70 || (look[MAT_DIRT as usize] > 100 && !matches!(kind, TerrainKind::Flat)))
        }
        6 => {
            // Wildflowers only in sunny grassy meadows below snow.
            matches!(kind, TerrainKind::Hills | TerrainKind::Islands | TerrainKind::Flat)
                && slope < 0.16 && look[MAT_GRASS as usize] > 180
        }
        _ => false,
    }
}

/// Scatters deterministic trees, bushes, stones, boulders, and wildflowers on a cropped `tile`.
pub fn scatter_plants(
    tile: &TerrainTile,
    looks: &[[u8; MAX_MATERIALS]],
    kind: TerrainKind,
    max_height: f32,
    seed: u32,
    edits: &[TerrainEdit],
) -> Vec<PlantInstance> {
    if matches!(kind, TerrainKind::Flat) && edits.is_empty() {
        return Vec::new();
    }
    let origin = tile.world_origin();
    let span = tile.tile_span();
    let mut out = Vec::new();
    // Skip very coarse far tiles to keep instancing budgets tiny.
    if tile.cell_size > 2.5 {
        return out;
    }

    // (plant_kind, cell_metres, base_probability, salt)
    let specs: &[(u8, f32, f32, u32)] = match kind {
        TerrainKind::Hills => &[
            (1, 13.0, 0.30, 11), // oak
            (2, 15.0, 0.24, 17), // birch
            (3, 8.5, 0.26, 23),  // bush
            (4, 9.0, 0.18, 29),  // stone
            (5, 22.0, 0.14, 31), // boulder
            (6, 6.5, 0.22, 37),  // flower
        ],
        TerrainKind::Mountains => &[
            (0, 10.5, 0.42, 41), // pine
            (3, 10.0, 0.22, 43), // bush
            (4, 8.0, 0.26, 47),  // stone
            (5, 18.0, 0.24, 53), // boulder
        ],
        TerrainKind::Islands => &[
            (1, 14.0, 0.26, 59), // oak
            (0, 16.0, 0.20, 61), // pine
            (3, 9.0, 0.28, 67),  // bush
            (4, 10.0, 0.18, 71), // stone
            (5, 20.0, 0.20, 73), // boulder
            (6, 7.5, 0.18, 79),  // flower
        ],
        TerrainKind::Canyon => &[
            (3, 14.0, 0.16, 83), // dry shrub
            (4, 9.0, 0.28, 89),  // stone
            (5, 18.0, 0.28, 97), // boulder
        ],
        TerrainKind::Dunes => &[
            (4, 24.0, 0.08, 101), // sparse pebble/stone
        ],
        TerrainKind::Flat => &[],
    };

    for &(pk, step, prob, salt) in specs {
        let cx0 = (origin.x / step).floor() as i32;
        let cx1 = ((origin.x + span) / step).floor() as i32;
        let cz0 = (origin.z / step).floor() as i32;
        let cz1 = ((origin.z + span) / step).floor() as i32;
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let roll = u01(hash3(seed, salt ^ 99, cx, cz));
                if roll > (prob * 1.35).min(0.95) {
                    continue;
                }
                let h0 = hash3(seed, salt, cx, cz);
                let jx = 0.15 + u01(h0) * 0.70;
                let jz = 0.15 + u01(h0 >> 8) * 0.70;
                let wx = (cx as f32 + jx) * step;
                let wz = (cz as f32 + jz) * step;
                if wx < origin.x || wx >= origin.x + span || wz < origin.z || wz >= origin.z + span {
                    continue;
                }
                // Forest groves clump naturally with low-frequency noise instead of uniform wallpaper.
                let clump = if pk <= 2 {
                    let (grove, _, _) = noise_d(wx * 0.018 + 3.7, wz * 0.018 - 1.9, seed ^ salt);
                    (grove + 0.55).clamp(0.1, 1.35)
                } else {
                    1.0
                };
                if roll > (prob * clump).clamp(0.0, 0.95) {
                    continue;
                }
                if cleared_at(wx, wz, edits) {
                    continue;
                }
                let (lx, lz) = (wx - origin.x, wz - origin.z);
                let y = tile.height_at_local(lx, lz);
                let slope = (1.0 - tile.normal_at_local(lx, lz).y).clamp(0.0, 1.0);
                let look = sample_look(looks, tile, lx, lz);
                if !is_valid_natural(kind, pk, y, slope, look, max_height) {
                    continue;
                }
                let h1 = hash3(seed, salt ^ 0x5555, cx, cz);
                let yaw = u01(h1) * TAU;
                let scale = match pk {
                    0..=2 => 0.78 + u01(h1 >> 8) * 0.48,
                    3 => 0.75 + u01(h1 >> 8) * 0.65,
                    4 => 0.65 + u01(h1 >> 8) * 0.95,
                    5 => 0.70 + u01(h1 >> 8) * 0.85,
                    _ => 0.80 + u01(h1 >> 8) * 0.50,
                };
                let age = ((h1 >> 16) % 3) as u8;
                out.push(PlantInstance { position: Vec3::new(wx, y, wz), yaw, scale, kind: pk, age });
            }
        }
    }

    // Apply explicit `ground plant KIND X,Z RADIUS` groves inside this tile.
    for (ei, e) in edits.iter().enumerate() {
        let TerrainEdit::PlantArea { center, radius, kind: pk } = *e else { continue };
        if pk >= 7 {
            continue; // grass is handled by GrassPatch
        }
        let step = match pk {
            0..=2 => 5.5f32,
            3 => 3.5,
            4 => 3.0,
            5 => 7.0,
            _ => 1.8,
        };
        let min_x = (center.x - radius).max(origin.x);
        let max_x = (center.x + radius).min(origin.x + span - 0.01);
        let min_z = (center.y - radius).max(origin.z);
        let max_z = (center.y + radius).min(origin.z + span - 0.01);
        if min_x > max_x || min_z > max_z {
            continue;
        }
        let cx0 = (min_x / step).floor() as i32;
        let cx1 = (max_x / step).floor() as i32;
        let cz0 = (min_z / step).floor() as i32;
        let cz1 = (max_z / step).floor() as i32;
        let salt = 1000u32.wrapping_add(ei as u32 * 31);
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let h0 = hash3(seed, salt, cx, cz);
                let wx = (cx as f32 + 0.15 + u01(h0) * 0.70) * step;
                let wz = (cz as f32 + 0.15 + u01(h0 >> 8) * 0.70) * step;
                let (dx, dz) = (wx - center.x, wz - center.y);
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                if wx < origin.x || wx >= origin.x + span || wz < origin.z || wz >= origin.z + span {
                    continue;
                }
                // Respect later `clear` edits after this `plant`.
                if cleared_at(wx, wz, &edits[ei + 1..]) {
                    continue;
                }
                let (lx, lz) = (wx - origin.x, wz - origin.z);
                let y = tile.height_at_local(lx, lz);
                let h1 = hash3(seed, salt ^ 77, cx, cz);
                let _ = plant_name(pk);
                out.push(PlantInstance {
                    position: Vec3::new(wx, y, wz),
                    yaw: u01(h1) * TAU,
                    scale: 0.8 + u01(h1 >> 8) * 0.45,
                    kind: pk,
                    age: ((h1 >> 16) % 3) as u8,
                });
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
    let patch_span = 16.0f32;
    let nx = (span / patch_span).ceil() as usize;
    let mut out = Vec::with_capacity(nx * nx);
    for pz in 0..nx {
        for px in 0..nx {
            let lx0 = px as f32 * patch_span;
            let lz0 = pz as f32 * patch_span;
            let w = (span - lx0).min(patch_span);
            let h = (span - lz0).min(patch_span);
            if w < 1.0 || h < 1.0 {
                continue;
            }
            let cx = origin.x + lx0 + w * 0.5;
            let cz = origin.z + lz0 + h * 0.5;
            if cleared_at(cx, cz, edits) {
                continue;
            }
            let mut sum_g = 0.0f32;
            let mut samples = 0.0f32;
            let mut min_y = f32::MAX;
            let mut max_y = f32::MIN;
            let mut heights = [0.0f32; 25];
            for j in 0..=4 {
                for i in 0..=4 {
                    let sx = lx0 + w * (i as f32 * 0.25);
                    let sz = lz0 + h * (j as f32 * 0.25);
                    let y = tile.height_at_local(sx, sz);
                    heights[j * 5 + i] = y;
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    let l = sample_look(looks, tile, sx, sz);
                    sum_g += l[MAT_GRASS as usize] as f32 / 255.0;
                    samples += 1.0;
                }
            }
            let mut density = sum_g / samples.max(1.0);
            for e in edits {
                if let TerrainEdit::PlantArea { center, radius, kind: 7 } = *e {
                    let (dx, dz) = (cx - center.x, cz - center.y);
                    if dx * dx + dz * dz <= (radius + patch_span * 0.5).powi(2) {
                        density = density.max(0.95);
                    }
                }
            }
            if density < 0.12 {
                continue;
            }
            let pseed = hash3(seed, 777, (cx / patch_span).floor() as i32, (cz / patch_span).floor() as i32);
            out.push(GrassPatch {
                corner: Vec2::new(origin.x + lx0, origin.z + lz0),
                span: w.max(h),
                min_y,
                max_y: max_y + 0.75,
                density: density.clamp(0.0, 1.0),
                seed: pseed,
                heights,
            });
        }
    }
    out
}
