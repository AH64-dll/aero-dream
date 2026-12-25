//! 4 km x 4 km quadtree LOD selection with 2:1 neighbor balancing and renderer array export.
//!
//! # Renderer Array Contract (`TerrainRenderArrays`)
//! - `shape.positions`: `Vec<Vec3>` — world-space XYZ positions (Y up), length `V`.
//! - `shape.normals`: `Vec<Vec3>` — normalized unit surface normals, length `V`.
//! - `shape.uvs`: `Vec<Vec2>` — world-space tiled UVs (1 repeat / 8 m), length `V`.
//! - `shape.triangles`: `Vec<[u32; 3]>` — outward CCW indices (includes downward edge skirts).
//! - `splat_weights`: `Vec<[f32; 8]>` — length `V`, normalized per vertex (`sum == 1.0`):
//!   `[0]=grass, [1]=dirt, [2]=rock, [3]=sand, [4]=snow, [5]=mud, [6]=road, [7]=river`.
//!   Pack into two `rgba8unorm` vertex attributes (`w0123`, `w4567`) or an SSBO indexed by vertex.
//! - `morph_heights`: `Vec<f32>` — length `V`, equals `h_coarse - h_fine` at each vertex so the
//!   vertex shader can smoothly morph `pos.y += morph_heights[v] * morph_factor` with zero popping.
use crate::heightfield::TerrainTile;
use crate::lod::build_lod_shape;
use crate::splat::{compute_splat_weights, MaterialRule, MAX_MATERIALS};
use aero_math::Vec2;
use aero_render::Shape;
use std::collections::BTreeMap;

pub const WORLD_4KM: f32 = 4096.0;

/// One selected quadtree leaf covering a square terrain region at LOD `level`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadLeaf {
    pub level: usize,
    pub gx: i32,
    pub gz: i32,
    pub origin_xz: Vec2,
    pub span: f32,
    /// Neighbor LOD levels `[north(-Z), east(+X), south(+Z), west(-X)]`, guaranteed `<= level + 1`.
    pub neighbor_lods: [usize; 4],
}

/// Complete mesh + vertex attributes exported for the terrain renderer.
#[derive(Clone, Debug)]
pub struct TerrainRenderArrays {
    pub shape: Shape,
    pub splat_weights: Vec<[f32; MAX_MATERIALS]>,
    pub morph_heights: Vec<f32>,
}

/// Selects 2:1-balanced quadtree leaves covering a `world_size x world_size` ground centered at `0,0`.
pub fn select_quadtree_leaves(
    cam_xz: Vec2, world_size: f32, base_tile_span: f32, max_lod: usize,
) -> Vec<QuadLeaf> {
    let ws = world_size.max(base_tile_span * 2.0);
    let min_span = base_tile_span.max(16.0);
    let root_level = max_lod.min(6);
    let mut leaves: Vec<QuadLeaf> = Vec::new();
    let half = ws * 0.5;
    split_node(
        cam_xz, Vec2::new(-half, -half), ws, root_level, min_span, &mut leaves,
    );
    balance_neighbors(&mut leaves, min_span);
    leaves
}

fn split_node(
    cam: Vec2, ox: Vec2, span: f32, level: usize, min_span: f32, out: &mut Vec<QuadLeaf>,
) {
    let center = Vec2::new(ox.x + span * 0.5, ox.y + span * 0.5);
    let dx = (cam.x - center.x).abs() - span * 0.5;
    let dz = (cam.y - center.y).abs() - span * 0.5;
    let dist = (dx.max(0.0) * dx.max(0.0) + dz.max(0.0) * dz.max(0.0)).sqrt();
    if level > 0 && span * 0.5 >= min_span && dist < span * 1.15 {
        let hs = span * 0.5;
        let nl = level - 1;
        split_node(cam, ox, hs, nl, min_span, out);
        split_node(cam, Vec2::new(ox.x + hs, ox.y), hs, nl, min_span, out);
        split_node(cam, Vec2::new(ox.x, ox.y + hs), hs, nl, min_span, out);
        split_node(cam, Vec2::new(ox.x + hs, ox.y + hs), hs, nl, min_span, out);
    } else {
        out.push(QuadLeaf {
            level,
            gx: (ox.x / span).round() as i32,
            gz: (ox.y / span).round() as i32,
            origin_xz: ox,
            span,
            neighbor_lods: [level; 4],
        });
    }
}

/// Enforces 2:1 balance (splitting any leaf touching a leaf >1 LOD finer) and fills `neighbor_lods`.
fn balance_neighbors(leaves: &mut Vec<QuadLeaf>, min_span: f32) {
    for _ in 0..8 {
        let mut to_split = vec![false; leaves.len()];
        let mut any = false;
        for i in 0..leaves.len() {
            let a = leaves[i];
            if a.level == 0 || a.span * 0.5 < min_span { continue; }
            for b in leaves.iter() {
                if b.level + 1 >= a.level { continue; }
                if leaves_touch(a, *b) {
                    to_split[i] = true;
                    any = true;
                    break;
                }
            }
        }
        if !any { break; }
        let mut next = Vec::with_capacity(leaves.len() + 16);
        for (i, lf) in leaves.drain(..).enumerate() {
            if to_split[i] {
                let hs = lf.span * 0.5;
                let nl = lf.level - 1;
                for (dx, dz) in [(0.0, 0.0), (hs, 0.0), (0.0, hs), (hs, hs)] {
                    let ox = Vec2::new(lf.origin_xz.x + dx, lf.origin_xz.y + dz);
                    next.push(QuadLeaf {
                        level: nl,
                        gx: (ox.x / hs).round() as i32,
                        gz: (ox.y / hs).round() as i32,
                        origin_xz: ox,
                        span: hs,
                        neighbor_lods: [nl; 4],
                    });
                }
            } else {
                next.push(lf);
            }
        }
        *leaves = next;
    }

    // Compute coarsest touching neighbor LOD along [N(-Z), E(+X), S(+Z), W(-X)].
    let snap: Vec<QuadLeaf> = leaves.clone();
    let mut cell_lookup: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    for (idx, lf) in snap.iter().enumerate() {
        cell_lookup.insert((lf.gx, lf.gz), idx);
    }
    let _ = cell_lookup;
    for lf in leaves.iter_mut() {
        let mut nbrs = [lf.level; 4];
        for o in &snap {
            if o.level <= lf.level { continue; }
            let ax0 = lf.origin_xz.x; let ax1 = ax0 + lf.span;
            let az0 = lf.origin_xz.y; let az1 = az0 + lf.span;
            let bx0 = o.origin_xz.x; let bx1 = bx0 + o.span;
            let bz0 = o.origin_xz.y; let bz1 = bz0 + o.span;
            let x_ov = ax0.max(bx0) < ax1.min(bx1) - 1e-2;
            let z_ov = az0.max(bz0) < az1.min(bz1) - 1e-2;
            if x_ov && (bz1 - az0).abs() < 1e-2 { nbrs[0] = nbrs[0].max(o.level); }
            if z_ov && (bx0 - ax1).abs() < 1e-2 { nbrs[1] = nbrs[1].max(o.level); }
            if x_ov && (bz0 - az1).abs() < 1e-2 { nbrs[2] = nbrs[2].max(o.level); }
            if z_ov && (bx1 - ax0).abs() < 1e-2 { nbrs[3] = nbrs[3].max(o.level); }
        }
        lf.neighbor_lods = nbrs;
    }
}

fn leaves_touch(a: QuadLeaf, b: QuadLeaf) -> bool {
    let ax0 = a.origin_xz.x; let ax1 = ax0 + a.span;
    let az0 = a.origin_xz.y; let az1 = az0 + a.span;
    let bx0 = b.origin_xz.x; let bx1 = bx0 + b.span;
    let bz0 = b.origin_xz.y; let bz1 = bz0 + b.span;
    let x_ov = ax0.max(bx0) < ax1.min(bx1) - 1e-2;
    let z_ov = az0.max(bz0) < az1.min(bz1) - 1e-2;
    let x_adj = (bx1 - ax0).abs() < 1e-2 || (bx0 - ax1).abs() < 1e-2;
    let z_adj = (bz1 - az0).abs() < 1e-2 || (bz0 - az1).abs() < 1e-2;
    (x_ov && z_adj) || (z_ov && x_adj)
}

/// Builds crack-free mesh, vertex-aligned 8-layer splat weights, and geomorph deltas for `tile`.
pub fn build_tile_render_arrays(
    tile: &TerrainTile,
    lod: usize,
    neighbor_lods: [usize; 4],
    skirt_depth: f32,
    rules: &[MaterialRule],
) -> TerrainRenderArrays {
    let shape = build_lod_shape(tile, lod, neighbor_lods, skirt_depth);
    let grid_splat = compute_splat_weights(tile, rules);
    let o = tile.world_origin();
    let cs = tile.cell_size;
    let s = tile.size;
    let max_step = (s - 1).max(1);
    let coarse_step = (1usize << (lod + 1).min(6)).min(max_step);

    let mut splat_weights = Vec::with_capacity(shape.positions.len());
    let mut morph_heights = Vec::with_capacity(shape.positions.len());
    for p in &shape.positions {
        let fx = ((p.x - o.x) / cs).clamp(0.0, (s - 1) as f32);
        let fz = ((p.z - o.z) / cs).clamp(0.0, (s - 1) as f32);
        let ix = (fx.round() as usize).min(s - 1);
        let iz = (fz.round() as usize).min(s - 1);
        splat_weights.push(grid_splat[iz * s + ix]);

        // Linearly interpolate the next-coarser grid level so vertex shaders can geomorph smoothly.
        let gx0 = (ix / coarse_step) * coarse_step;
        let gx1 = (gx0 + coarse_step).min(s - 1);
        let gz0 = (iz / coarse_step) * coarse_step;
        let gz1 = (gz0 + coarse_step).min(s - 1);
        let tx = if gx1 == gx0 { 0.0 } else { (ix - gx0) as f32 / (gx1 - gx0) as f32 };
        let tz = if gz1 == gz0 { 0.0 } else { (iz - gz0) as f32 / (gz1 - gz0) as f32 };
        let h00 = tile.heights[gz0 * s + gx0];
        let h10 = tile.heights[gz0 * s + gx1];
        let h01 = tile.heights[gz1 * s + gx0];
        let h11 = tile.heights[gz1 * s + gx1];
        let h_coarse = (h00 + (h10 - h00) * tx) + ((h01 + (h11 - h01) * tx) - (h00 + (h10 - h00) * tx)) * tz;
        morph_heights.push(h_coarse - tile.heights[iz * s + ix]);
    }
    TerrainRenderArrays { shape, splat_weights, morph_heights }
}
