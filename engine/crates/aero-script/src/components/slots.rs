//! What outlives a running game: saved games, and settings and best times that no saved game takes back.
use crate::component;
use aero_world::Text;

component! {
    /// A saved game that scripts and menus can write and read: `add slot-1 save`. A menu binds slot-1.save.title, .when and .played,
    /// and a button with does=slot-1.save.write or does=slot-1.save.read does the work without a script.
    pub struct Save("save") {
        /// The file's name. Empty is this entity's own name.
        slot: Text = Text(0);
        /// What a menu calls it, such as Chapter 2. It is saved too, and comes back from the file.
        title: Text = Text(0);
        /// Add 1 to save the whole game here.
        write: u32 = 0;
        /// Add 1 to go on from what was saved here.
        read: u32 = 0;
        /// Saves by itself after so many seconds, again and again. 0 is never.
        every: f32 = 0.0, 0.0..=86400.0;
        /// Kept by the engine: 1 when there is something to read.
        is_there: u32 = 0, 0.0..=1.0;
        /// Kept by the engine: seconds that the saved game had been played.
        played: f32 = 0.0;
        /// Kept by the engine: the day and time of saving.
        when: Text = Text(0);
    }

    /// Everything else in this entity stays over restarts and loaded games: settings, best times, what is unlocked.
    /// It needs a name. Deleting .aero/lasting.save forgets it all.
    pub struct Lasting("lasting") {
        /// 0 leaves out what it holds until it is 1 again.
        on: u32 = 1, 0.0..=1.0;
    }
}
