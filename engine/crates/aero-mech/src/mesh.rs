//! Trait supplying mesh bounds and triangles for `Body.shape` 0, 5, and 6.

use crate::Fit;
use aero_math::{Aabb, Vec3};
use aero_physics::Shape;

/// Borrowed local-space geometry returned by a `MeshSource`.
#[derive(Clone, Copy, Debug)]
pub struct MeshData<'a> {
    pub bounds: Aabb,
    pub vertices: &'a [Vec3],
    pub indices: &'a [[u32; 3]],
}

/// Supplies local bounds and triangles for a model asset's name.
pub trait MeshSource {
    /// Returns geometry for `name`, or `None` to fall back to a unit box.
    fn mesh(&mut self, name: &str) -> Option<MeshData<'_>>;

    /// The same shape that `Fit::make` gives for this name, if somebody has made it already.
    fn ready(&mut self, _name: &str, _fit: &Fit) -> Option<Shape> {
        None
    }
}

/// Default empty source returning `None` for every model name.
pub struct NoMeshes;

impl MeshSource for NoMeshes {
    fn mesh(&mut self, _name: &str) -> Option<MeshData<'_>> {
        None
    }
}
