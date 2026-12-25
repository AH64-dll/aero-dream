//! Crack-free tile LOD meshing producing `aero_render::Shape` geometry.
use crate::heightfield::TerrainTile;
use aero_math::{Vec2, Vec3};
use aero_render::Shape;

/// Builds a triangle mesh for `tile` at level-of-detail `lod` (`step = 1 << lod`).
///
/// Neighbor edges can specify coarser neighbor steps `[north(-Z), east(+X), south(+Z), west(-X)]`
/// so boundary vertices match adjacent lower-LOD tiles exactly with zero T-junction cracks.
/// An optional `skirt_depth > 0.0` adds downward vertical skirts along all four borders.
pub fn build_lod_shape(
    tile: &TerrainTile,
    lod: usize,
    neighbor_lods: [usize; 4],
    skirt_depth: f32,
) -> Shape {
    let s = tile.size;
    let max_step = (s - 1).max(1);
    let step = (1usize << lod.min(6)).min(max_step);
    let cells = (s - 1) / step;
    if cells == 0 {
        return Shape::default();
    }
    let o = tile.world_origin();
    let cs = tile.cell_size;
    let uv_scale = 1.0 / 8.0; // 1 tile repeat every 8 metres

    // Quantize boundary vertex positions onto any coarser adjacent LOD edge to eliminate cracks.
    let edge_step = |side: usize| -> usize { (1usize << neighbor_lods[side].min(6)).max(step).min(max_step) };
    let (sn, se, ss, sw) = (edge_step(0), edge_step(1), edge_step(2), edge_step(3));

    let side_len = cells + 1;
    let mut positions = Vec::with_capacity(side_len * side_len + side_len * 4);
    let mut normals = Vec::with_capacity(positions.capacity());
    let mut uvs = Vec::with_capacity(positions.capacity());
    let mut triangles = Vec::with_capacity(cells * cells * 2 + cells * 8);

    let sample_edge_h = |gx: usize, gz: usize, estep: usize, horizontal: bool| -> f32 {
        if estep <= step {
            return tile.heights[gz * s + gx];
        }
        if horizontal {
            let g0 = (gx / estep) * estep;
            let g1 = (g0 + estep).min(s - 1);
            let t = if g1 == g0 { 0.0 } else { (gx - g0) as f32 / (g1 - g0) as f32 };
            let h0 = tile.heights[gz * s + g0];
            let h1 = tile.heights[gz * s + g1];
            h0 + (h1 - h0) * t
        } else {
            let g0 = (gz / estep) * estep;
            let g1 = (g0 + estep).min(s - 1);
            let t = if g1 == g0 { 0.0 } else { (gz - g0) as f32 / (g1 - g0) as f32 };
            let h0 = tile.heights[g0 * s + gx];
            let h1 = tile.heights[g1 * s + gx];
            h0 + (h1 - h0) * t
        }
    };

    for j in 0..side_len {
        let gz = (j * step).min(s - 1);
        for i in 0..side_len {
            let gx = (i * step).min(s - 1);
            let h = if j == 0 && sn > step {
                sample_edge_h(gx, gz, sn, true)
            } else if j == cells && ss > step {
                sample_edge_h(gx, gz, ss, true)
            } else if i == cells && se > step {
                sample_edge_h(gx, gz, se, false)
            } else if i == 0 && sw > step {
                sample_edge_h(gx, gz, sw, false)
            } else {
                tile.heights[gz * s + gx]
            };
            let lx = gx as f32 * cs;
            let lz = gz as f32 * cs;
            let gx0 = gx.saturating_sub(1);
            let gx1 = (gx + 1).min(s - 1);
            let gz0 = gz.saturating_sub(1);
            let gz1 = (gz + 1).min(s - 1);
            let hl = tile.heights[gz * s + gx0];
            let hr = tile.heights[gz * s + gx1];
            let hd = tile.heights[gz0 * s + gx];
            let hu = tile.heights[gz1 * s + gx];
            let n = Vec3::new(
                (hl - hr) / ((gx1 - gx0).max(1) as f32 * cs),
                1.0,
                (hd - hu) / ((gz1 - gz0).max(1) as f32 * cs),
            )
            .normalize_or(Vec3::Y);
            positions.push(Vec3::new(o.x + lx, h, o.z + lz));
            normals.push(n);
            uvs.push(Vec2::new((o.x + lx) * uv_scale, (o.z + lz) * uv_scale));
        }
    }

    for j in 0..cells {
        for i in 0..cells {
            let a = (j * side_len + i) as u32;
            let b = a + 1;
            let c = a + side_len as u32 + 1;
            let d = a + side_len as u32;
            // Counter-clockwise from +Y: (a, d, b) and (b, d, c).
            triangles.push([a, d, b]);
            triangles.push([b, d, c]);
        }
    }

    if skirt_depth > 0.0 {
        let mut add_skirt = |edge_indices: Vec<u32>, nrm: Vec3| {
            let base = positions.len() as u32;
            for &ei in &edge_indices {
                let p = positions[ei as usize];
                positions.push(Vec3::new(p.x, p.y - skirt_depth, p.z));
                normals.push(nrm);
                uvs.push(uvs[ei as usize]);
            }
            for k in 0..edge_indices.len() - 1 {
                let t0 = edge_indices[k];
                let t1 = edge_indices[k + 1];
                let b0 = base + k as u32;
                let b1 = base + k as u32 + 1;
                triangles.push([t0, t1, b0]);
                triangles.push([t1, b1, b0]);
            }
        };
        add_skirt((0..side_len).map(|i| i as u32).collect(), -Vec3::Z);
        add_skirt((0..side_len).map(|j| (j * side_len + cells) as u32).collect(), Vec3::X);
        add_skirt((0..side_len).rev().map(|i| (cells * side_len + i) as u32).collect(), Vec3::Z);
        add_skirt((0..side_len).rev().map(|j| (j * side_len) as u32).collect(), -Vec3::X);
    }

    Shape { positions, normals, uvs, triangles, ..Shape::default() }
}
