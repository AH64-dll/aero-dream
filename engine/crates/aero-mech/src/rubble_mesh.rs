//! Helpers bridging closed triangle meshes, convex hulls, and radial glass impact cuts
//! to `aero_physics::fracture_closed_mesh`.

use aero_math::Vec3;
use aero_physics::{fracture_closed_mesh, Cut, Pattern, PatternKind, Shape};
use std::sync::Arc;

/// Generates a `Pattern` directly from any closed `TriMesh` or `ConvexHull` physics shape.
/// Returns `None` for primitives handled by the analytic `Pattern::new(Cut)` cutter.
pub(crate) fn pattern_from_shape(
    shape: &Shape,
    kind: PatternKind,
    half: Vec3,
    piece_size: f32,
    seed: u32,
    impact: Option<Vec3>,
) -> Option<Arc<Pattern>> {
    let target = ((half.x * half.y * half.z * 8.0)
        / piece_size.max(0.05).powi(3))
        .round()
        .clamp(4.0, 48.0) as usize;
    match shape {
        Shape::TriMesh(tm) if tm.indices.len() >= 4 => {
            fracture_closed_mesh(&tm.vertices, &tm.indices, kind, target, seed, impact)
                .ok()
                .map(Arc::new)
        }
        Shape::ConvexHull(h) if h.polygons.len() >= 4 => {
            let mut tris = Vec::with_capacity(h.polygons.len() * 2);
            for poly in &h.polygons {
                if poly.verts.len() < 3 { continue; }
                let v0 = poly.verts[0];
                for k in 1..poly.verts.len() - 1 {
                    tris.push([v0, poly.verts[k], poly.verts[k + 1]]);
                }
            }
            if tris.len() < 4 { return None; }
            fracture_closed_mesh(&h.vertices, &tris, kind, target, seed, impact)
                .ok()
                .map(Arc::new)
        }
        _ => None,
    }
}

/// Builds a radial-crack glass pattern centered at local impact point `impact` on a box.
pub(crate) fn glass_box_impact_pattern(cut: Cut, impact: Vec3) -> Option<Arc<Pattern>> {
    let h = cut.half;
    let verts = [
        Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, -h.y, -h.z),
        Vec3::new(h.x, -h.y, h.z), Vec3::new(-h.x, -h.y, h.z),
        Vec3::new(-h.x, h.y, -h.z), Vec3::new(h.x, h.y, -h.z),
        Vec3::new(h.x, h.y, h.z), Vec3::new(-h.x, h.y, h.z),
    ];
    let tris = [
        [0, 1, 2], [0, 2, 3], [4, 6, 5], [4, 7, 6],
        [0, 5, 1], [0, 4, 5], [2, 7, 3], [2, 6, 7],
        [0, 4, 7], [0, 7, 3], [1, 6, 2], [1, 5, 6],
    ];
    let target = ((h.x * h.y * h.z * 8.0) / cut.size.max(0.05).powi(3))
        .round()
        .clamp(6.0, 40.0) as usize;
    let mut pat = fracture_closed_mesh(
        &verts, &tris, PatternKind::Glass, target, cut.seed, Some(impact),
    ).ok()?;
    pat.cut = cut;
    Some(Arc::new(pat))
}
