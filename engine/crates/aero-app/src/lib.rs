//! A whole game program: window, pictures, a person's hands, the live link, and a new start after a crash.
mod agile;
mod anim_blend;
mod anim_rig;
mod animation;
mod broken_looks;
mod ground;
mod habits;
mod hands;
mod hits;
mod interface;
mod ladders;
mod marks;
mod ruins;
mod trails;
mod models;
mod mover;
mod moving;
mod music;
mod physics;
mod recordings;
mod run;
mod scenes;
mod seats;
mod setup;
mod show;
mod soft;
mod states;
mod turns;
mod tween;
mod view;
mod pixels;
mod sound;

pub use run::run;
pub use setup::Setup;

pub type Result<T> = std::result::Result<T, String>;
