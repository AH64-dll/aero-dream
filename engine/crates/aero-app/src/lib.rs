//! A whole game program: window, pictures, a person's hands, the live link, and a new start after a crash.
mod animation;
mod ground;
mod hands;
mod interface;
mod marks;
mod trails;
mod models;
mod mover;
mod physics;
mod run;
mod setup;
mod show;
mod view;
mod pixels;
mod sound;

pub use run::run;
pub use setup::Setup;

pub type Result<T> = std::result::Result<T, String>;
