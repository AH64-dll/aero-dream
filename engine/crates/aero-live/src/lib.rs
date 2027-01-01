//! How agents see and change the running game: short text commands, one or many per call, over a local socket.
//!
//! Every value has one address, `ENTITY.COMPONENT.FIELD`, and an entity name may hold `*`. New parts of the
//! engine add components, not commands, so an agent pays for them only when it asks. Replies are short lines: they
//! leave out what has its default value, and a long one goes on with `more`.
mod build;
mod desk;
mod diff;
mod edit;
mod expect;
mod find;
mod habits;
mod help;
mod play;
mod read;
mod server;
pub mod view;
#[cfg(test)]
mod tests;
mod words;

pub use desk::{is_person, Call, Desk, Reply, Role};
pub use edit::build_all;
pub use help::VERBS;
pub use expect::Expectation;
pub use find::{entities, where_is};
pub use words::{commands, quotes, ticks, words};
pub use play::{Ears, Ended, Pilot, Seen};
pub use server::{ask, ask_within, connect, Server, Stream};

use aero_world::World;

pub type Result<T> = std::result::Result<T, String>;

/// What the link needs from the running game.
pub trait Engine {
    fn world(&mut self) -> &mut World;
    /// Whether this can be done now, or else why not.
    fn allows(&self, _who: &str, _verb: &str) -> Result<()> {
        Ok(())
    }
    /// Called after each edit from outside.
    fn edited(&mut self) {}
    /// Comes before each edit: brings in what its words name but is only there when needed, such as things in a group.
    fn bring(&mut self, _command: &str) {}
    /// What the edits of a call made wrong that no field can know, such as a model that isn't there. Each once.
    fn troubles(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// What `get` adds about something, because no field says it.
    fn remarks(&self, _entity: aero_world::Entity) -> Vec<String> {
        Vec::new()
    }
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
    fn commands(&self) -> Vec<(&'static str, bool, &'static str)>;
}
