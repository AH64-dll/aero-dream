//! Tiled navigation mesh construction with deterministic parallel rebuilds via `aero_jobs::Pool`.
use crate::navmesh::{NavError, NavMesh, NavTile};
use crate::rects::walkable_rects;
use crate::voxel::{Heightfield, NavConfig};
use aero_jobs::Pool;
use aero_math::{Aabb, Vec3};

/// Tiles have numbers from minus this to this, so that counting their cells stays inside an `i32`.
pub const FARTHEST_TILE: f32 = 8e6;

/// Triangle soup input for navigation mesh generation.
#[derive(Clone, Debug)]
pub struct NavBuildInput<'a> {
    pub vertices: &'a [Vec3],
    pub indices: &'a [u32],
    pub areas: &'a [u8],
}

/// Builds a complete tiled `NavMesh` in parallel; output is identical for any thread count.
pub fn build_navmesh(
    pool: &Pool,
    input: &NavBuildInput<'_>,
    cfg: &NavConfig,
) -> Result<NavMesh, NavError> {
    if !cfg.cell_size.is_finite() || cfg.cell_size <= 0.01 {
        return Err(NavError::new("invalid cell_size"));
    }
    if !cfg.cell_height.is_finite() || cfg.cell_height <= 0.01 {
        return Err(NavError::new("invalid cell_height"));
    }
    if cfg.tile_cells < 4 || cfg.tile_cells > 256 {
        return Err(NavError::new("tile_cells must be in 4..=256"));
    }
    if input.vertices.is_empty() || input.indices.len() < 3 {
        return Ok(NavMesh::new(cfg.tile_cells as f32 * cfg.cell_size, cfg.max_climb));
    }
    let bounds = Aabb::of(input.vertices);
    let tile_world = cfg.tile_cells as f32 * cfg.cell_size;
    let number = |v: f32| (v / tile_world).floor();
    let [tx0, tx1, tz0, tz1] = [bounds.min.x, bounds.max.x, bounds.min.z, bounds.max.z].map(number);
    // Counted before they are listed: one stray vertex far away asks for billions.
    let count = (tx1 - tx0 + 1.0) * (tz1 - tz0 + 1.0);
    if !(count <= 4096.0) {
        return Err(NavError::new(format!("too many tiles: {count}")));
    }
    if [tx0, tx1, tz0, tz1].iter().any(|n| n.abs() > FARTHEST_TILE) {
        return Err(NavError::new("the ground is too far from the middle of the world"));
    }
    let mut coords = Vec::new();
    for tz in tz0 as i32..=tz1 as i32 {
        for tx in tx0 as i32..=tx1 as i32 { coords.push((tx, tz)); }
    }
    let mut built: Vec<Option<NavTile>> = vec![None; coords.len()];
    let grain = (coords.len() / pool.threads().max(1)).max(1);
    pool.slices(&mut built, grain, |start, some| {
        for (out, &(tx, tz)) in some.iter_mut().zip(&coords[start..]) {
            let tile = build_single_tile(tx, tz, input, cfg);
            *out = (!tile.polys.is_empty()).then_some(tile);
        }
    });
    let mut mesh = NavMesh::new(tile_world, cfg.max_climb);
    for t in built.into_iter().flatten() { mesh.tiles.push(t); }
    mesh.tiles.sort_by_key(|t| (t.tx, t.tz));
    mesh.relink_portals();
    Ok(mesh)
}

/// Rebuilds a single tile `(tx, tz)` from `input` without touching other tiles.
pub fn build_single_tile(tx: i32, tz: i32, input: &NavBuildInput<'_>, cfg: &NavConfig) -> NavTile {
    let pad = ((cfg.agent_radius / cfg.cell_size).ceil() as usize).max(1);
    let inner = cfg.tile_cells;
    let size = inner + pad * 2;
    let tile_world = inner as f32 * cfg.cell_size;
    let origin_x = tx as f32 * tile_world - pad as f32 * cfg.cell_size;
    let origin_z = tz as f32 * tile_world - pad as f32 * cfg.cell_size;
    let mut hf = Heightfield::new(size, size, origin_x, origin_z, cfg);
    hf.rasterize_triangles(input.vertices, input.indices, input.areas, cfg);
    let chf = hf.build_compact(cfg);
    let polys = walkable_rects(&chf, pad, inner, [tx * inner as i32, tz * inner as i32], cfg);
    let mut bounds = hf.tile_bounds(pad);
    if !polys.is_empty() {
        let (mut ymin, mut ymax) = (f32::MAX, f32::MIN);
        for p in &polys {
            ymin = ymin.min(p.bounds.min.y);
            ymax = ymax.max(p.bounds.max.y);
        }
        bounds.min.y = ymin - cfg.cell_height;
        bounds.max.y = ymax + cfg.cell_height;
    }
    NavTile { tx, tz, bounds, polys }
}
