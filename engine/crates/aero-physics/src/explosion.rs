//! Radial explosions with distance falloff, optional occlusion raycasts, and torque impulses.

use crate::types::{BodyId, BodyKind, QueryFilter};
use crate::world::World;
use aero_math::{Aabb, Ray, Vec3};

/// Attenuation curve for radial blast impulses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExplosionFalloff {
    Linear,
    InverseSquare,
}

/// Parameters describing an instantaneous radial explosion.
#[derive(Clone, Copy, Debug)]
pub struct ExplosionDesc {
    pub center: Vec3,
    pub radius: f32,
    pub impulse: f32,
    /// Optional upward lift bias encouraging dramatic debris arcs.
    pub upward_bias: f32,
    pub falloff: ExplosionFalloff,
    pub check_occlusion: bool,
    pub filter: QueryFilter,
}

/// Applies radial impulses to all affected dynamic bodies and returns how many were hit.
pub fn apply_explosion(world: &mut World, desc: &ExplosionDesc) -> usize {
    if !desc.center.is_finite() || !desc.radius.is_finite() || desc.radius <= 0.0 {
        return 0;
    }
    let bb = Aabb::around(desc.center, Vec3::splat(desc.radius));
    let mut hits: Vec<BodyId> = Vec::new();
    world.overlap_aabb(&bb, &desc.filter, &mut hits);
    let mut affected = 0usize;
    for bid in hits {
        let i = bid.index as usize;
        if world.bodies.kind[i] != BodyKind::Dynamic as u8 { continue; }
        let bp = world.bodies.pos(i);
        let delta = bp - desc.center;
        let dist = delta.length();
        if dist > desc.radius { continue; }
        let dir = if dist > 1e-4 { delta / dist } else { Vec3::Y };
        if desc.check_occlusion && dist > 0.05 {
            let mut occ_filter = desc.filter;
            occ_filter.ignore_body = bid;
            let ray = Ray { origin: desc.center, direction: dir };
            if let Some(hit) = world.raycast(&ray, dist - 0.02, &occ_filter) {
                if world.bodies.kind[hit.body.index as usize] == BodyKind::Static as u8 {
                    continue;
                }
            }
        }
        let atten = match desc.falloff {
            ExplosionFalloff::Linear => (1.0 - dist / desc.radius).clamp(0.0, 1.0),
            ExplosionFalloff::InverseSquare => {
                let d_norm = (dist / desc.radius.max(1e-3)).max(0.15);
                ((1.0 / (d_norm * d_norm)) * 0.0225).clamp(0.0, 1.0)
            }
        };
        let push_dir = (dir + Vec3::new(0.0, desc.upward_bias, 0.0)).normalize_or(Vec3::Y);
        let hit_pt = bp - dir * 0.2;
        world.apply_impulse_at(bid, push_dir * (desc.impulse * atten), hit_pt);
        affected += 1;
    }
    affected
}
