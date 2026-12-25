//! A whole game program: window, pictures, a person's hands, the live link, and a new start after a crash.
mod animation;
mod hands;
mod limp;
mod maker;
mod menu;
mod music;
mod parts;
mod physics;
mod run;
mod setup;
mod show;
mod pixels;
mod soft;
mod sound;
mod timeline;

pub use run::run;
pub use setup::Setup;

pub type Result<T> = std::result::Result<T, String>;
