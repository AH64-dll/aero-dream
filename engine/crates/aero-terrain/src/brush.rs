//! Interactive editing brushes (`Raise`, `Flatten`, `Smooth`, `Paint`) over a `TerrainTile`.
use crate::heightfield::TerrainTile;
use aero_math::{Vec2, Vec3};

/// Editing operation applied smoothly within a circular brush footprint.
#[derive(Clone, Copy, Debug)]
pub enum BrushKind {
    Raise(f32),
    Flatten(f32),
    Slope(Vec3, Vec3),
    Smooth,
    Paint(u8),
}

/// Applies `kind` centered at `world_center` with radius `radius` (metres) and `strength` (`0..=1`).
pub fn apply_brush(
    tile: &mut TerrainTile,
    world_center: Vec2,
    radius: f32,
    strength: f32,
    kind: BrushKind,
) {
    let r = radius.max(0.05);
    let st = strength.clamp(0.0, 1.0);
    if st <= 0.0 {
        return;
    }
    let o = tile.world_origin();
    let cs = tile.cell_size;
    let s = tile.size;
    let lx = world_center.x - o.x;
    let lz = world_center.y - o.z;
    let min_x = (((lx - r) / cs).floor() as isize).clamp(0, s as isize - 1) as usize;
    let max_x = (((lx + r) / cs).ceil() as isize).clamp(0, s as isize - 1) as usize;
    let min_z = (((lz - r) / cs).floor() as isize).clamp(0, s as isize - 1) as usize;
    let max_z = (((lz + r) / cs).ceil() as isize).clamp(0, s as isize - 1) as usize;
    let snap = if matches!(kind, BrushKind::Smooth) {
        tile.heights.clone()
    } else {
        Vec::new()
    };

    for iz in min_z..=max_z {
        for ix in min_x..=max_x {
            let px = ix as f32 * cs;
            let pz = iz as f32 * cs;
            let d = ((px - lx) * (px - lx) + (pz - lz) * (pz - lz)).sqrt();
            if d >= r {
                continue;
            }
            let u = 1.0 - d / r;
            // Paint and flat places are whole in most of the circle, and hills are round.
            let u = if matches!(kind, BrushKind::Paint(_) | BrushKind::Flatten(_) | BrushKind::Slope(..)) { (u / 0.4).min(1.0) } else { u };
            let fall = u * u * (3.0 - 2.0 * u) * st;
            let idx = iz * s + ix;
            match kind {
                BrushKind::Raise(amount) => tile.heights[idx] += amount * fall,
                BrushKind::Flatten(target) => {
                    tile.heights[idx] += (target - tile.heights[idx]) * fall;
                }
                BrushKind::Slope(from, to) => {
                    let (along, here) = (Vec2::new(to.x - from.x, to.z - from.z), Vec2::new(px + o.x - from.x, pz + o.z - from.z));
                    let part = (here.dot(along) / along.dot(along).max(1e-6)).clamp(0.0, 1.0);
                    let target = from.y + (to.y - from.y) * part;
                    tile.heights[idx] += (target - tile.heights[idx]) * fall;
                }
                BrushKind::Smooth => {
                    let mut sum = 0.0f32;
                    let mut cnt = 0.0f32;
                    for dz in -1isize..=1 {
                        for dx in -1isize..=1 {
                            let nx = ix as isize + dx;
                            let nz = iz as isize + dz;
                            if nx >= 0 && nz >= 0 && nx < s as isize && nz < s as isize {
                                sum += snap[nz as usize * s + nx as usize];
                                cnt += 1.0;
                            }
                        }
                    }
                    let avg = sum / cnt.max(1.0);
                    tile.heights[idx] += (avg - tile.heights[idx]) * fall;
                }
                BrushKind::Paint(layer) => {
                    tile.paint_layer[idx] = layer.min(7);
                    tile.paint_amount[idx] = (tile.paint_amount[idx] + fall).clamp(0.0, 1.0);
                }
            }
        }
    }
}
