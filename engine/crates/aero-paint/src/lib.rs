//! Procedural PBR material generator: zero files, deterministic across threads, BC7/BC5 ready.
//!
//! ```
//! use aero_jobs::Pool;
//! let maps = aero_paint::paint("oak planks=6 wear=0.3 | wet 0.25", 128, &Pool::new(1)).unwrap();
//! assert_eq!(maps.size, 128);
//! ```
pub mod dsl;
pub mod gen;
pub mod leaves;
mod leaf_masks;
mod masks;
mod leaves_more;
mod leaves_north;
pub mod mat;
mod mat_cloth;
mod mat_ground_arch;
mod mat_metal_soft;
mod mat_natural;
mod mat_wood_stone;
pub mod noise;

pub use dsl::{parse_recipe, Modifier, Recipe};
pub use gen::{pack_bc, paint, paint_named, paint_with_mips, MipMaps, PackedMaps, MaterialMaps};
pub use leaves::{leaf_pictures, LEAVES};
pub use masks::is_leaf;
pub use mat::{Lies, MatKind, MaterialParams, Sample, MAT_NAMES};

/// Clear human/agent-readable recipe parse or generation error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintError {
    pub message: String,
    pub hint: String,
}

impl PaintError {
    pub fn new(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self { message: message.into(), hint: hint.into() }
    }
}

impl std::fmt::Display for PaintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.hint.is_empty() {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{} (hint: {})", self.message, self.hint)
        }
    }
}

impl std::error::Error for PaintError {}

pub type Result<T> = std::result::Result<T, PaintError>;

#[cfg(test)]
mod tests;
