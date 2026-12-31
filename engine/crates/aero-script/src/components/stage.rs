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

    /// What the player chose in the game's settings, to get more pictures per second or a better one. Put it on an entity
    /// called `graphics` that is `lasting`, and let a menu bind `graphics.graphics.level` and the others. Without it all is drawn.
    pub struct Graphics("graphics") {
        /// 0 chooses by the graphics card, 1 is light for weak ones, 2 is between, 3 is all, and 4 goes by the fields below.
        /// 5 is plain, for computers without a graphics card: 0 takes it there.
        level: u32 = 0, 0.0..=5.0;
        /// 0 draws shadows as maps and light from around as sky, which any card can. 1 traces few rays, 2 all of them.
        rays: u32 = 2, 0.0..=2.0;
        /// Without rays: 0 has no shadows, 1 simple ones, 2 soft ones.
        shadows: u32 = 2, 0.0..=2.0;
        /// Without rays: 1 darkens corners.
        corners: u32 = 1, 0.0..=1.0;
        /// 1 lets fast things smear, as much as `look.motion_blur` says.
        blur: u32 = 1, 0.0..=1.0;
        /// 0 leaves out the game's surfaces, the sheets in `surfaces/` that faces take by number, with any level.
        surfaces: u32 = 1, 0.0..=1.0;
        /// How much of the grass there is, with any level.
        grass: f32 = 1.0, 0.0..=1.0;
        /// How much of the picture's width and height is drawn at most, with any level. The rest is worked out.
        scale: f32 = 1.0, 0.4..=1.0;
        /// Pictures per second to aim for by drawing fewer pixels, with any level. 0 takes `look.rate`.
        rate: f32 = 0.0, 0.0..=1000.0;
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
        /// As if through a wall: 0 is open, 1 leaves only the bass. The engine glides there within 0.2 seconds.
        muffle: f32 = 0.0, 0.0..=1.0;
    }
}
