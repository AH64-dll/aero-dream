//! The running game without a window: the world, its scripts and systems, time, saves, recordings and the
//! commands of the live link that need them. The app adds pictures, sound and input.
mod checkpoint;
mod commands;
mod schema;
mod screens;
pub mod survey;
pub mod crash;
mod game;
mod hits;
mod record;
mod report;
mod rescue;
mod save;
mod slots;
mod together;
#[cfg(test)]
mod tests;

pub use game::{Around, Game, Pace, Said, PARTS, Shot, Strip, System};
pub use hits::{Hit, HitList, Hits, STUFF};
pub use record::Recording;
pub use report::sight;
pub use rescue::{guard, After, Folder};
pub use screens::{Screen, Stand, View};

pub type Result<T> = std::result::Result<T, String>;
