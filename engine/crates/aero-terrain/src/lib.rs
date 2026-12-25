//! Tiled heightfield terrain `System`: noise, erosion, brushes, 8-material splat, splines,
//! 4 km quadtree LOD, Surface Nets caves, border-safe blue-noise 16-byte scatter, edit replay.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_terrain::{NoiseLayer, TerrainTile};
//! let tile = TerrainTile::generate(0, 0, 33, 1.0, &[NoiseLayer::default()], None, &[], &Pool::new(1));
//! assert!(tile.height_at_local(5.0, 5.0).is_finite());
//! ```
pub mod brush;
pub mod caves;
pub mod edits;
pub mod erosion;
pub mod heightfield;
pub mod lod;
pub mod quadtree;
pub mod scatter;
pub mod splat;
pub mod spline_carve;
pub mod system;

pub use brush::{apply_brush, BrushKind};
pub use caves::CaveVolume;
pub use edits::{apply_edit_to_tile, decode_edits, encode_edits, parse_ground_command, GroundCmd, TerrainEdit};
pub use erosion::{hydraulic_erosion, thermal_erosion};
pub use heightfield::{
    preset_for_kind, HeightFieldExport, NavGroundExport, NoiseLayer, Stamp, Terrace, TerrainKind,
    TerrainTile, DEFAULT_TILE_SIZE,
};
pub use lod::build_lod_shape;
pub use quadtree::{build_tile_render_arrays, select_quadtree_leaves, QuadLeaf, TerrainRenderArrays, WORLD_4KM};
pub use scatter::{grass_thin_count, scatter_tile, scatter_tile_compact, PropInstance, ScatterInstance, ScatterRule};
pub use splat::{
    compute_splat_weights, default_material_rules, material_index, material_name, MaterialRule,
    MAT_DIRT, MAT_GRASS, MAT_MUD, MAT_RIVER, MAT_ROAD, MAT_ROCK, MAT_SAND, MAT_SNOW, MAX_MATERIALS,
};
pub use spline_carve::{carve_spline, PathSpec};
pub use system::{Terrain, TerrainSystem};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_more;
