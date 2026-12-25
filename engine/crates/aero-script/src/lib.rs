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
mod tiles;

pub use aero_math::*;
pub use aero_world::{Entity, Event, Field, Kind, Schema, Text, Value};
pub use components::*;
pub use declare::{row_of, rows, rows_mut, Component, IsField};
pub use game::{Each, Game, Mut, Spawned};
pub use tiles::Tiles;

/// Used by the macros.
#[doc(hidden)]
pub mod parts {
    use crate::Component;
    pub use aero_world::World;
    pub use std::sync::atomic::{AtomicU32, Ordering};

    /// A component that a module uses.
    pub struct Needed {
        pub name: &'static str,
        pub schema: fn() -> crate::Schema,
        pub slot: fn() -> &'static AtomicU32,
    }

    impl Needed {
        pub fn of<T: Component>() -> Needed {
            Needed { name: T::NAME, schema: T::schema, slot: T::slot }
        }
    }

    /// The module's own components and all of the engine, each once.
    pub fn needed(own: Vec<Needed>) -> Vec<Needed> {
        let mut out: Vec<Needed> = Vec::new();
        for one in own.into_iter().chain(crate::components::engine_components()) {
            if !out.iter().any(|n| n.name == one.name) {
                out.push(one);
            }
        }
        out
    }
}
