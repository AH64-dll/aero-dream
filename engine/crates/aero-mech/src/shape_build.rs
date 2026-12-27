//! Shape construction and caching for `Body` components (including `MeshSource` shapes).

use crate::schema_map::norm_vec3_words;
use crate::{Mechanics, ShapeKey};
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
            0 => {
                // Model bounds if valid, else a unit box.
                if let Some(md) = mesh_opt {
                    let b = md.bounds;
                    let valid = b.min.is_finite()
                        && b.max.is_finite()
                        && b.max.x >= b.min.x
                        && b.max.y >= b.min.y
                        && b.max.z >= b.min.z;
                    if valid {
                        let own = b.half() * sc;
                        let h = own.max(Vec3::splat(0.01));
                        // What is as thin as paper has its thickness below, so that nothing hovers over it.
                        let middle = b.center() * sc - Vec3::Y * if own.y < 0.01 { h.y - own.y } else { 0.0 };
                        box_at(h, middle, is_dynamic).unwrap_or(Shape::Box { half: unit_half })
                    } else {
                        Shape::Box { half: unit_half }
                    }
                } else {
                    Shape::Box { half: unit_half }
                }
            }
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
