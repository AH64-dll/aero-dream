//! Draws the world. Clusters are culled on the GPU, a visibility buffer says which triangle owns each pixel, and
//! compute shaders do the rest. `docs/ENGINE-PLAN.md` section 7 has the plan.
mod air;
mod air_plan;
mod assets;
mod bend;
mod book;
mod camera;
mod cells;
mod data;
mod draw;
mod effects;
mod flat;
mod ground;
mod kept;
mod library;
mod marks;
mod mesh;
mod picture;
mod pose;
mod probes;
mod rays;
mod scene;
mod shelf;
mod sights;
mod targets;
mod textures;
mod things;
mod water;
mod water_plan;

pub use air_plan::{AirPlan, Solid};
pub use water_plan::{WaterGridRef, WaterPlan, WaterSplash};
pub use camera::Eye;
pub use draw::Renderer;
pub use flat::Tag;
pub use ground::{GroundKey, GroundMesh, GroundPlan, GroundSquare, LAYERS, LOOKS};
pub use aero_cluster::shapes::BUILT_IN;
pub use aero_cluster::Shape;
pub use library::{Broken, Library};
pub use marks::MARKS;
pub use picture::Picture;
pub use scene::Scene;
pub use sights::{Sight, Sights};
pub use targets::Targets;

pub type Result<T> = std::result::Result<T, String>;
