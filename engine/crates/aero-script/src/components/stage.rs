//! Values that move by themselves, and music.
use crate::component;
use aero_world::Text;

component! {
    /// Changes values at certain times, all in one line: moving platforms, fades, a day that passes. It sends `done` at
    /// its end, and starts again when `time` is set to 0. For whole scenes with cameras and words there is `timeline`.
    pub struct Tween("tween") {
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

    /// The music of the game. Another song fades in while the last one fades out. With `bpm` it waits for the next bar, so
    /// that a fight never begins off the beat, and each beat sends the event `beat` from this entity.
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
        /// Beats in a minute. 0 changes songs at once.
        bpm: f32 = 0.0, 0.0..=400.0;
        /// Beats in a bar.
        beats: u32 = 4, 1.0..=32.0;
        /// The engine says which beat of the song it is, from 1 on, and 0 in silence.
        beat: u32 = 0;
    }
}
