//! Tiled heightfield terrain: noise, erosion, brushes, 8-material splat, splines, crack-free LOD, scatter.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_terrain::{NoiseLayer, TerrainTile};
//! let tile = TerrainTile::generate(0, 0, 33, 1.0, &[NoiseLayer::default()], None, &[], &Pool::new(1));
//! assert!(tile.height_at_local(5.0, 5.0).is_finite());
//! ```
pub mod brush;
pub mod erosion;
pub mod heightfield;
pub mod lod;
pub mod scatter;
pub mod splat;
pub mod spline_carve;

pub use brush::{apply_brush, BrushKind};
pub use erosion::{hydraulic_erosion, thermal_erosion};
pub use heightfield::{
    HeightFieldExport, NoiseLayer, Stamp, Terrace, TerrainTile, DEFAULT_TILE_SIZE,
};
pub use lod::build_lod_shape;
pub use scatter::{scatter_tile, ScatterInstance, ScatterRule};
pub use splat::{compute_splat_weights, MaterialRule, MAX_MATERIALS};
pub use spline_carve::{carve_spline, PathSpec};

#[cfg(test)]
mod tests;
