//! Draws the world. Clusters are culled on the GPU, a visibility buffer says which triangle owns each pixel, and
//! compute shaders do the rest. `docs/ENGINE-PLAN.md` section 7 has the plan.
mod assets;
mod book;
mod camera;
mod cells;
mod data;
mod draw;
mod effects;
mod flat;
mod levels;
mod mesh;
mod picture;
mod probes;
mod rays;
mod rig;
mod scene;
mod shapes;
mod sights;
mod targets;

pub use camera::Eye;
pub use draw::Renderer;
pub use flat::Tag;
pub use mesh::Shape;
pub use rig::Models;
pub use picture::Picture;
pub use scene::Scene;
pub use shapes::BUILT_IN;
pub use sights::{Sight, Sights};
pub use targets::Targets;

pub type Result<T> = std::result::Result<T, String>;
