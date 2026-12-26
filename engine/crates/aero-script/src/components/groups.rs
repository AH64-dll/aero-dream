//! Things that come out of a file together, as often as wanted: houses, rooms, whole levels, a world in pieces.
use crate::component;
use aero_math::{Quat, Vec3};
use aero_world::{Entity, Text};

component! {
    /// Brings in everything that a file of commands makes, around this entity's place. The file is written like start.aero.
    /// `door` in it is called NAME-door here, and moving or turning this moves all of it. One file serves many groups:
    /// saving it changes them all while the game runs, except for what became different in one of them.
    pub struct Group("group") {
        /// Such as gate.aero. `pack gate.aero post-* lamp` writes one out of things that are there. Another name exchanges what is inside.
        file: Text = Text(0);
        /// Only there while a player or camera is within so many metres. 0 is always. This is how a large world streams.
        near: f32 = 0.0, 0.0..=100000.0;
        /// 0 takes everything away, such as a level that is over.
        on: u32 = 1, 0.0..=1.0;
        /// Remembers what was changed, broken or taken when it goes away and comes back. 0 starts as new each time.
        keep: u32 = 1, 0.0..=1.0;
    }

    /// Kept by the engine: what a group brought in, and where its things were put.
    pub struct Filled("filled") {
        me: Entity = Entity::NONE;
        file: Text = Text(0);
        position: Vec3 = Vec3::ZERO;
        rotation: Quat = Quat::IDENTITY;
        scale: Vec3 = Vec3::ONE;
    }

    /// Kept by the engine: which group brought this in, and what it is called in the file.
    pub struct Member("member") {
        group: Entity = Entity::NONE;
        me: Entity = Entity::NONE;
        name: Text = Text(0);
    }
}
