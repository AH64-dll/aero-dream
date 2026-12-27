//! How dark it is inside a crown. Leaves are counted in a coarse grid, and each corner looks through that to the sky.
use crate::dsl_ext::NamedShape;
use aero_math::{exp, Vec3};

/// Cells along the longest side.
const CELLS: f32 = 22.0;
/// Pictures of leaves have holes, and leaves are seen at a slant.
const TAKES: f32 = 0.24;

/// Fills `shades` of a plant. Leaves are the parts whose name starts so. `much` is less than 1 for single trees: near the
/// eye rays find out most of it themselves.
pub(crate) fn shade(plant: &mut NamedShape, much: f32) {
    let mesh = &mut plant.mesh;
    let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for p in &mesh.positions {
        low = low.min(*p);
        high = high.max(*p);
    }
    let size = high - low;
    let cell = (size.x.max(size.y).max(size.z) / CELLS).max(0.02);
    let count = [size.x, size.y, size.z].map(|s| (s / cell) as usize + 1);
    let place = |p: Vec3| {
        let at = (p - low) / cell;
        let inside = at.x >= 0.0 && at.y >= 0.0 && at.z >= 0.0 && at.x < count[0] as f32 && at.y < count[1] as f32 && at.z < count[2] as f32;
        inside.then(|| (at.y as usize * count[2] + at.z as usize) * count[0] + at.x as usize)
    };
    // How much of the light one cell takes from a ray that crosses it.
    let mut thick = vec![0.0f32; count[0] * count[1] * count[2]];
    for part in plant.parts.iter().filter(|p| p.name.starts_with("lea")) {
        for t in mesh.indices[part.tri_start * 3..][..part.tri_count * 3].chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.positions[t[i] as usize]);
            if let Some(at) = place((a + b + c) / 3.0) {
                thick[at] += (b - a).cross(c - a).length() * 0.25 * TAKES * 2.0 / (cell * cell);
            }
        }
    }
    let ways = [
        (Vec3::new(0.0, 1.0, 0.0), 0.26), (Vec3::new(0.8, 0.6, 0.0), 0.13), (Vec3::new(-0.8, 0.6, 0.0), 0.13), (Vec3::new(0.0, 0.6, 0.8), 0.13),
        (Vec3::new(0.0, 0.6, -0.8), 0.13), (Vec3::new(0.7, -0.1, 0.7), 0.055), (Vec3::new(-0.7, -0.1, 0.7), 0.055),
        (Vec3::new(0.7, -0.1, -0.7), 0.055), (Vec3::new(-0.7, -0.1, -0.7), 0.055),
    ];
    mesh.shades = mesh
        .positions
        .iter()
        .map(|&p| {
            let open: f32 = ways.iter().map(|&(way, share)| {
                let taken: f32 = (1..10).map_while(|k| place(p + way * (cell * k as f32))).map(|at| thick[at]).sum();
                share * exp(-taken)
            }).sum();
            // Light that leaves pass on to each other gets everywhere.
            1.0 - (0.70 - 0.86 * open).max(0.0) * much
        })
        .collect();
}
