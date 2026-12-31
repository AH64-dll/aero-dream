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
pub use declare::{hangs_on_joint, in_world, placed, row_of, rows, rows_mut, Component, IsField};
pub use abi::RayHit;
pub use game::{Each, Game, Mut, Spawned};
pub use tiles::Tiles;

/// Used by the macros.
#[doc(hidden)]
pub mod parts {
    use crate::Component;
    pub use aero_world::World;
    pub use std::sync::atomic::{AtomicU32, Ordering};

    /// Two parts of a script may hold the same component for writing. The compiler takes for granted that two `&mut`
    /// are different things, and keeps numbers in registers that the other one has changed. Only for types that are
    /// not `Unpin` it doesn't, and a type that is `Unpin` only if this is, isn't.
    pub struct Shared<'a>(std::marker::PhantomData<&'a ()>, std::marker::PhantomPinned);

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

#[cfg(test)]
mod tests {
    use crate::*;

    component! {
        pub struct Count("count") {
            now: f32 = 0.0;
        }
    }

    #[inline(never)]
    fn both(a: &mut Count, b: &mut Count) -> f32 {
        a.now = 1.0;
        b.now = 2.0;
        a.now
    }

    /// Somebody who holds one component twice reads what was written last.
    #[test]
    fn held_twice() {
        let mut one = Count::default();
        let at: *mut Count = &mut one;
        // As `Mut` does it.
        let both: fn(&mut Count, &mut Count) -> f32 = std::hint::black_box(both);
        assert_eq!(both(unsafe { &mut *at }, unsafe { &mut *at }), 2.0);
        assert_eq!(both(&mut Count::default(), &mut one), 1.0);
    }
}
