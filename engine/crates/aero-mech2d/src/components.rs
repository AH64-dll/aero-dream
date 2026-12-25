//! They live with all others, so that scripts can use them.
pub use aero_script::components::flat::*;

/// The host defines them with all of the engine.
pub fn mech2d_schemas() -> Vec<aero_world::Schema> {
    Vec::new()
}
