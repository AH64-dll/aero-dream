//! Deterministic blue-noise prop scatter by rules (slope, height, material, clearance, clusters).
use crate::heightfield::TerrainTile;
use crate::splat::MAX_MATERIALS;
use aero_math::{noise, rng::hash, Vec3, TAU};

/// Placement constraints for one prop species (trees, shrubs, boulders).
#[derive(Clone, Copy, Debug)]
pub struct ScatterRule {
    pub id: u32,
    pub min_dist: f32,
    pub clearance: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub max_slope: f32,
    pub required_material: Option<usize>,
    pub cluster_freq: f32,
    pub cluster_threshold: f32,
    pub density: f32, // 0..=1 chance per blue-noise cell
    pub min_scale: f32,
    pub max_scale: f32,
}

impl Default for ScatterRule {
    fn default() -> Self {
        Self {
            id: 1,
            min_dist: 3.0,
            clearance: 0.5,
            min_height: -100.0,
            max_height: 500.0,
            max_slope: 0.45,
            required_material: None,
            cluster_freq: 0.0,
            cluster_threshold: 0.0,
            density: 0.8,
            min_scale: 0.85,
            max_scale: 1.2,
        }
    }
}

/// One placed prop instance emitted in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterInstance {
    pub rule_id: u32,
    pub position: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

fn cell_hash(seed: u64, rule: u32, cx: i64, cz: i64) -> u64 {
    let a = hash(cx as u32 ^ rule.wrapping_mul(0x27D4_EB2D)) as u64;
    let b = hash(cz as u32 ^ (seed as u32)) as u64;
    let c = hash((seed >> 32) as u32 ^ cx.wrapping_mul(31) as u32 ^ cz.wrapping_mul(17) as u32) as u64;
    (a << 32) ^ b ^ c.rotate_left(13)
}

fn candidate_in_cell(rule: &ScatterRule, seed: u64, cx: i64, cz: i64, cell_w: f32) -> (f32, f32, u64) {
    let h = cell_hash(seed, rule.id, cx, cz);
    let jx = (h & 0xFFFF) as f32 / 65536.0;
    let jz = ((h >> 16) & 0xFFFF) as f32 / 65536.0;
    let pad = 0.15; // stratified inner jitter guarantees clean blue-noise separation
    let wx = (cx as f32 + pad + jx * (1.0 - 2.0 * pad)) * cell_w;
    let wz = (cz as f32 + pad + jz * (1.0 - 2.0 * pad)) * cell_w;
    (wx, wz, h)
}

/// Places props on `tile` independently of tile generation order (`same seed => identical result`).
pub fn scatter_tile(
    tile: &TerrainTile,
    rules: &[ScatterRule],
    splat: Option<&[[f32; MAX_MATERIALS]]>,
    seed: u64,
) -> Vec<ScatterInstance> {
    let o = tile.world_origin();
    let span = tile.tile_span();
    let mut out = Vec::new();
    let max_cell_r = rules
        .iter()
        .map(|r| r.min_dist.max(r.clearance * 2.0).max(0.5))
        .fold(1.0f32, f32::max);
    let grid_dim = ((span / max_cell_r).ceil() as usize).clamp(1, 256);
    let inv_grid = 1.0 / (span / grid_dim as f32).max(1e-4);
    let mut grid: Vec<Vec<(f32, f32, f32)>> = vec![Vec::new(); grid_dim * grid_dim];

    for rule in rules {
        let min_d = rule.min_dist.max(0.25);
        let cell_w = min_d * 1.15;
        let cx0 = (o.x / cell_w).floor() as i64;
        let cx1 = ((o.x + span) / cell_w).floor() as i64;
        let cz0 = (o.z / cell_w).floor() as i64;
        let cz1 = ((o.z + span) / cell_w).floor() as i64;

        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let (wx, wz, h) = candidate_in_cell(rule, seed, cx, cz, cell_w);
                if wx < o.x || wx >= o.x + span || wz < o.z || wz >= o.z + span {
                    continue;
                }
                let prob = ((h >> 32) & 0xFFFF) as f32 / 65536.0;
                if prob > rule.density.clamp(0.0, 1.0) {
                    continue;
                }
                let lx = wx - o.x;
                let lz = wz - o.z;
                let y = tile.height_at_local(lx, lz);
                if y < rule.min_height || y > rule.max_height {
                    continue;
                }
                let n = tile.normal_at_local(lx, lz);
                let slope = (1.0 - n.y).clamp(0.0, 1.0);
                if slope > rule.max_slope {
                    continue;
                }
                if rule.cluster_freq > 0.0 {
                    let p = Vec3::new(wx * rule.cluster_freq, 0.0, wz * rule.cluster_freq);
                    let cv = noise::perlin(p, seed as u32);
                    if cv < rule.cluster_threshold {
                        continue;
                    }
                }
                if let (Some(mat), Some(weights)) = (rule.required_material, splat) {
                    let ix = ((lx / tile.cell_size).round() as usize).min(tile.size - 1);
                    let iz = ((lz / tile.cell_size).round() as usize).min(tile.size - 1);
                    if weights[iz * tile.size + ix][mat.min(MAX_MATERIALS - 1)] < 0.35 {
                        continue;
                    }
                }
                let gx = ((lx * inv_grid) as usize).min(grid_dim - 1);
                let gz = ((lz * inv_grid) as usize).min(grid_dim - 1);
                let mut too_close = false;
                'nbr: for dz in -1isize..=1 {
                    let nz = gz as isize + dz;
                    if nz < 0 || nz >= grid_dim as isize { continue; }
                    for dx in -1isize..=1 {
                        let nx = gx as isize + dx;
                        if nx < 0 || nx >= grid_dim as isize { continue; }
                        for &(px, pz, pc) in &grid[nz as usize * grid_dim + nx as usize] {
                            let req = min_d.max(rule.clearance + pc);
                            if (wx - px) * (wx - px) + (wz - pz) * (wz - pz) < req * req {
                                too_close = true;
                                break 'nbr;
                            }
                        }
                    }
                }
                if too_close {
                    continue;
                }
                let yaw = ((h >> 48) as f32 / 65536.0) * TAU;
                let s_t = ((h >> 8) & 0xFFFF) as f32 / 65536.0;
                let scale = rule.min_scale + (rule.max_scale - rule.min_scale) * s_t;
                grid[gz * grid_dim + gx].push((wx, wz, rule.clearance.max(0.0)));
                out.push(ScatterInstance { rule_id: rule.id, position: Vec3::new(wx, y, wz), yaw, scale });
            }
        }
    }
    out
}
