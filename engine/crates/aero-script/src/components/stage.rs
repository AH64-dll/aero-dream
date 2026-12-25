//! What leads a player through a game: menus, cutscenes, levels and music.
use crate::component;
use aero_math::{Vec2, Vec4};
use aero_world::Text;

component! {
    /// Changes values at certain times: cutscenes, moving platforms, fades, a day that passes. It sends `done` at its
    /// end, and starts again when `time` is set to 0.
    pub struct Timeline("timeline") {
        /// Keys with ; between them, each with its second and what is true then:
        /// "0 door.place.position=0,0,0; 1.5 door.place.position=0,2,0 out; 2 !opened". Without the name of an entity,
        /// as in place.position=0,1,0, it is this one. Call a value the same in all of its keys. !WORD sends an event.
        /// One more word says how the values get there: smooth (if none is said), linear, in, out, back, bounce or jump.
        keys: Text = Text(0);
        /// Where it is, in seconds.
        time: f32 = 0.0, 0.0..=100000.0;
        /// 0 pauses it, and below 0 it goes backwards.
        speed: f32 = 1.0, -100.0..=100.0;
        /// 0 stops at the end, 1 begins again, 2 goes back and forth.
        repeat: u32 = 0, 0.0..=2.0;
    }

    /// Something to choose in a menu, on an entity with a label or a sprite that has screen=1. While there is one that
    /// is on, menus get what the player does, and the player's body stands still. Keys and pads move to the next one,
    /// jump or use chooses it, and so does a click.
    pub struct Button("button") {
        /// The event that it sends when it is chosen.
        sends: Text = Text(0);
        /// Whether the player is on it. The engine moves this.
        focus: u32 = 0, 0.0..=1.0;
        /// 0 hides nothing, but it can't be chosen.
        on: u32 = 1, 0.0..=1.0;
        /// How far around its place a click counts, as parts of the screen's height.
        half: Vec2 = Vec2::new(0.2, 0.035), 0.0..=2.0;
        /// Colours of its label, or else of its sprite.
        color: Vec4 = Vec4::new(0.75, 0.75, 0.75, 1.0), 0.0..=10.0;
        chosen: Vec4 = Vec4::new(1.0, 0.85, 0.35, 1.0), 0.0..=10.0;
    }

    /// A part of a level that is only there while a player or a camera is near. It sends `part_in` and `part_out`.
    pub struct Part("part") {
        /// A file with commands such as `add`, in the game's folder. Places in it are seen from this entity's place.
        /// Another file replaces what the last one made.
        file: Text = Text(0);
        /// Metres at which it is loaded. 0 is always.
        near: f32 = 60.0, 0.0..=100000.0;
        /// How much further it goes away again, with all that has changed in it.
        slack: f32 = 15.0, 0.0..=10000.0;
    }

    /// The music of the game. Another song fades in while the last one fades out.
    pub struct Music("music") {
        /// A sound asset, such as calm.ogg. Empty is silence.
        song: Text = Text(0);
        /// A second one that is as long and runs along, such as only drums.
        layer: Text = Text(0);
        /// How loud the second one is: 0 while all is quiet, 1 in a fight.
        tension: f32 = 0.0, 0.0..=1.0;
        volume: f32 = 0.6, 0.0..=4.0;
        /// Seconds from one song to the next.
        fade: f32 = 2.0, 0.0..=60.0;
    }
}
