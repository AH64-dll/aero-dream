//! What hit what in this tick: physics writes it, and sound and effects read it.
use aero_math::Vec3;
use aero_world::Entity;
use std::cell::RefCell;
use std::rc::Rc;

/// What things are made of, as far as one hears and sees it when they are hit.
pub const STUFF: [&str; 8] = ["stone", "wood", "metal", "glass", "flesh", "dirt", "brick", "water"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub at: Vec3,
    pub normal: Vec3,
    /// Newton seconds, and metres per second against each other before.
    pub impulse: f32,
    pub speed: f32,
    /// The two materials, from `STUFF`.
    pub of: &'static str,
    pub on: &'static str,
    pub who: Entity,
    /// A foot that was put down.
    pub is_step: bool,
}

/// The strongest first. Belongs to one tick: whoever reads it in another finds nothing.
#[derive(Default)]
pub struct HitList {
    pub tick: Option<u64>,
    pub all: Vec<Hit>,
}

impl HitList {
    pub fn of(&self, tick: u64) -> Option<&[Hit]> {
        (self.tick == Some(tick)).then_some(&self.all[..])
    }
}

pub type Hits = Rc<RefCell<HitList>>;
