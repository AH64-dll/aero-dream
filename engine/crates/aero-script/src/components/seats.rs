//! Sitting on things: chairs, cars, animals.
use crate::component;
use aero_math::{Quat, Vec3};
use aero_world::{Entity, Text};

component! {
    /// Something to sit on: a chair, a `car`, a horse, or an entity whose parent is one of these, so that a car can have
    /// several. Who plays gets on with `use` when it is near and off with `use` again, and steers what has a `car` or a
    /// `walker`. Anybody else sits with `add anna sits on=car`.
    pub struct Seat("seat") {
        /// Where one sits, seen from it: metres to the right, up and back. 0,0,0 lets the engine find it, and it writes it here.
        at: Vec3 = Vec3::ZERO;
        /// What the body does there, such as `sit` or `ride`. Empty chooses by what it is.
        pose: Text = Text(0);
        /// 0 is for passengers.
        drives: u32 = 1, 0.0..=1.0;
        /// From how far away `use` works, in metres.
        near: f32 = 2.2, 0.0..=20.0;
        /// How fast an animal goes for its rider, in metres per second. With sprint it goes faster, as `mover.sprint` says.
        speed: f32 = 6.0, 0.0..=100.0;
        /// The middle of a steering wheel, seen from the seat's entity: both hands hold it and turn with it.
        wheel: Vec3 = Vec3::ZERO;
    }

    /// Sits on a `seat`. `set anna.sits.on=none` or `remove anna sits` lets her get up.
    pub struct Sits("sits") {
        on: Entity = Entity::NONE;
        /// 0 comes, 1 gets on, 2 sits, 3 gets off. Written by the engine, like all that follows.
        state: u32 = 0, 0.0..=3.0;
        /// Seconds since it began to get on or off, and how many that takes.
        time: f32 = 0.0;
        long: f32 = 0.0;
        from: Vec3 = Vec3::ZERO;
        turned: Quat = Quat::IDENTITY;
        to: Vec3 = Vec3::ZERO;
    }
}
