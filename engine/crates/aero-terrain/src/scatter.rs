//! Border-safe deterministic blue-noise prop scatter and compact 16-byte instances.
use crate::heightfield::TerrainTile;
use crate::splat::{MAT_RIVER, MAT_ROAD, MAX_MATERIALS};
use aero_math::{noise, rng::hash, Vec3, TAU};

/// Placement constraints for one prop species (trees, shrubs, boulders, grass clumps).
#[derive(Clone, Copy, Debug)]
pub struct ScatterRule {
    pub id: u32,
    pub min_dist: f32,
    pub clearance: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub max_slope: f32,
    pub required_material: Option<usize>,
    pub avoid_roads_rivers: bool,
    pub cluster_freq: f32,
    pub cluster_threshold: f32,
    pub density: f32,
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
            avoid_roads_rivers: true,
            cluster_freq: 0.0,
            cluster_threshold: 0.0,
            density: 0.8,
            min_scale: 0.85,
            max_scale: 1.2,
        }
    }
}

/// Full-precision placed prop instance emitted in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterInstance {
    pub rule_id: u32,
    pub position: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

/// Compact 16-byte GPU instance (`pos` 12 B + packed `yaw:12 | scale:12 | kind:8` 4 B).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropInstance {
    pub pos: [f32; 3],
    pub packed: u32,
}

const _: () = assert!(std::mem::size_of::<PropInstance>() == 16);

impl PropInstance {
    /// Packs world position, `yaw` (`0..TAU`), `scale` (`0..4.0`), and `kind` (`0..255`).
    pub fn pack(pos: Vec3, yaw: f32, scale: f32, kind: u8) -> Self {
        let y_norm = yaw.rem_euclid(TAU) / TAU;
        let y12 = ((y_norm * 4095.0).round() as u32).min(4095);
        let s_norm = (scale / 4.0).clamp(0.0, 1.0);
        let s12 = ((s_norm * 4095.0).round() as u32).min(4095);
        let packed = y12 | (s12 << 12) | ((kind as u32) << 24);
        Self { pos: [pos.x, pos.y, pos.z], packed }
    }

    pub fn yaw(self) -> f32 {
        (self.packed & 0x0FFF) as f32 * (TAU / 4095.0)
    }

    pub fn scale(self) -> f32 {
        ((self.packed >> 12) & 0x0FFF) as f32 * (4.0 / 4095.0)
    }

    pub fn kind(self) -> u8 {
        ((self.packed >> 24) & 0xFF) as u8
    }

    pub fn position(self) -> Vec3 {
        Vec3::new(self.pos[0], self.pos[1], self.pos[2])
    }
}

/// Computes surviving grass blade count after distance thinning (supports 2M-blade budgets).
pub fn grass_thin_count(total_blades: usize, dist_m: f32, max_dist_m: f32) -> usize {
    if max_dist_m <= 1e-3 || dist_m <= 0.0 {
        return total_blades;
    }
    if dist_m >= max_dist_m {
        return 0;
    }
    let u = 1.0 - (dist_m / max_dist_m);
    ((total_blades as f64) * (u * u) as f64).round() as usize
}

fn cell_hash(seed: u64, rule: u32, cx: i64, cz: i64) -> u64 {
    let s0 = seed as u32;
    let s1 = (seed >> 32) as u32;
    let a = hash((cx as u32).wrapping_mul(0x9E37_79B1) ^ s0 ^ rule.wrapping_mul(0x27D4_EB2D)) as u64;
    let b = hash((cz as u32).wrapping_mul(0x85EB_CA77) ^ s1 ^ rule.wrapping_mul(0x1656_67B1)) as u64;
    let c = hash(cx as u32 ^ (cz as u32).rotate_left(16) ^ s0.rotate_left(7) ^ s1) as u64;
    (a << 32) ^ b ^ c.rotate_left(19)
}

#[derive(Clone, Copy)]
struct Cand {
    wx: f32,
    wz: f32,
    cx: i64,
    cz: i64,
    prio: u64,
    yaw: f32,
    scale: f32,
    clearance: f32,
    inside: bool,
}

fn make_candidate(rule: &ScatterRule, seed: u64, cx: i64, cz: i64, cell_w: f32) -> Option<(f32, f32, u64)> {
    let h = cell_hash(seed, rule.id, cx, cz);
    let prob = ((h >> 32) & 0xFFFF) as f32 / 65536.0;
    if prob > rule.density.clamp(0.0, 1.0) {
        return None;
    }
    let jx = (h & 0xFFFF) as f32 / 65536.0;
    let jz = ((h >> 16) & 0xFFFF) as f32 / 65536.0;
    let pad = 0.15;
    let wx = (cx as f32 + pad + jx * (1.0 - 2.0 * pad)) * cell_w;
    let wz = (cz as f32 + pad + jz * (1.0 - 2.0 * pad)) * cell_w;
    Some((wx, wz, h))
}

/// Deterministic order-independent blue-noise scatter consistent across exact tile borders.
///
/// Evaluates a halo ring of cells around the tile and resolves conflicts strictly by global
/// coordinate hash priority so neighboring tiles never produce overlapping props across seams.
pub fn scatter_tile(
    tile: &TerrainTile,
    rules: &[ScatterRule],
    splat: Option<&[[f32; MAX_MATERIALS]]>,
    seed: u64,
) -> Vec<ScatterInstance> {
    let o = tile.world_origin();
    let span = tile.tile_span();
    let mut out = Vec::new();
    let max_halo = rules
        .iter()
        .map(|r| r.min_dist.max(r.clearance * 2.0).max(0.5))
        .fold(1.0f32, f32::max);
    let ext_span = span + 2.0 * max_halo;
    let grid_dim = ((ext_span / max_halo).floor() as usize).clamp(1, 256);
    let inv_grid = 1.0 / (ext_span / grid_dim as f32).max(1e-4);
    let mut grid: Vec<Vec<(f32, f32, f32)>> = vec![Vec::new(); grid_dim * grid_dim];

    for rule in rules {
        let min_d = rule.min_dist.max(0.25);
        let cell_w = min_d * 1.15;
        let cx0 = ((o.x - max_halo) / cell_w).floor() as i64;
        let cx1 = ((o.x + span + max_halo) / cell_w).floor() as i64;
        let cz0 = ((o.z - max_halo) / cell_w).floor() as i64;
        let cz1 = ((o.z + span + max_halo) / cell_w).floor() as i64;

        let mut cands: Vec<Cand> = Vec::new();
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let Some((wx, wz, h)) = make_candidate(rule, seed, cx, cz, cell_w) else { continue };
                if wx < o.x - max_halo || wx >= o.x + span + max_halo { continue; }
                if wz < o.z - max_halo || wz >= o.z + span + max_halo { continue; }
                let inside = wx >= o.x && wx < o.x + span && wz >= o.z && wz < o.z + span;
                if rule.cluster_freq > 0.0 {
                    let p = Vec3::new(wx * rule.cluster_freq, 0.0, wz * rule.cluster_freq);
                    if noise::perlin(p, seed as u32) < rule.cluster_threshold { continue; }
                }
                if inside {
                    let lx = wx - o.x;
                    let lz = wz - o.z;
                    let y = tile.height_at_local(lx, lz);
                    if y < rule.min_height || y > rule.max_height { continue; }
                    let slope = (1.0 - tile.normal_at_local(lx, lz).y).clamp(0.0, 1.0);
                    if slope > rule.max_slope { continue; }
                    let ix = ((lx / tile.cell_size).round() as usize).min(tile.size - 1);
                    let iz = ((lz / tile.cell_size).round() as usize).min(tile.size - 1);
                    let idx = iz * tile.size + ix;
                    if rule.avoid_roads_rivers
                        && tile.paint_amount[idx] >= 0.35
                        && (tile.paint_layer[idx] == MAT_ROAD || tile.paint_layer[idx] == MAT_RIVER)
                    {
                        continue;
                    }
                    if let (Some(mat), Some(weights)) = (rule.required_material, splat) {
                        if weights[idx][mat.min(MAX_MATERIALS - 1)] < 0.35 { continue; }
                    }
                }
                let yaw = ((h >> 48) as f32 / 65536.0) * TAU;
                let s_t = ((h >> 8) & 0xFFFF) as f32 / 65536.0;
                let scale = rule.min_scale + (rule.max_scale - rule.min_scale) * s_t;
                cands.push(Cand {
                    wx, wz, cx, cz, prio: cell_hash(seed ^ 0xA5A5_5A5A, rule.id, cx, cz),
                    yaw, scale, clearance: rule.clearance.max(0.0), inside,
                });
            }
        }
        // Deterministic 1-hop priority acceptance: a candidate survives iff no higher-priority
        // candidate within `req` exists in the halo. Mathematically prevents cross-border overlaps.
        cands.sort_unstable_by(|a, b| (b.prio, b.cx, b.cz).cmp(&(a.prio, a.cx, a.cz)));
        for c in cands {
            let hx = c.wx - (o.x - max_halo);
            let hz = c.wz - (o.z - max_halo);
            let gx = ((hx * inv_grid) as usize).min(grid_dim - 1);
            let gz = ((hz * inv_grid) as usize).min(grid_dim - 1);
            let mut blocked = false;
            'nbr: for dz in -1isize..=1 {
                let nz = gz as isize + dz;
                if nz < 0 || nz >= grid_dim as isize { continue; }
                for dx in -1isize..=1 {
                    let nx = gx as isize + dx;
                    if nx < 0 || nx >= grid_dim as isize { continue; }
                    for &(px, pz, pc) in &grid[nz as usize * grid_dim + nx as usize] {
                        let req = min_d.max(c.clearance + pc);
                        let ddx = c.wx - px;
                        let ddz = c.wz - pz;
                        if ddx * ddx + ddz * ddz < req * req {
                            blocked = true;
                            break 'nbr;
                        }
                    }
                }
            }
            // Insert all higher-priority candidates (including halo) so adjacent tiles agree 100%.
            grid[gz * grid_dim + gx].push((c.wx, c.wz, c.clearance));
            if blocked || !c.inside { continue; }
            let y = tile.height_at_local(c.wx - o.x, c.wz - o.z);
            out.push(ScatterInstance {
                rule_id: rule.id,
                position: Vec3::new(c.wx, y, c.wz),
                yaw: c.yaw,
                scale: c.scale,
            });
        }
    }
    out
}

/// Convenience wrapper returning compact 16-byte GPU-ready [`PropInstance`]s.
pub fn scatter_tile_compact(
    tile: &TerrainTile,
    rules: &[ScatterRule],
    splat: Option<&[[f32; MAX_MATERIALS]]>,
    seed: u64,
) -> Vec<PropInstance> {
    scatter_tile(tile, rules, splat, seed)
        .into_iter()
        .map(|s| PropInstance::pack(s.position, s.yaw, s.scale, s.rule_id.min(255) as u8))
        .collect()
}
