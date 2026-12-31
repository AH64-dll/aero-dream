//! Helpers bridging closed triangle meshes, convex hulls, and radial glass impact cuts
//! to `aero_physics::fracture_closed_mesh`.

use aero_math::Vec3;
use aero_physics::{fracture_closed_mesh, Cut, Pattern, PatternKind, Shape};
use std::sync::Arc;

/// The outside of something breakable that isn't a box. A saved game keeps it, because its pattern comes from it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Solid {
    pub vertices: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

impl Solid {
    /// None for a box and all else that `Pattern::new` cuts.
    pub fn of(shape: &Shape) -> Option<Solid> {
        match shape {
            Shape::TriMesh(m) if m.indices.len() >= 4 => Some(Solid { vertices: m.vertices.clone(), triangles: m.indices.clone() }),
            Shape::ConvexHull(h) if h.polygons.len() >= 4 => {
                let mut triangles = Vec::with_capacity(h.polygons.len() * 2);
                for poly in h.polygons.iter().filter(|p| p.verts.len() >= 3) {
                    triangles.extend((1..poly.verts.len() - 1).map(|k| [poly.verts[0], poly.verts[k], poly.verts[k + 1]]));
                }
                (triangles.len() >= 4).then(|| Solid { vertices: h.vertices.clone(), triangles })
            }
            _ => None,
        }
    }

    /// The same for the same `cut`, always. Says why if it can't be cut, for example because it isn't closed.
    pub fn pattern(&self, cut: Cut) -> Result<Arc<Pattern>, String> {
        let h = cut.half;
        let pieces = (h.x * h.y * h.z * 8.0 / cut.size.max(0.05).powi(3)).round().clamp(4.0, 48.0) as usize;
        let mut pattern = fracture_closed_mesh(&self.vertices, &self.triangles, cut.kind, pieces, cut.seed, None).map_err(|e| e.to_string())?;
        // What was asked for, so that one can see later whether anything else is asked for.
        pattern.cut = cut;
        Ok(Arc::new(pattern))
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
