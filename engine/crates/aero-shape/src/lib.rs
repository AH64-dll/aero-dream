//! Procedural geometry: beveled boxes, spheres, extrusions with holes, splines, subdiv, booleans.
//!
//! ```
//! use aero_math::Vec3;
//! use aero_shape::beveled_box;
//! let b = beveled_box(Vec3::ONE, 0.0, 1);
//! assert!(b.is_closed_manifold());
//! assert_eq!(b.euler_characteristic(), 2);
//! ```
pub mod mesh;
pub mod spline;
pub mod triangulate;

pub use mesh::ShapeMesh;
pub use spline::{Spline, SplineFrame, SplineKind};
pub use triangulate::{polygon_area2d, triangulate_with_holes};

pub fn beveled_box(_half: aero_math::Vec3, _bevel: f32, _segs: usize) -> ShapeMesh {
    ShapeMesh::new()
}
