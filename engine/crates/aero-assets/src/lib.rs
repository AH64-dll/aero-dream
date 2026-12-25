//! Drop-in asset pipeline: non-blocking loads, content sniffing, cache, hot reload, atlases, pack.
//!
//! Example:
//! ```
//! let kind = aero_assets::detect_kind(b"{\"hello\": 1}").unwrap();
//! assert_eq!(kind, aero_assets::AssetKind::Json);
//! ```
pub mod atlas;
pub mod cache;
pub mod convert;
pub mod index;
pub mod manager;
pub mod pack;
pub mod proc_tex;
pub mod report;
pub mod sniff;
pub mod types;
#[cfg(test)]
mod tests_core;
#[cfg(test)]
mod tests_hot;
#[cfg(test)]
mod tests_runtime;

pub use atlas::{bake_font_atlas, DynamicSdfFont, PositionedGlyph, SpriteAtlas};
pub use cache::{DiskCache, CONVERTER_VERSION};
pub use index::{FolderIndex, IndexedFile};
pub use manager::Assets;
pub use pack::{build_pack, write_pack, Pack};
pub use proc_tex::{generate_proc_maps, parse_proc_spec, ProcLayer, ProcMaps, ProcPattern, ProcSpec};
pub use report::format_report;
pub use sniff::{detect_kind, explain_error};
pub use types::*;
