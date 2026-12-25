//! Tiled navigation mesh construction with deterministic parallel rebuilds via `aero_jobs::Pool`.
use crate::navmesh::{NavError, NavMesh, NavPoly, NavTile};
use crate::voxel::{Heightfield, NavConfig, OpenCell};
use aero_jobs::Pool;
use aero_math::{Aabb, Vec3};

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
    let tx0 = (bounds.min.x / tile_world).floor() as i32;
    let tx1 = (bounds.max.x / tile_world).floor() as i32;
    let tz0 = (bounds.min.z / tile_world).floor() as i32;
    let tz1 = (bounds.max.z / tile_world).floor() as i32;
    let mut coords = Vec::new();
    for tz in tz0..=tz1 {
        for tx in tx0..=tx1 {
            coords.push((tx, tz));
        }
    }
    if coords.len() > 4096 {
        return Err(NavError::new(format!("too many tiles: {}", coords.len())));
    }
    let mut built: Vec<Option<NavTile>> = vec![None; coords.len()];
    let out_ptr = TilePtr(built.as_mut_ptr());
    let grain = (coords.len() / pool.threads().max(1)).max(1);
    pool.run(coords.len(), grain, &|range| {
        for i in range {
            let (tx, tz) = coords[i];
            let tile = build_single_tile(tx, tz, input, cfg);
            // Sound because each index `i` writes only its own slot.
            unsafe { *out_ptr.get().add(i) = if tile.polys.is_empty() { None } else { Some(tile) }; }
        }
    });
    let mut mesh = NavMesh::new(tile_world, cfg.max_climb);
    for t in built.into_iter().flatten() {
        mesh.tiles.push(t);
    }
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
    let open = hf.extract_open_cells(cfg);
    let max_step = (cfg.max_climb / cfg.cell_height).floor().max(0.0) as i32;
    let polys = extract_convex_polys(&open, size, pad, inner, origin_x, origin_z, cfg, max_step);
    let mut bounds = hf.tile_bounds(pad);
    if !polys.is_empty() {
        let mut ymin = f32::MAX;
        let mut ymax = f32::MIN;
        for p in &polys {
            ymin = ymin.min(p.bounds.min.y);
            ymax = ymax.max(p.bounds.max.y);
        }
        bounds.min.y = ymin - cfg.cell_height;
        bounds.max.y = ymax + cfg.cell_height;
    }
    NavTile { tx, tz, bounds, polys }
}

/// Greedily merges coplanar-height walkable cells into maximal axis-aligned convex quads.
/// Guarantees clean shared portal boundaries between neighbors and zero non-convex polygons.
fn extract_convex_polys(
    open: &[Option<OpenCell>],
    stride: usize,
    pad: usize,
    inner: usize,
    origin_x: f32,
    origin_z: f32,
    cfg: &NavConfig,
    max_step: i32,
) -> Vec<NavPoly> {
    let mut used = vec![false; inner * inner];
    let mut polys = Vec::new();
    let idx = |lx: usize, lz: usize| (lz + pad) * stride + (lx + pad);

    for lz in 0..inner {
        for lx in 0..inner {
            if used[lz * inner + lx] { continue; }
            let Some(seed) = open[idx(lx, lz)] else { continue };
            // Expand right while same area and gentle slope.
            let mut w = 1usize;
            while lx + w < inner && !used[lz * inner + lx + w] {
                match open[idx(lx + w, lz)] {
                    Some(c) if c.area == seed.area && (c.y - seed.y).abs() <= max_step
                        && is_planar_row(open, idx, lx, lz, w + 1, seed.y, max_step) => w += 1,
                    _ => break,
                }
            }
            // Expand forward in Z while every cell in row matches area and height tolerance.
            let mut d = 1usize;
            while lz + d < inner {
                let mut ok = true;
                for dx in 0..w {
                    if used[(lz + d) * inner + lx + dx] { ok = false; break; }
                    match open[idx(lx + dx, lz + d)] {
                        Some(c) if c.area == seed.area && (c.y - seed.y).abs() <= max_step => {}
                        _ => { ok = false; break; }
                    }
                }
                if ok { d += 1; } else { break; }
            }
            for dz in 0..d {
                for dx in 0..w {
                    used[(lz + dz) * inner + lx + dx] = true;
                }
            }
            let x0 = origin_x + (lx + pad) as f32 * cfg.cell_size;
            let x1 = origin_x + (lx + pad + w) as f32 * cfg.cell_size;
            let z0 = origin_z + (lz + pad) as f32 * cfg.cell_size;
            let z1 = origin_z + (lz + pad + d) as f32 * cfg.cell_size;
            let y00 = corner_y(open, idx, lx, lz, seed.y) * cfg.cell_height;
            let y10 = corner_y(open, idx, lx + w - 1, lz, seed.y) * cfg.cell_height;
            let y11 = corner_y(open, idx, lx + w - 1, lz + d - 1, seed.y) * cfg.cell_height;
            let y01 = corner_y(open, idx, lx, lz + d - 1, seed.y) * cfg.cell_height;
            // Counter-clockwise winding in XZ viewed from +Y.
            let verts = vec![
                Vec3::new(x0, y00, z0),
                Vec3::new(x0, y01, z1),
                Vec3::new(x1, y11, z1),
                Vec3::new(x1, y10, z0),
            ];
            polys.push(NavPoly::new(verts, seed.area));
        }
    }
    polys
}

fn is_planar_row(
    open: &[Option<OpenCell>],
    idx: impl Fn(usize, usize) -> usize,
    lx: usize,
    lz: usize,
    w: usize,
    base_y: i32,
    max_step: i32,
) -> bool {
    if w <= 2 { return true; }
    let Some(end) = open[idx(lx + w - 1, lz)] else { return false };
    let slope = (end.y - base_y).abs();
    slope <= max_step
}

fn corner_y(
    open: &[Option<OpenCell>],
    idx: impl Fn(usize, usize) -> usize,
    lx: usize,
    lz: usize,
    fallback: i32,
) -> f32 {
    open[idx(lx, lz)].map_or(fallback, |c| c.y) as f32
}

struct TilePtr(*mut Option<NavTile>);
unsafe impl Sync for TilePtr {}
unsafe impl Send for TilePtr {}
impl TilePtr {
    fn get(&self) -> *mut Option<NavTile> {
        self.0
    }
}
