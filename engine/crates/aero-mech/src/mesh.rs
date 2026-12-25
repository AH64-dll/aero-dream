//! Trait supplying mesh bounds and triangles for `Body.shape` 0, 5, and 6.

use aero_math::{Aabb, Vec3};

/// Borrowed local-space geometry returned by a `MeshSource`.
#[derive(Clone, Copy, Debug)]
pub struct MeshData<'a> {
    pub bounds: Aabb,
    pub vertices: &'a [Vec3],
    pub indices: &'a [[u32; 3]],
    /// Its box says nothing about it, as with land: `Body.shape` 0 takes its triangles, or its hull if it moves.
    pub is_exact: bool,
}

/// Supplies local bounds and triangles for a model asset's name.
pub trait MeshSource {
    /// Returns geometry for `name`, or `None` to fall back to a unit box.
    fn mesh(&mut self, name: &str) -> Option<MeshData<'_>>;
}

/// Default empty source returning `None` for every model name.
pub struct NoMeshes;

impl MeshSource for NoMeshes {
    fn mesh(&mut self, _name: &str) -> Option<MeshData<'_>> {
        None
    }
}
