//! How agents see and change the running game: short text commands, one or many per call, over a local socket.
//!
//! Every value has one address, `ENTITY.COMPONENT.FIELD`, and an entity name may hold `*`. New parts of the
//! engine add components, not commands, so an agent pays for them only when it asks. Replies are short lines: they
//! leave out what has its default value, and a long one goes on with `more`.
mod desk;
mod diff;
mod edit;
mod find;
mod help;
mod play;
mod read;
mod server;
#[cfg(test)]
mod tests;
mod words;

pub use desk::{Call, Desk, Reply, Role};
pub use find::where_is;
pub use edit::build;
pub use words::{commands, ticks, words};
pub use play::{Ears, Ended, Pilot, Seen};
pub use server::{ask, connect, Server, Stream};

use aero_world::World;

pub type Result<T> = std::result::Result<T, String>;

/// What the link needs from the running game.
pub trait Engine {
    fn world(&mut self) -> &mut World;
    /// Called after each edit from outside.
    fn edited(&mut self) {}
    /// Plays a copy of the world for some ticks, for `try`.
    fn simulate(&mut self, world: World, ticks: u32) -> Result<World>;
    /// Builds the first world again with these edits. It becomes the running one, or, for `keep`, the edits are
    /// written behind the commands that built it, and the running one goes on.
    fn start_again(&mut self, _edits: &[String], _keep: bool) -> Result<String> {
        Err("this program has no first world".into())
    }
    /// Commands that only the engine knows, such as `shot`, `step` and `import`. `None` if there is no such one.
    fn command(&mut self, who: &str, verb: &str, args: &[String]) -> Option<Reply>;
    /// Their names, whether a player may use them, and a line of help each.
    fn commands(&self) -> &'static [(&'static str, bool, &'static str)];
}
