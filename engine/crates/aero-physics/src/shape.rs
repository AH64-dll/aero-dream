//! Unified collision shapes, support queries, mass calculation, and compounds.

use crate::heightfield::HeightField;
use crate::hull::ConvexHull;
use crate::mass::MassProps;
use crate::trimesh::TriMesh;
use crate::types::{clean_nonneg, hash_f32, hash_quat, hash_u32, hash_vec3, PhysicsError};
use aero_math::{Aabb, Affine, Quat, Vec3};
use std::sync::Arc;

/// One child shape placed inside a `Compound`.
#[derive(Clone, Debug)]
pub struct CompoundChild {
    pub shape: Shape,
    pub offset: Vec3,
    pub rotation: Quat,
}

/// All collision geometries supported by `aero-physics`.
#[derive(Clone, Debug)]
pub enum Shape {
    Sphere { radius: f32 },
    /// Capsule aligned along local Y. Total height is `2 * (half_height + radius)`.
    Capsule { half_height: f32, radius: f32 },
    Box { half: Vec3 },
    /// Cylinder aligned along local Y.
    Cylinder { half_height: f32, radius: f32 },
    /// Shared, since many pieces of the same thing use the same one.
    ConvexHull(Arc<ConvexHull>),
    /// Static-only concave mesh accelerated by a BVH.
    TriMesh(TriMesh),
    /// Static-only regular height field grid.
    HeightField(HeightField),
    Compound(Vec<CompoundChild>),
}

impl Shape {
    pub fn sphere(radius: f32) -> Result<Self, PhysicsError> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(PhysicsError::new("sphere radius must be finite and positive"));
        }
        Ok(Self::Sphere { radius })
    }

    pub fn capsule(half_height: f32, radius: f32) -> Result<Self, PhysicsError> {
        if !half_height.is_finite() || half_height < 0.0 || !radius.is_finite() || radius <= 0.0 {
            return Err(PhysicsError::new("capsule dimensions must be finite and valid"));
        }
        Ok(Self::Capsule { half_height, radius })
    }

    pub fn cuboid(half: Vec3) -> Result<Self, PhysicsError> {
        if !half.is_finite() || half.x <= 0.0 || half.y <= 0.0 || half.z <= 0.0 {
            return Err(PhysicsError::new("box half-extents must be finite and positive"));
        }
        Ok(Self::Box { half })
    }

    pub fn cylinder(half_height: f32, radius: f32) -> Result<Self, PhysicsError> {
        if !half_height.is_finite() || half_height <= 0.0 || !radius.is_finite() || radius <= 0.0 {
            return Err(PhysicsError::new("cylinder dimensions must be finite and positive"));
        }
        Ok(Self::Cylinder { half_height, radius })
    }

    pub fn compound(children: Vec<CompoundChild>) -> Result<Self, PhysicsError> {
        if children.is_empty() {
            return Err(PhysicsError::new("compound shape needs at least one child"));
        }
        Ok(Self::Compound(children))
    }

    /// True if this shape is strictly convex and usable in GJK/EPA/CCD.
    pub fn is_convex(&self) -> bool {
        matches!(
            self,
            Self::Sphere { .. }
                | Self::Capsule { .. }
                | Self::Box { .. }
                | Self::Cylinder { .. }
                | Self::ConvexHull(_)
        )
    }

    /// Axis-aligned bounding box in local coordinates.
    pub fn local_bounds(&self) -> Aabb {
        match *self {
            Self::Sphere { radius } => Aabb::around(Vec3::ZERO, Vec3::splat(radius)),
            Self::Capsule { half_height, radius } => {
                Aabb::around(Vec3::ZERO, Vec3::new(radius, half_height + radius, radius))
            }
            Self::Box { half } => Aabb::around(Vec3::ZERO, half),
            Self::Cylinder { half_height, radius } => {
                Aabb::around(Vec3::ZERO, Vec3::new(radius, half_height, radius))
            }
            Self::ConvexHull(ref h) => h.local_bounds,
            Self::TriMesh(ref m) => m.local_bounds,
            Self::HeightField(ref hf) => hf.local_bounds,
            Self::Compound(ref children) => {
                let mut bb = Aabb::EMPTY;
                for c in children {
                    let tf = Affine { position: c.offset, rotation: c.rotation, scale: Vec3::ONE };
                    bb = bb.join(c.shape.local_bounds().transform(&tf));
                }
                bb
            }
        }
    }

    /// World-space bounding box given position and orientation.
    pub fn world_bounds(&self, pos: Vec3, rot: Quat) -> Aabb {
        let tf = Affine { position: pos, rotation: rot, scale: Vec3::ONE };
        self.local_bounds().transform(&tf)
    }

    /// Analytical/integrated mass properties from material density (kg/m^3).
    pub fn mass_props(&self, density: f32) -> MassProps {
        let d = clean_nonneg(density, 1.0);
        match *self {
            Self::Sphere { radius } => MassProps::sphere(radius, d),
            Self::Capsule { half_height, radius } => MassProps::capsule(half_height, radius, d),
            Self::Box { half } => MassProps::box_shape(half, d),
            Self::Cylinder { half_height, radius } => MassProps::cylinder(half_height, radius, d),
            Self::ConvexHull(ref h) => h.mass_props(d),
            Self::TriMesh(_) | Self::HeightField(_) => MassProps::ZERO,
            Self::Compound(ref children) => {
                let mut list = Vec::with_capacity(children.len());
                for c in children {
                    let tf = Affine { position: c.offset, rotation: c.rotation, scale: Vec3::ONE };
                    list.push((c.shape.mass_props(d), tf));
                }
                MassProps::combine(&list)
            }
        }
    }

    /// Furthest point on a convex shape along local direction `dir`.
    #[inline]
    pub fn support_local(&self, dir: Vec3) -> Vec3 {
        let len2 = dir.length_squared();
        let d = if len2 > 1e-20 { dir / len2.sqrt() } else { Vec3::Y };
        match *self {
            Self::Sphere { radius } => d * radius,
            Self::Capsule { half_height, radius } => {
                let y = if d.y >= 0.0 { half_height } else { -half_height };
                Vec3::new(0.0, y, 0.0) + d * radius
            }
            Self::Box { half } => Vec3::new(
                if d.x >= 0.0 { half.x } else { -half.x },
                if d.y >= 0.0 { half.y } else { -half.y },
                if d.z >= 0.0 { half.z } else { -half.z },
            ),
            Self::Cylinder { half_height, radius } => {
                let y = if d.y >= 0.0 { half_height } else { -half_height };
                let r_len = (d.x * d.x + d.z * d.z).sqrt();
                if r_len > 1e-10 {
                    Vec3::new(d.x / r_len * radius, y, d.z / r_len * radius)
                } else {
                    Vec3::new(0.0, y, 0.0)
                }
            }
            Self::ConvexHull(ref h) => h.support(d).0,
            _ => Vec3::ZERO,
        }
    }

    /// Furthest point on a convex shape placed at `(pos, rot)` along world `dir`.
    #[inline]
    pub fn support_world(&self, pos: Vec3, rot: Quat, dir: Vec3) -> Vec3 {
        let local_d = rot.conjugate() * dir;
        pos + rot * self.support_local(local_d)
    }

    /// Largest radial extent of the shape about its origin (used for CCD margins).
    pub fn bounding_radius(&self) -> f32 {
        match *self {
            Self::Sphere { radius } => radius,
            Self::Capsule { half_height, radius } => half_height + radius,
            Self::Box { half } => half.length(),
            Self::Cylinder { half_height, radius } => {
                (half_height * half_height + radius * radius).sqrt()
            }
            Self::ConvexHull(ref h) => {
                let mut r2 = 0.0f32;
                for &v in &h.vertices {
                    let l2 = v.length_squared();
                    if l2 > r2 { r2 = l2; }
                }
                r2.sqrt()
            }
            _ => {
                let bb = self.local_bounds();
                bb.half().length()
            }
        }
    }

    /// Inner radius of a sphere guaranteed to fit inside this convex shape.
    pub fn inner_radius(&self) -> f32 {
        match *self {
            Self::Sphere { radius } => radius,
            Self::Capsule { radius, .. } => radius,
            Self::Box { half } => {
                let m = if half.x < half.y { half.x } else { half.y };
                if m < half.z { m } else { half.z }
            }
            Self::Cylinder { half_height, radius } => {
                if half_height < radius { half_height } else { radius }
            }
            Self::ConvexHull(ref h) => {
                let mut best = f32::MAX;
                for i in 0..h.normals.len() {
                    let d = h.offsets[i] - h.normals[i].dot(h.center);
                    if d < best { best = d; }
                }
                best.max(0.0)
            }
            _ => 0.0,
        }
    }

    pub fn hash_into(&self, state: &mut u64) {
        match *self {
            Self::Sphere { radius } => { hash_u32(state, 1); hash_f32(state, radius); }
            Self::Capsule { half_height, radius } => {
                hash_u32(state, 2); hash_f32(state, half_height); hash_f32(state, radius);
            }
            Self::Box { half } => { hash_u32(state, 3); hash_vec3(state, half); }
            Self::Cylinder { half_height, radius } => {
                hash_u32(state, 4); hash_f32(state, half_height); hash_f32(state, radius);
            }
            Self::ConvexHull(ref h) => { hash_u32(state, 5); h.hash_into(state); }
            Self::TriMesh(ref m) => { hash_u32(state, 6); m.hash_into(state); }
            Self::HeightField(ref hf) => { hash_u32(state, 7); hf.hash_into(state); }
            Self::Compound(ref children) => {
                hash_u32(state, 8);
                hash_u32(state, children.len() as u32);
                for c in children {
                    hash_vec3(state, c.offset);
                    hash_quat(state, c.rotation);
                    c.shape.hash_into(state);
                }
            }
        }
    }
}
