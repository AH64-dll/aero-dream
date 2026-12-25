//! What game code is written with. A script is a function that takes `&Game` and changes components.
//!
//! ```
//! use aero_script::*;
//!
//! component! {
//!     /// Turns around by itself.
//!     pub struct Spin("spin") {
//!         /// Radians per second.
//!         speed: f32 = 1.0, 0.0..=20.0;
//!     }
//! }
//!
//! fn spin(g: &Game) {
//!     for (_, spin, mut place) in g.each2::<Spin, Place>() {
//!         place.rotation = place.rotation.integrate(Vec3::Y * spin.speed, g.dt());
//!     }
//! }
//!
//! script! { components: [Spin], systems: [spin] }
//! # fn main() {}
//! ```
//!
//! The host can swap the code between two ticks. All state lives in components, so nothing is lost.
//! Changes to a component show at once. Adding and removing happen when the system ends.
pub mod abi;
pub mod components;
mod declare;
mod game;

pub use aero_math::*;
pub use aero_world::{Entity, Event, Field, Kind, Schema, Text, Value};
pub use components::*;
pub use declare::{row_of, rows, Component, IsField};
pub use game::{Each, Game, Mut, Spawned};

/// Used by the macros.
#[doc(hidden)]
pub mod parts {
    pub use aero_world::World;
    pub use std::sync::atomic::{AtomicU32, Ordering};
}
