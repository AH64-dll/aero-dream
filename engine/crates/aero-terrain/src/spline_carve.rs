//! River and road carving along 3D `aero_shape::Spline` paths.
use crate::heightfield::TerrainTile;
use aero_shape::Spline;

/// Carving specification for a river channel or graded road bed.
#[derive(Clone, Copy, Debug)]
pub struct PathSpec {
    pub width: f32,
    pub bank_width: f32,
    pub depth: f32,
    pub paint_layer: u8,
    pub is_river: bool,
}

/// Carves a river (lowers bed + raises wetness) or grades a road (flattens to spline Y) into `tile`.
pub fn carve_spline(tile: &mut TerrainTile, spline: &Spline, spec: &PathSpec) {
    if spline.total_length <= 1e-4 {
        return;
    }
    let hw = (spec.width * 0.5).max(0.1);
    let outer = hw + spec.bank_width.max(0.2);
    let step = (tile.cell_size * 0.5).max(0.25);
    let n_samples = ((spline.total_length / step).ceil() as usize).clamp(4, 2048);
    let mut pts = Vec::with_capacity(n_samples + 1);
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_z = f32::MAX;
    let mut max_z = f32::MIN;
    for i in 0..=n_samples {
        let p = spline.sample_at_distance(spline.total_length * (i as f32 / n_samples as f32));
        min_x = min_x.min(p.x); max_x = max_x.max(p.x);
        min_z = min_z.min(p.z); max_z = max_z.max(p.z);
        pts.push(p);
    }
    let o = tile.world_origin();
    let cs = tile.cell_size;
    let s = tile.size;
    let x0 = (((min_x - outer - o.x) / cs).floor() as isize).clamp(0, s as isize - 1) as usize;
    let x1 = (((max_x + outer - o.x) / cs).ceil() as isize).clamp(0, s as isize - 1) as usize;
    let z0 = (((min_z - outer - o.z) / cs).floor() as isize).clamp(0, s as isize - 1) as usize;
    let z1 = (((max_z + outer - o.z) / cs).ceil() as isize).clamp(0, s as isize - 1) as usize;
    let outer2 = outer * outer;

    for iz in z0..=z1 {
        let wz = o.z + iz as f32 * cs;
        for ix in x0..=x1 {
            let wx = o.x + ix as f32 * cs;
            let mut best_d2 = outer2;
            let mut best_y = 0.0f32;
            let mut hit = false;
            for p in &pts {
                let dx = wx - p.x;
                let dz = wz - p.z;
                let d2 = dx * dx + dz * dz;
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_y = p.y;
                    hit = true;
                }
            }
            if !hit {
                continue;
            }
            let d = best_d2.sqrt();
            let blend = if d <= hw {
                1.0
            } else {
                let u = 1.0 - (d - hw) / (outer - hw).max(1e-4);
                u * u * (3.0 - 2.0 * u)
            };
            let idx = iz * s + ix;
            if spec.is_river {
                tile.heights[idx] -= spec.depth.abs() * blend;
                tile.wetness[idx] = tile.wetness[idx].max(blend);
            } else {
                let target = best_y - spec.depth;
                tile.heights[idx] += (target - tile.heights[idx]) * blend;
            }
            let pl = spec.paint_layer.min(7);
            if blend > tile.paint_amount[idx] * 0.8 {
                tile.paint_layer[idx] = pl;
                tile.paint_amount[idx] = tile.paint_amount[idx].max(blend);
            }
        }
    }
}
