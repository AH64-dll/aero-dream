//! Convex piece fracture via Voronoi half-space clipping or precomputed chunk layouts.

use crate::body::BodyDesc;
use crate::hull::ConvexHull;
use crate::shape::Shape;
use crate::types::{BodyId, Material};
use crate::world::World;
use aero_math::{Quat, Rng, Vec3};

/// One fractured shard produced in parent-local coordinates.
#[derive(Clone, Debug)]
pub struct FractureChunk {
    /// Recentered convex hull around `offset`.
    pub hull: ConvexHull,
    /// Offset of the shard's centroid relative to the original body origin.
    pub offset: Vec3,
    pub mass_ratio: f32,
}

/// Computes Voronoi cell chunks by clipping `hull` against bisector planes between `seeds`.
pub fn fracture_voronoi(hull: &ConvexHull, seeds: &[Vec3]) -> Vec<FractureChunk> {
    if seeds.len() < 2 {
        return vec![FractureChunk { hull: hull.clone(), offset: Vec3::ZERO, mass_ratio: 1.0 }];
    }
    let parent_vol = hull.mass_props(1.0).mass.max(1e-6);
    let mut chunks = Vec::with_capacity(seeds.len());
    for (i, &si) in seeds.iter().enumerate() {
        let mut cell = hull.clone();
        let mut alive = true;
        for (j, &sj) in seeds.iter().enumerate() {
            if i == j { continue; }
            let n = sj - si;
            if n.length_squared() < 1e-8 { continue; }
            let mid = (si + sj) * 0.5;
            let n_unit = n.normalize();
            let offset = n_unit.dot(mid);
            match cell.clip_half_space(n_unit, offset) {
                Some(clipped) => cell = clipped,
                None => { alive = false; break; }
            }
        }
        if !alive { continue; }
        let c = cell.center;
        let recentered_pts: Vec<Vec3> = cell.vertices.iter().map(|&v| v - c).collect();
        if let Ok(recentered) = ConvexHull::from_points(&recentered_pts) {
            let vol = recentered.mass_props(1.0).mass.max(0.0);
            if vol > 1e-6 {
                chunks.push(FractureChunk {
                    hull: recentered,
                    offset: c,
                    mass_ratio: vol / parent_vol,
                });
            }
        }
    }
    chunks
}

/// Generates deterministic Voronoi seed points inside a hull's bounding box.
pub fn random_seeds_in_hull(hull: &ConvexHull, count: usize, seed: u64) -> Vec<Vec3> {
    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(count);
    let bb = hull.local_bounds;
    for _ in 0..count.saturating_mul(16) {
        if out.len() >= count { break; }
        let p = Vec3::new(
            rng.range(bb.min.x, bb.max.x),
            rng.range(bb.min.y, bb.max.y),
            rng.range(bb.min.z, bb.max.z),
        );
        if hull.contains_local(p, 0.0) {
            out.push(p);
        }
    }
    out
}

/// Spawns `chunks` into `world` replacing `parent`, conserving linear & angular momentum.
pub fn spawn_fracture_chunks(
    world: &mut World,
    parent: BodyId,
    chunks: &[FractureChunk],
    material: Material,
    layer: u32,
    mask: u32,
) -> Vec<BodyId> {
    let (Some(pos), Some(rot), Some(vel), Some(ang), Some(total_mass)) = (
        world.position(parent),
        world.rotation(parent),
        world.linear_velocity(parent),
        world.angular_velocity(parent),
        world.mass(parent),
    ) else {
        return Vec::new();
    };
    let ratio_sum: f32 = chunks.iter().map(|c| c.mass_ratio.max(0.0)).sum();
    let norm = if ratio_sum > 1e-6 { 1.0 / ratio_sum } else { 1.0 };
    world.remove_body(parent);

    let mut spawned = Vec::with_capacity(chunks.len());
    for ch in chunks {
        let shape_id = world.add_shape(Shape::ConvexHull(ch.hull.clone().into()));
        let r_w = rot * ch.offset;
        let mut bd = BodyDesc::dynamic(shape_id, pos + r_w);
        bd.rotation = rot;
        bd.linear_velocity = vel + ang.cross(r_w);
        bd.angular_velocity = ang;
        bd.mass_override = (total_mass * ch.mass_ratio * norm).max(0.01);
        bd.material = material;
        bd.layer = layer;
        bd.mask = mask;
        if let Ok(id) = world.add_body(bd) {
            spawned.push(id);
        }
    }
    let _ = Quat::IDENTITY;
    spawned
}
