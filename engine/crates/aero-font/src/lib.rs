//! Font loading (TTF/OTF/CFF/CFF2/variable), shaping (Latin + Arabic), BiDi, line break, and MSDF.
//!
//! Example:
//! ```
//! let classes = aero_font::line_breaks("Hello, world!\nNext");
//! assert_eq!(classes.last().copied(), Some(aero_font::BreakOpportunity::Mandatory));
//! ```
pub mod bidi;
pub mod builtin;
mod builtin_data;
mod cff;
mod cff_vm;
mod glyf;
pub mod gpos;
pub mod gsub;
pub mod linebreak;
pub mod msdf;
pub mod otl_common;
pub mod raster;
pub mod sfnt;
pub mod shape;
pub mod types;
mod ucd_bidi_a;
mod ucd_bidi_b;
mod ucd_join;
mod ucd_lb_a;
mod ucd_lb_b;
mod var;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_fuzz;
#[cfg(test)]
mod tests_hard;
#[cfg(test)]
mod tests_hard_b;

pub use bidi::{bidi_class, bidi_mirror, resolve_bidi, visual_runs, BidiResult, BidiRun};
pub use builtin::builtin_font_bytes;
pub use builtin_data::BUILTIN_FONT_LEN;
pub use linebreak::{line_break_class, line_breaks, wrap_lines, BreakOpportunity};
pub use msdf::{generate_msdf, msdf_median};
pub use raster::rasterize_coverage;
pub use sfnt::Font;
pub use shape::shape_text;
pub use types::{
    CoverageBitmap, FontError, GlyphMetrics, MsdfBitmap, Outline, PathCmd, Result, ShapedGlyph, Tag,
    VariationAxis,
};
