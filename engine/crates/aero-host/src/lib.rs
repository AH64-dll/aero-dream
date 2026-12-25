//! Runs game scripts on a world, and swaps their code between two ticks.
//!
//! A module is either linked into the program, for a finished game, or a shared object, while the game is made.
//! Both run the same way. A new shared object is first tried in a forked copy of the whole program (`Trial`), so
//! a script that crashes or hangs there never reaches the running game.
mod library;
mod module;
mod scripts;
mod trial;
#[cfg(test)]
mod tests;

pub use library::{Child, Ended};
pub use module::Module;
pub use scripts::{Clock, Scripts, Side, Swap};
pub use trial::{Trial, Verdict};

pub type Result<T> = std::result::Result<T, String>;
