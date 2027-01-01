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

    /// Which keys the player chose. An empty field takes the usual one, which is what the comment says. Several with
    /// spaces: `jump="space pad_south"`. Others are q, digit1, leftshift, up, mouse_left, mouse_middle, mouse_right,
    /// wheel_up, wheel_down, pad_east, pad_leftshoulder, pad_righttrigger.. In a menu, `button "Jump" bind=prefs.keys.jump prefix="Jump: "
    /// does="listen prefs.keys.jump"` takes the next key that is pressed.
    pub struct Keys("keys") {
        /// How strongly a pad shakes with `look.shake` and `look.rumble`.
        rumble: f32 = 1.0, 0.0..=1.0;
        /// w up
        forward: Text = Text(0);
        /// s down
        back: Text = Text(0);
        /// a left
        left: Text = Text(0);
        /// d right
        right: Text = Text(0);
        /// space pad_south
        jump: Text = Text(0);
        /// mouse_left pad_righttrigger
        attack: Text = Text(0);
        /// f pad_north
        heavy: Text = Text(0);
        /// mouse_right pad_lefttrigger pad_leftshoulder
        block: Text = Text(0);
        /// q pad_east
        dash: Text = Text(0);
        /// e pad_west
        r#use: Text = Text(0);
        /// c leftcontrol pad_rightstick
        crouch: Text = Text(0);
        /// leftshift pad_leftstick
        sprint: Text = Text(0);
        /// r pad_rightshoulder
        reload: Text = Text(0);
        /// mouse_right pad_lefttrigger
        aim: Text = Text(0);
        /// x pad_right
        next: Text = Text(0);
        /// z pad_left
        last: Text = Text(0);
        /// tab pad_start
        menu: Text = Text(0);
        /// digit1 pad_up
        a: Text = Text(0);
        /// digit2 pad_down
        b: Text = Text(0);
        /// digit3
        c: Text = Text(0);
        /// digit4
        d: Text = Text(0);
        /// digit5
        e: Text = Text(0);
        /// digit6
        f: Text = Text(0);
        /// digit7
        g: Text = Text(0);
        /// digit8
        h: Text = Text(0);
        /// digit9
        i: Text = Text(0);
        /// How fast the mouse turns the view.
        mouse: f32 = 1.0, 0.05..=20.0;
        /// How fast the stick does.
        stick: f32 = 1.0, 0.05..=5.0;
        /// Up is down when looking.
        inverted: u32 = 0, 0.0..=1.0;
    }
}
