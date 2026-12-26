//! What the player sees of the interface, and how fast time goes.
use crate::component;
use aero_world::Text;

component! {
    /// Which screen of the game's .ui file is shown. The engine writes the new one here when a button leads to another.
    pub struct Screen("screen") {
        /// Such as menu or game-over. none hides the interface.
        show: Text = Text(0);
    }

    /// How fast time goes in this game, for slow motion. The smallest one counts if there are several.
    pub struct Tempo("tempo") {
        /// 1 is normal, 0.2 very slow. A screen with pause=1 stops time.
        speed: f32 = 1.0, 0.02..=4.0;
    }
}
