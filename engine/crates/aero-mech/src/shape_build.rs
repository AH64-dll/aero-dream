//! Shape construction and caching for `Body` components (including `MeshSource` shapes).

use crate::schema_map::norm_vec3_words;
use crate::{MeshData, Mechanics, ShapeKey};
use aero_math::{Aabb, Quat, Vec3};
use aero_physics::{trimesh::TriMesh, CompoundChild, ConvexHull, PhysicsError, Shape, ShapeId};
use aero_world::{Text, World};

/// All that decides the shape of a body, besides the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fit {
    pub kind: u32,
    pub is_dynamic: bool,
    half: [u32; 3],
    scale: [u32; 3],
}

impl Fit {
    pub fn new(kind: u32, is_dynamic: bool, half: Vec3, scale: Vec3) -> Fit {
        let sx = if scale.x.is_finite() { scale.x.abs().clamp(1e-4, 1.0e4) } else { 1.0 };
        let sy = if scale.y.is_finite() { scale.y.abs().clamp(1e-4, 1.0e4) } else { 1.0 };
        let sz = if scale.z.is_finite() { scale.z.abs().clamp(1e-4, 1.0e4) } else { 1.0 };
        let sc = Vec3::new(sx, sy, sz);
        let half = Vec3::new(
            if half.x.is_finite() { half.x.clamp(0.0, 1.0e4) } else { 0.0 },
            if half.y.is_finite() { half.y.clamp(0.0, 1.0e4) } else { 0.0 },
            if half.z.is_finite() { half.z.clamp(0.0, 1.0e4) } else { 0.0 },
        );
        // Only shapes that follow the model's triangles can be the wrong way round.
        let follows = kind >= 5 || kind <= 1 && half.min_element() <= 0.0;
        let way = |v: f32| if follows && v < 0.0 { -1.0 } else { 1.0 };
        let sc = sc * Vec3::new(way(scale.x), way(scale.y), way(scale.z));
        Fit { kind, is_dynamic, half: norm_vec3_words(half), scale: norm_vec3_words(sc) }
    }

    /// Whether the model has a say in it.
    pub fn needs_model(&self) -> bool {
        let asks = match self.kind {
            2 => 1,
            3 | 4 => 2,
            _ => 3,
        };
        self.kind >= 5 || self.half[..asks].contains(&0)
    }

    /// This takes long for large models, so whoever knows early what will be needed can call it on another thread.
    pub fn make(&self, mesh_opt: Option<MeshData>) -> Shape {
        let of = |words: [u32; 3]| Vec3::new(f32::from_bits(words[0]), f32::from_bits(words[1]), f32::from_bits(words[2]));
        let (half, sc, is_dynamic) = (of(self.half), of(self.scale), self.is_dynamic);
        if sc.min_element() < 0.0 {
            let same = Fit { scale: norm_vec3_words(sc.abs()), ..*self };
            let Some(mesh) = mesh_opt else { return same.make(None) };
            let (vertices, indices, bounds) = mirrored(&mesh, sc);
            return same.make(Some(MeshData { bounds, vertices: &vertices, indices: &indices }));
        }
        // Without a model it counts as one metre large.
        let own = mesh_opt.as_ref().map(|m| m.bounds).filter(|b| b.min.is_finite() && b.max.is_finite() && (b.max - b.min).min_element() >= 0.0);
        let unit_half = own.map_or(Vec3::splat(0.5), |b| b.half()) * sc;
        let (sx, sy, sz) = (unit_half.x, unit_half.y, unit_half.z);
        match self.kind {
            // Someone who writes sizes down wants them.
            0 if half.x > 0.0 && half.y > 0.0 && half.z > 0.0 => {
                Shape::cuboid(half.max(Vec3::splat(0.01))).unwrap_or(Shape::Box { half: unit_half })
            }
            0 => mesh_opt.and_then(|m| fitting(&m, sc, is_dynamic)).unwrap_or(Shape::Box { half: unit_half }),
            1 if half.min_element() > 0.0 => Shape::cuboid(half.max(Vec3::splat(0.01))).unwrap_or(Shape::Box { half: unit_half }),
            1 => {
                let middle = own.map_or(Vec3::ZERO, |b| b.center() * sc);
                box_at(unit_half.max(Vec3::splat(0.01)), middle, is_dynamic).unwrap_or(Shape::Box { half: unit_half })
            }
            2 => {
                let r = if half.x > 0.0 { half.x } else { sx.max(sy).max(sz) }.max(0.01);
                Shape::Sphere { radius: r }
            }
            3 => {
                let r = if half.x > 0.0 { half.x } else { sx.max(sz) }.max(0.01);
                // Its round ends are within the model's height too.
                let hh = if half.y > 0.0 { half.y } else if own.is_some() { sy - r } else { sy }.max(0.0);
                Shape::Capsule { half_height: hh, radius: r }
            }
            4 => {
                let r = if half.x > 0.0 { half.x } else { sx.max(sz) }.max(0.01);
                let hh = if half.y > 0.0 { half.y } else { sy }.max(0.01);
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
        }
    }
}

impl Mechanics {
    /// Models whose files have changed: whatever has a body of one gets a new one in the next tick.
    pub fn forget_models(&mut self, world: &World, changed: &dyn Fn(&str) -> bool) {
        let mut texts: Vec<u32> = self.shape_cache.keys().map(|k| k.model_text).filter(|t| *t != 0).collect();
        texts.dedup();
        texts.retain(|t| changed(world.texts.get(Text(*t))));
        if texts.is_empty() {
            return;
        }
        self.shape_cache.retain(|k, _| !texts.contains(&k.model_text));
        for slot in self.body_slots.iter_mut().filter(|s| s.active && texts.contains(&s.last_model_text)) {
            slot.last_model_text = u32::MAX;
        }
        self.has_synced = false;
    }

    pub(crate) fn get_or_build_shape(
        &mut self,
        world: &World,
        shape_kind: u32,
        model_text: u32,
        is_dynamic: bool,
        half: Vec3,
        scale: Vec3,
    ) -> ShapeId {
        let fit = Fit::new(shape_kind, is_dynamic, half, scale);
        let key = ShapeKey { shape_kind, model_text, is_dynamic, half_bits: fit.half, scale_bits: fit.scale };
        if let Some(&sid) = self.shape_cache.get(&key) {
            return sid;
        }
        let name = if model_text != 0 { world.texts.get(Text(model_text)) } else { "" };
        // A box that says how large it is needs no model, which may not even be loaded yet.
        let source = self.meshes.as_mut().filter(|_| !name.is_empty() && fit.needs_model());
        let shape = match source {
            Some(source) => match source.ready(name, &fit) {
                Some(shape) => shape,
                None => fit.make(source.mesh(name)),
            },
            None => fit.make(None),
        };
        let sid = self.phys.add_shape(shape);
        self.shape_cache.insert(key, sid);
        sid
    }
}

/// The model on the other side of each mirror that a scale below zero stands for, with its faces still outside.
fn mirrored(mesh: &MeshData, scale: Vec3) -> (Vec<Vec3>, Vec<[u32; 3]>, Aabb) {
    let way = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    let ways = Vec3::new(way(scale.x), way(scale.y), way(scale.z));
    let is_turned = ways.x * ways.y * ways.z < 0.0;
    let indices = mesh.indices.iter().map(|t| if is_turned { [t[0], t[2], t[1]] } else { *t }).collect();
    let (a, b) = (mesh.bounds.min * ways, mesh.bounds.max * ways);
    (mesh.vertices.iter().map(|v| *v * ways).collect(), indices, Aabb { min: a.min(b), max: a.max(b) })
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

    /// Whoever asks for a box and doesn't say how large gets one that is as large as the model, and where the model is.
    #[test]
    fn a_shape_without_a_size_takes_the_models() {
        let (min, max) = (Vec3::new(-2.0, 0.0, -0.5), Vec3::new(2.0, 3.0, 0.5));
        let vertices = [min, max, Vec3::new(2.0, 0.0, 0.5)];
        let of = |kind, half, model: bool| {
            let fit = Fit::new(kind, false, half, Vec3::ONE);
            assert_eq!(fit.needs_model(), half == Vec3::ZERO);
            fit.make(model.then_some(MeshData { bounds: Aabb { min, max }, vertices: &vertices, indices: &[[0, 1, 2]] }))
        };
        let Shape::Compound(own) = of(1, Vec3::ZERO, true) else { panic!("it stands on its origin") };
        let child = &own[0];
        assert!(matches!(child.shape, Shape::Box { half } if half == Vec3::new(2.0, 1.5, 0.5)) && child.offset == Vec3::Y * 1.5);
        assert!(matches!(of(1, Vec3::ZERO, false), Shape::Box { half } if half == Vec3::splat(0.5)), "nothing to go by");
        assert!(matches!(of(1, Vec3::splat(0.2), true), Shape::Box { half } if half == Vec3::splat(0.2)), "who says it gets it");
        assert!(matches!(of(4, Vec3::ZERO, true), Shape::Cylinder { half_height, radius } if half_height == 1.5 && radius == 2.0));
        assert!(matches!(of(3, Vec3::ZERO, true), Shape::Capsule { half_height, radius } if half_height == 0.0 && radius == 2.0));
        assert!(matches!(of(2, Vec3::ZERO, false), Shape::Sphere { radius } if radius == 0.5));
    }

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

    /// A slope that goes up to the right goes up to the left in a mirror, and still pushes away from its inside.
    #[test]
    fn a_mirrored_model_has_a_mirrored_body() {
        let vertices = [Vec3::new(-1.0, 0.0, -1.0), Vec3::new(-1.0, 0.0, 1.0), Vec3::new(1.0, 1.0, 1.0), Vec3::new(1.0, 1.0, -1.0)];
        let indices = [[0, 1, 2], [0, 2, 3]];
        let mesh = MeshData { bounds: Aabb::of(&vertices), vertices: &vertices, indices: &indices };
        let up = |scale: Vec3| {
            let Shape::TriMesh(m) = Fit::new(6, false, Vec3::ZERO, scale).make(Some(mesh)) else { panic!("no mesh") };
            m.meta[0].normal
        };
        let (plain, turned) = (up(Vec3::ONE), up(Vec3::new(-1.0, 1.0, 1.0)));
        assert!(plain.x < -0.1 && plain.y > 0.5, "{plain:?}");
        assert!((turned - Vec3::new(-plain.x, plain.y, plain.z)).length() < 1e-5, "{turned:?}");
        assert_eq!(Fit::new(1, false, Vec3::ONE, Vec3::new(-1.0, 1.0, 1.0)), Fit::new(1, false, Vec3::ONE, Vec3::ONE), "a box with a size has no other side");
    }
}
