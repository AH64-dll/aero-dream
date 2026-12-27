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
pub mod look;
pub mod mesh;
pub mod people;
pub mod plants;
mod plants_extra;
mod plants_north;
mod plants_shade;
mod plants_words;
pub mod primitives;
pub mod primitives_ext;
mod ready_words;
pub mod spline;
pub mod subdiv;
pub mod triangulate;

pub use boolean::{boolean_op, BoolOp};
pub use dsl::{clear_shape_cache, eval_dsl, eval_named, is_shape, shape};
pub use dsl_ext::{mirror_mesh, prism, repeat_grid, repeat_line, repeat_ring, wedge, NamedShape, ShapeError, ShapePart};
pub use look::{look, picture, Look, Picture, LOOKS};
pub use plants_words::PLANTS;
pub use mesh::ShapeMesh;
pub use plants::{plant_by_name, plant_shape};
pub use primitives::{
    beveled_box, capsule, cone, cylinder, extrude_polygon, icosphere, sweep_profile, torus,
    tube_along_spline,
};
pub use primitives_ext::{arch, ladder, lathe, rounded_panel, rungs, stairs};
pub use spline::{Spline, SplineFrame, SplineKind};
pub use subdiv::loop_subdivide;
pub use triangulate::{polygon_area2d, triangulate_with_holes};

fn ready() -> impl Iterator<Item = &'static (&'static str, fn() -> NamedShape)> {
    examples_60::FIRST.iter().chain(&examples_60_more::SECOND).chain(&ready_words::THIRD)
}

/// The names of things that are ready to use, such as `chair`, `tree` and `lantern`.
pub fn names() -> impl Iterator<Item = &'static str> {
    ready().map(|(name, _)| *name)
}

/// Makes one of them.
pub fn ready_made(name: &str) -> Option<NamedShape> {
    plants::plant_by_name(name)
        .or_else(|| ready().find(|(n, _)| *n == name).map(|(_, make)| make()))
        .or_else(|| {
            // `oak` and `oak height 9` need no `plant` before them.
            let first = name.split(' ').next()?;
            let is_plant = plants_words::PLANTS.iter().any(|p| p.0 == first);
            if is_plant { eval_named(&format!("plant {name}")).ok() } else { None }
        })
}

/// All of them, with named parts and materials.
pub fn example_shapes() -> Vec<(&'static str, NamedShape)> {
    ready().map(|(name, make)| (*name, make())).collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_more;
