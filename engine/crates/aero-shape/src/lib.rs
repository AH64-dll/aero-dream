//! Procedural geometry: beveled boxes, spheres, extrusions with holes, splines, subdiv, booleans, DSL.
//!
//! ```
//! use aero_math::Vec3;
//! use aero_shape::beveled_box;
//! let b = beveled_box(Vec3::ONE, 0.0, 1);
//! assert!(b.is_closed_manifold());
//! assert_eq!(b.euler_characteristic(), 2);
//! ```
pub mod boolean;
mod boolean_fast;
mod boolean_heal;
mod bvh;
pub mod dsl;
pub mod dsl_ext;
pub mod examples_60;
pub mod examples_60_more;
pub mod mesh;
pub mod primitives;
pub mod primitives_ext;
pub mod spline;
pub mod subdiv;
pub mod triangulate;

pub use boolean::{boolean_op, BoolOp};
pub use dsl::{clear_shape_cache, eval_dsl, eval_named, shape};
pub use dsl_ext::{mirror_mesh, prism, repeat_grid, repeat_line, repeat_ring, wedge, NamedShape, ShapeError, ShapePart};
pub use mesh::ShapeMesh;
pub use primitives::{
    beveled_box, capsule, cone, cylinder, extrude_polygon, icosphere, sweep_profile, torus,
    tube_along_spline,
};
pub use primitives_ext::{arch, lathe, rounded_panel, stairs};
pub use spline::{Spline, SplineFrame, SplineKind};
pub use subdiv::loop_subdivide;
pub use triangulate::{polygon_area2d, triangulate_with_holes};

/// Returns all 60 procedural example shapes with named parts and materials.
pub fn example_shapes() -> Vec<(&'static str, NamedShape)> {
    let mut all = examples_60::make_first_30();
    all.extend(examples_60_more::make_second_30());
    all
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_more;
