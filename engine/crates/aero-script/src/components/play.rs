//! What the player sees of the interface, and how fast time goes.
use crate::component;
use aero_math::Vec2;
use aero_world::Text;

component! {
    /// Which screen of the game's .ui file is shown. The engine writes the new one here when a button leads to another.
    pub struct Screen("screen") {
        /// Such as menu or game-over. none hides the interface.
        show: Text = Text(0);
        /// The engine writes the button here that keys and pads are on: its `id`, or else its `does`.
        chosen: Text = Text(0);
    }

    /// A screen of the game's .ui file on something in the world, such as a computer, a sign or the buttons of a lift:
    /// `add board place position=0,1.5,-3 panel screen=lift`. It faces +Z like a sprite, may lean and move, and shows values as every screen does.
    /// Who looks at a button and presses `use` presses it. There `does=go NAME` shows another screen on the panel itself.
    pub struct Panel("panel") {
        screen: Text = Text(0);
        /// Metres.
        size: Vec2 = Vec2::new(1.6, 1.0), 0.01..=100.0;
        /// How large the screen is for the .ui file: with fewer, all on it is larger. Keep the shape of `size`.
        pixels: Vec2 = Vec2::new(640.0, 400.0), 16.0..=2048.0;
        /// How far away a player may stand to press something, in metres. 0 is only to look at.
        reach: f32 = 2.5, 0.0..=1000.0;
        /// Higher is in front of other panels and sprites, whatever the depth.
        layer: i32 = 0;
        /// 1 is as bright as the lamps and the sky make it, like paper. 0 shines by itself, like a monitor.
        lit: u32 = 0, 0.0..=1.0;
    }

    /// How fast time goes in this game, for slow motion. The smallest one counts if there are several.
    pub struct Tempo("tempo") {
        /// 1 is normal, 0.2 very slow. A screen with pause=1 stops time.
        speed: f32 = 1.0, 0.02..=4.0;
    }
}
