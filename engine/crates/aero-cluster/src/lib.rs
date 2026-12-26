//! Cluster cutting and hierarchical simplification with zero GPU dependencies.
//!
//! `Vertex`, `Cluster`, and the packed corner/triangle word arrays match
//! `shaders/render/frame.glsl` and `aero-render`'s `data.rs` byte for byte.
//!
//! Example:
//! ```
//! use aero_cluster::Shape;
//! use aero_math::{Vec2, Vec3};
//! let shape = Shape::new(
//!     vec![Vec3::ZERO, Vec3::X, Vec3::Y],
//!     vec![Vec3::Z; 3],
//!     vec![Vec2::ZERO, Vec2::X, Vec2::Y],
//!     vec![[0, 1, 2]],
//! );
//! let cut = shape.cut().unwrap();
//! assert_eq!(cut.clusters.len(), 1);
//! ```
pub mod compact;
pub mod cut;
pub mod foliage;
pub mod levels;
mod loose;
pub mod simplify;
mod simplify_math;
mod topology;
pub mod shapes;
pub mod types;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_hostile;

pub use compact::{
    fold_oct8, pack_cone8, unfold_oct8, unpack_cone8, unpack_triangle_3b, CompactBytes,
    CompactCluster, CompactCut, CompactVertex,
};
pub use types::{
    fold, unfold, Cluster, ClusterError, Cut, Result, Shape, Vertex, MOST_TRIANGLES, MOST_VERTICES,
};
