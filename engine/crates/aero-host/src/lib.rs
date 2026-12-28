//! Runs game scripts on a world, and swaps their code between two ticks.
//!
//! A module is either linked into the program, for a finished game, or a shared object, while the game is made.
//! Both run the same way. A new shared object is first tried in a copy of the program (`Trial`), so a script that
//! crashes or hangs there never reaches the running game. Linux forks that copy. Windows can't, so there the
//! program starts itself again, and `begin` turns that second one into the copy.
#[cfg_attr(unix, path = "child_unix.rs")]
#[cfg_attr(windows, path = "child_windows.rs")]
mod child;
mod library;
mod module;
mod scripts;
mod trial;
#[cfg(test)]
mod tests;

pub use child::Child;
#[cfg(windows)]
pub use child::supervised;
pub use module::Module;
pub use scripts::{Clock, Scripts, Side, Swap};
pub use trial::{begin, Trial, Verdict};

pub type Result<T> = std::result::Result<T, String>;

/// How a child came to its end.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Ended {
    Not,
    Code(i32),
    /// The number of a Linux signal. Windows' reasons are translated to the closest one.
    Signal(i32),
}
