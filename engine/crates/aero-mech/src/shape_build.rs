//! Shape construction and caching for `Body` components (including `MeshSource` shapes).

use crate::schema_map::norm_vec3_words;
use crate::{Mechanics, ShapeKey};
use aero_math::Vec3;
use aero_physics::{trimesh::TriMesh, ConvexHull, Shape, ShapeId};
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
        let sx = scale.x.abs().max(1e-4);
        let sy = scale.y.abs().max(1e-4);
        let sz = scale.z.abs().max(1e-4);
        let sc = Vec3::new(sx, sy, sz);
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
            .as_ref()
            .and_then(|src| if name.is_empty() { None } else { src.mesh(name) });
        let shape = match shape_kind {
            0 => {
                // Model bounds if valid, else explicit `half`, else unit box.
                if let Some(md) = mesh_opt {
                    let b = md.bounds;
                    let valid = b.min.is_finite()
                        && b.max.is_finite()
                        && b.max.x >= b.min.x
                        && b.max.y >= b.min.y
                        && b.max.z >= b.min.z;
                    if valid {
                        let h = (b.half() * sc).max(Vec3::splat(0.01));
                        Shape::cuboid(h).unwrap_or(Shape::Box { half: unit_half })
                    } else {
                        Shape::Box { half: unit_half }
                    }
                } else if half.x > 0.0 && half.y > 0.0 && half.z > 0.0 {
                    let h = (half * sc).max(Vec3::splat(0.01));
                    Shape::cuboid(h).unwrap_or(Shape::Box { half: unit_half })
                } else {
                    Shape::Box { half: unit_half }
                }
            }
            1 => {
                let h = if half.x > 0.0 && half.y > 0.0 && half.z > 0.0 {
                    half * sc
                } else {
                    unit_half
                };
                Shape::cuboid(h.max(Vec3::splat(0.01))).unwrap_or(Shape::Box { half: unit_half })
            }
            2 => {
                let base_r = if half.x > 0.0 { half.x } else { 0.5 };
                let r = (base_r * sx.max(sy).max(sz)).max(0.01);
                Shape::Sphere { radius: r }
            }
            3 => {
                let base_r = if half.x > 0.0 { half.x } else { 0.5 };
                let base_h = if half.y > 0.0 { half.y } else { 0.5 };
                let r = (base_r * sx.max(sz)).max(0.01);
                let hh = (base_h * sy).max(0.0);
                Shape::Capsule { half_height: hh, radius: r }
            }
            4 => {
                let base_r = if half.x > 0.0 { half.x } else { 0.5 };
                let base_h = if half.y > 0.0 { half.y } else { 0.5 };
                let r = (base_r * sx.max(sz)).max(0.01);
                let hh = (base_h * sy).max(0.01);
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
                    ConvexHull::from_points(&pts).ok().map(Shape::ConvexHull)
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
                            .map(Shape::ConvexHull)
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
