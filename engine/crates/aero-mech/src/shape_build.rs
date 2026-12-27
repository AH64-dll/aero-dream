//! Shape construction and caching for `Body` components (including `MeshSource` shapes).

use crate::schema_map::norm_vec3_words;
use crate::{MeshData, Mechanics, ShapeKey};
use aero_math::{Quat, Vec3};
use aero_physics::{trimesh::TriMesh, CompoundChild, ConvexHull, PhysicsError, Shape, ShapeId};
use aero_world::{Text, World};

impl Mechanics {
    pub(crate) fn get_or_build_shape(
        &mut self,
        world: &World,
        shape_kind: u32,
        model_text: u32,
        is_dynamic: bool,
        half: Vec3,
        scale: Vec3,
    ) -> ShapeId {
        let sx = if scale.x.is_finite() { scale.x.abs().clamp(1e-4, 1.0e4) } else { 1.0 };
        let sy = if scale.y.is_finite() { scale.y.abs().clamp(1e-4, 1.0e4) } else { 1.0 };
        let sz = if scale.z.is_finite() { scale.z.abs().clamp(1e-4, 1.0e4) } else { 1.0 };
        let sc = Vec3::new(sx, sy, sz);
        let half = Vec3::new(
            if half.x.is_finite() { half.x.clamp(0.0, 1.0e4) } else { 0.0 },
            if half.y.is_finite() { half.y.clamp(0.0, 1.0e4) } else { 0.0 },
            if half.z.is_finite() { half.z.clamp(0.0, 1.0e4) } else { 0.0 },
        );
        let key = ShapeKey {
            shape_kind,
            model_text,
            is_dynamic,
            half_bits: norm_vec3_words(half),
            scale_bits: norm_vec3_words(sc),
        };
        if let Some(&sid) = self.shape_cache.get(&key) {
            return sid;
        }
        let name = if model_text != 0 { world.texts.get(Text(model_text)) } else { "" };
        let unit_half = Vec3::splat(0.5) * sc;
        let mesh_opt = self
            .meshes
            .as_mut()
            .and_then(|src| if name.is_empty() { None } else { src.mesh(name) });
        let shape = match shape_kind {
            // Someone who writes sizes down wants them.
            0 if half.x > 0.0 && half.y > 0.0 && half.z > 0.0 => {
                Shape::cuboid(half.max(Vec3::splat(0.01))).unwrap_or(Shape::Box { half: unit_half })
            }
            0 => mesh_opt.and_then(|m| fitting(&m, sc, is_dynamic)).unwrap_or(Shape::Box { half: unit_half }),
            1 => {
                let h = if half.x > 0.0 && half.y > 0.0 && half.z > 0.0 {
                    half
                } else {
                    unit_half
                };
                Shape::cuboid(h.max(Vec3::splat(0.01))).unwrap_or(Shape::Box { half: unit_half })
            }
            2 => {
                let r = if half.x > 0.0 { half.x } else { 0.5 * sx.max(sy).max(sz) }.max(0.01);
                Shape::Sphere { radius: r }
            }
            3 => {
                let r = if half.x > 0.0 { half.x } else { 0.5 * sx.max(sz) }.max(0.01);
                let hh = if half.y > 0.0 { half.y } else { 0.5 * sy }.max(0.0);
                Shape::Capsule { half_height: hh, radius: r }
            }
            4 => {
                let r = if half.x > 0.0 { half.x } else { 0.5 * sx.max(sz) }.max(0.01);
                let hh = if half.y > 0.0 { half.y } else { 0.5 * sy }.max(0.01);
                Shape::Cylinder { half_height: hh, radius: r }
            }
            5 => {
                let built = mesh_opt.and_then(|md| {
                    let mut pts = Vec::with_capacity(md.vertices.len());
                    for &v in md.vertices {
                        if !v.is_finite() {
                            return None;
                        }
                        pts.push(v * sc);
                    }
                    ConvexHull::from_points(&pts).ok().map(|h| Shape::ConvexHull(h.into()))
                });
                built.unwrap_or(Shape::Box { half: unit_half })
            }
            6 => {
                if let Some(md) = mesh_opt {
                    let mut verts = Vec::with_capacity(md.vertices.len());
                    let mut ok = true;
                    for &v in md.vertices {
                        if !v.is_finite() {
                            ok = false;
                            break;
                        }
                        verts.push(v * sc);
                    }
                    if !ok {
                        Shape::Box { half: unit_half }
                    } else if is_dynamic {
                        ConvexHull::from_points(&verts)
                            .ok()
                            .map(|h| Shape::ConvexHull(h.into()))
                            .unwrap_or(Shape::Box { half: unit_half })
                    } else {
                        TriMesh::new(verts, md.indices.to_vec())
                            .ok()
                            .map(Shape::TriMesh)
                            .unwrap_or(Shape::Box { half: unit_half })
                    }
                } else {
                    Shape::Box { half: unit_half }
                }
            }
            _ => Shape::Box { half: unit_half },
        };
        let sid = self.phys.add_shape(shape);
        self.shape_cache.insert(key, sid);
        sid
    }
}

/// A box around `middle`. Many models stand on their origin instead of having it inside.
/// The simplest shape that is true to a model: a box for what fills its bounds, round ones for what is round, otherwise
/// every face of what stays where it is and the hull of what flies about.
fn fitting(model: &MeshData, scale: Vec3, is_dynamic: bool) -> Option<Shape> {
    let b = model.bounds;
    if !b.min.is_finite() || !b.max.is_finite() || (b.max - b.min).min_element() < 0.0 {
        return None;
    }
    let (own, center) = (b.half() * scale, b.center() * scale);
    let half = own.max(Vec3::splat(0.01));
    // What is as thin as paper has its thickness below, so that nothing hovers over it.
    let middle = center - Vec3::Y * if own.y < 0.01 { half.y - own.y } else { 0.0 };
    let filled = volume(model, scale) / (8.0 * own.x * own.y * own.z).max(1e-9);
    if own.min_element() < 0.01 || (FULL..1.1).contains(&filled) || model.vertices.iter().any(|v| !v.is_finite()) {
        return box_at(half, middle, is_dynamic).ok();
    }
    if let Some(round) = round_one(model, scale, own, center, filled) {
        return Some(round);
    }
    if !is_dynamic {
        let all = model.vertices.iter().map(|v| *v * scale).collect();
        return TriMesh::new(all, model.indices.to_vec()).ok().map(Shape::TriMesh);
    }
    let hull = ConvexHull::from_points(&outermost(model.vertices, scale)).ok()?;
    if hull.mass_props(1.0).mass > FULL * 8.0 * own.x * own.y * own.z {
        return box_at(half, middle, is_dynamic).ok();
    }
    Some(Shape::ConvexHull(hull.into()))
}

/// What fills this much of its bounds is a box, with bevels or not.
const FULL: f32 = 0.9;

fn volume(model: &MeshData, scale: Vec3) -> f32 {
    let at = |i: u32| model.vertices.get(i as usize).copied().unwrap_or(Vec3::ZERO) - model.bounds.center();
    let six: f32 = model.indices.iter().map(|t| at(t[0]).dot(at(t[1]).cross(at(t[2])))).sum();
    six.abs() / 6.0 * scale.x * scale.y * scale.z
}

/// A ball or an upright cylinder around its own middle.
fn round_one(model: &MeshData, scale: Vec3, half: Vec3, center: Vec3, filled: f32) -> Option<Shape> {
    if center.abs().max_element() > 0.002 || (half.x - half.z).abs() > half.x * 0.01 {
        return None;
    }
    let radius = half.x.max(half.z);
    let within = |far: &dyn Fn(Vec3) -> f32| model.vertices.iter().all(|v| far(*v * scale) <= radius * 1.01);
    if (0.48..0.54).contains(&filled) && (half.y - radius).abs() < radius * 0.02 && within(&|v| v.length()) {
        return Some(Shape::Sphere { radius });
    }
    if (0.74..0.8).contains(&filled) && within(&|v| Vec3::new(v.x, 0.0, v.z).length()) {
        return Some(Shape::Cylinder { half_height: half.y, radius });
    }
    None
}

/// The points that lie furthest in each of many directions: enough for a hull, and few enough for a quick one.
fn outermost(all: &[Vec3], scale: Vec3) -> Vec<Vec3> {
    const WAYS: usize = 80;
    let mut kept: Vec<Vec3> = Vec::with_capacity(WAYS);
    for k in 0..WAYS {
        // Evenly spread over a ball.
        let y = 1.0 - (k as f32 + 0.5) * 2.0 / WAYS as f32;
        let (s, c) = aero_math::sin_cos(k as f32 * 2.399_963);
        let r = (1.0 - y * y).max(0.0).sqrt();
        let way = Vec3::new(c * r, y, s * r);
        let mut best = (f32::MIN, Vec3::ZERO);
        for v in all {
            let far = (*v * scale).dot(way);
            if far > best.0 {
                best = (far, *v * scale);
            }
        }
        if !kept.contains(&best.1) {
            kept.push(best.1);
        }
    }
    kept
}

fn box_at(half: Vec3, middle: Vec3, is_dynamic: bool) -> Result<Shape, PhysicsError> {
    if middle.abs().max_element() < 0.002 {
        return Shape::cuboid(half);
    }
    if is_dynamic {
        let corners = std::array::from_fn::<Vec3, 8, _>(|i| {
            let way = |bit: usize| if i & bit != 0 { 1.0 } else { -1.0 };
            middle + Vec3::new(half.x * way(1), half.y * way(2), half.z * way(4))
        });
        return ConvexHull::from_points(&corners).map(|h| Shape::ConvexHull(h.into()));
    }
    Shape::compound(vec![CompoundChild { shape: Shape::cuboid(half)?, offset: middle, rotation: Quat::IDENTITY }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Aabb;

    /// A wedge can be walked up and a box stays the quick box.
    #[test]
    fn bodies_fit_their_models() {
        let corners: Vec<Vec3> = (0..8).map(|i| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * 2.0 - Vec3::ONE).collect();
        let sides = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let faces: Vec<[u32; 3]> = sides.iter().flat_map(|s| [[s[0], s[1], s[2]], [s[0], s[2], s[3]]]).collect();
        let bounds = Aabb { min: -Vec3::ONE, max: Vec3::ONE };
        let fit = |vertices: &[Vec3], moves| fitting(&MeshData { bounds, vertices, indices: &faces }, Vec3::ONE, moves).unwrap();
        assert!(matches!(fit(&corners, false), Shape::Box { .. }) && matches!(fit(&corners, true), Shape::Box { .. }));
        let mut wedge = corners.clone();
        for v in &mut wedge {
            v.y = if v.x > 0.0 { -1.0 } else { v.y };
        }
        assert!(matches!(fit(&wedge, false), Shape::TriMesh(_)));
        let Shape::ConvexHull(hull) = fit(&wedge, true) else { panic!("no hull") };
        assert!((hull.mass_props(1.0).mass - 4.0).abs() < 0.05);
    }
}
