//! A screen of its own for each agent that works on the same game. Each looks where it likes, nobody's pictures depend on
//! where somebody else looks, and the person at the window sees none of it unless they ask with `watch`.
//!
//! A screen isn't in the world, so it is in no save, no `keep` and nobody's `changes`. It costs nothing until a picture of
//! it is taken.
use crate::{Game, Result};
use aero_math::{Quat, Vec3};
use aero_world::{Entity, World};

/// Where a screen looks from.
#[derive(Clone, PartialEq, Debug)]
pub enum Stand {
    /// A place. It turns by itself to what it looks at, if that is a thing.
    Free(Vec3),
    /// Goes with a thing, so many metres behind and above it.
    Behind { who: String, back: f32, up: f32 },
    /// The eye of something in the world, such as a camera.
    Eye(String),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Screen {
    pub stand: Stand,
    /// What it looks at. Empty: in the direction below.
    pub at: String,
    /// Degrees to the left and up. Seen from a thing that it goes with, or from the world.
    pub turn: [f32; 2],
    /// The whole vertical angle in degrees.
    pub wide: f32,
    /// Metres that fit in the height of a picture without perspective, or 0.
    pub flat: f32,
    pub size: [u32; 2],
}

/// From where a picture is taken, when that isn't one of the world's cameras.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub position: Vec3,
    pub rotation: Quat,
    /// In radians.
    pub angle: f32,
    pub flat: f32,
}

const HOW: &str = "write: screen at=THING, screen from=X,Y,Z at=X,Y,Z, screen behind=THING [back=6] [up=2], screen CAMERA, \
then screen move=RIGHT,UP,FORWARD, screen turn=LEFT,UP, or: screen off. Also wide=DEGREES size=640x360 flat=METRES";

impl Default for Screen {
    fn default() -> Self {
        Self { stand: Stand::Free(Vec3::new(6.0, 4.5, 9.0)), at: String::new(), turn: [34.0, -18.0], wide: 60.0, flat: 0.0, size: [640, 360] }
    }
}

/// Where a thing is now, and how it is turned.
type Places<'a> = &'a dyn Fn(Entity) -> Option<(Vec3, Quat)>;

fn place_of(world: &World, name: &str, places: Places) -> Result<(Vec3, Quat)> {
    places(world.find(name)?).ok_or_else(|| format!("{name} has no place"))
}

fn turned([left, up]: [f32; 2]) -> Quat {
    Quat::from_axis_angle(Vec3::Y, left.to_radians()) * Quat::from_axis_angle(Vec3::X, up.to_radians())
}

/// Degrees to the left and up of something that looks along `way`.
fn turn_to(way: Vec3) -> [f32; 2] {
    let way = way.normalize_or(-Vec3::Z);
    [(-way.x).atan2(-way.z).to_degrees(), way.y.clamp(-1.0, 1.0).asin().to_degrees()]
}

fn three(words: &str) -> Result<Vec3> {
    let all: Vec<f32> = words.split(',').filter_map(|w| w.trim().parse().ok()).filter(|n: &f32| n.is_finite() && n.abs() < 1e6).collect();
    match all[..] {
        [x, y, z] if words.split(',').count() == 3 => Ok(Vec3::new(x, y, z)),
        _ => Err(format!("'{words}' isn't X,Y,Z")),
    }
}

fn two(words: &str) -> Result<[f32; 2]> {
    let (a, b) = words.split_once(',').unwrap_or((words, "0"));
    let read = |w: &str| w.trim().parse::<f32>().ok().filter(|n| n.is_finite() && n.abs() <= 360.0).ok_or_else(|| format!("'{words}' isn't degrees LEFT,UP"));
    Ok([read(a)?, read(b)?])
}

fn number(key: &str, words: &str, least: f32, most: f32) -> Result<f32> {
    words.parse::<f32>().ok().filter(|n| (least..=most).contains(n)).ok_or_else(|| format!("{key} is {least} to {most}, not '{words}'"))
}

impl Screen {
    /// Where it looks from now. `camera` gives the eye of something in the world that has one.
    pub fn view(&self, world: &World, places: Places) -> Result<View> {
        let (angle, flat) = (self.wide.to_radians(), self.flat);
        let (position, rotation) = match &self.stand {
            Stand::Eye(name) => {
                let camera = aero_script::row_of::<aero_script::Camera>(world, world.find(name)?.index);
                let (position, rotation) = place_of(world, name, places)?;
                return Ok(View { position, rotation, angle: camera.map_or(angle, |c| c.angle), flat: camera.map_or(flat, |c| c.flat) });
            }
            Stand::Free(from) => (*from, turned(self.turn)),
            Stand::Behind { who, back, up } => {
                let (at, rotation) = place_of(world, who, places)?;
                // Only its heading: who falls over doesn't turn the picture.
                let way = rotation * -Vec3::Z;
                let heading = Quat::from_axis_angle(Vec3::Y, turn_to(Vec3::new(way.x, 0.0, way.z))[0].to_radians());
                let rotation = heading * turned(self.turn);
                (at + Vec3::Y * *up - rotation * -Vec3::Z * *back, rotation)
            }
        };
        let rotation = match self.at.as_str() {
            "" => rotation,
            at => Quat::look(place_of(world, at, places)?.0 - position, Vec3::Y),
        };
        Ok(View { position, rotation, angle, flat })
    }

    /// Changes what the words say, and leaves the rest as it is.
    fn change(&mut self, world: &World, words: &[String], is_new: bool) -> Result<()> {
        let places = |e: Entity| aero_script::placed(world, e.index).map(|p| (p.position, p.rotation));
        let spot = |w: &str| if w.contains(',') { three(w) } else { Ok(place_of(world, w, &places)?.0) };
        let (mut from, mut at) = (None, None);
        for word in words {
            let Some((key, value)) = word.split_once('=') else {
                world.find(word)?;
                *self = Screen { stand: Stand::Eye(word.clone()), at: String::new(), ..self.clone() };
                continue;
            };
            match key {
                "from" => from = Some(spot(value)?),
                "at" => at = Some(value),
                "behind" => {
                    world.find(value)?;
                    (self.stand, self.at, self.turn) = (Stand::Behind { who: value.into(), back: 6.0, up: 1.5 }, String::new(), [0.0, -12.0]);
                }
                "back" | "up" => {
                    let Stand::Behind { back, up, .. } = &mut self.stand else { return Err(format!("{key}= belongs to behind=THING")) };
                    *(if key == "back" { back } else { up }) = number(key, value, -1000.0, 1000.0)?;
                }
                "turn" => {
                    let now = self.view(world, &places)?;
                    // Whoever turns away from something no longer follows it.
                    if !self.at.is_empty() && matches!(self.stand, Stand::Free(_)) {
                        (self.at, self.turn) = (String::new(), turn_to(now.rotation * -Vec3::Z));
                    }
                    let [left, up] = two(value)?;
                    self.turn = [(self.turn[0] + left).rem_euclid(360.0), (self.turn[1] + up).clamp(-89.0, 89.0)];
                }
                "move" => {
                    let now = self.view(world, &places)?;
                    let by = three(value)?;
                    let position = now.position + now.rotation * Vec3::new(by.x, by.y, -by.z);
                    if !matches!(self.stand, Stand::Free(_)) {
                        self.turn = turn_to(now.rotation * -Vec3::Z);
                    }
                    self.stand = Stand::Free(position);
                }
                "wide" => self.wide = number(key, value, 3.0, 170.0)?,
                "flat" => self.flat = number(key, value, 0.0, 10000.0)?,
                "size" => {
                    let size = value.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                    self.size = size.filter(|s: &[u32; 2]| s.iter().all(|n| (64..=3840).contains(n))).ok_or_else(|| format!("'{value}' isn't a size like 640x360"))?;
                }
                _ => return Err(HOW.into()),
            }
        }
        if let Some(from) = from {
            self.stand = Stand::Free(from);
        }
        let Some(at) = at else { return Ok(()) };
        let to = spot(at)?;
        // Whoever only says what to look at wants to see it, and not the wall between.
        let is_far = self.view(world, &places).is_ok_and(|v| (v.position - to).length() > 60.0);
        if from.is_none() && (is_new || is_far || !matches!(self.stand, Stand::Free(_))) {
            self.stand = Stand::Free(to + Vec3::new(3.5, 2.5, 5.0));
        }
        let Stand::Free(from) = self.stand else { return Ok(()) };
        self.at = if at.contains(',') { String::new() } else { at.into() };
        self.turn = turn_to(to - from);
        Ok(())
    }

    fn words(&self) -> String {
        let (turn, size) = (self.turn, self.size);
        let p = |v: Vec3| format!("{:.1},{:.1},{:.1}", v.x, v.y, v.z);
        let to = if self.at.is_empty() { format!("turn={:.0},{:.0}", turn[0], turn[1]) } else { format!("at={}", self.at) };
        match &self.stand {
            Stand::Eye(name) => format!("{name}, {}x{}", size[0], size[1]),
            Stand::Free(from) => format!("from={} {to} wide={:.0}, {}x{}", p(*from), self.wide, size[0], size[1]),
            Stand::Behind { who, back, up } => format!("behind={who} back={back} up={up} {to} wide={:.0}, {}x{}", self.wide, size[0], size[1]),
        }
    }
}

/// Without what tells a player's calls from a builder's.
fn plain(who: &str) -> &str {
    who.rsplit('\0').next().unwrap_or(who)
}

impl Game {
    /// `screen`: an agent's own. Gives what it shows now.
    pub(crate) fn change_screen(&mut self, who: &str, words: &[String]) -> Result<String> {
        match words.first().map(String::as_str) {
            Some("off") => {
                self.screens.remove(who);
                return Ok("your pictures show what the player sees again".into());
            }
            None => {
                let own = self.screens.get(who).map_or("you have no screen of your own, so your pictures show what the player sees. screen at=THING makes one".into(), |s| s.words());
                let others = self.screens.iter().filter(|s| s.0 != who).map(|(name, s)| format!("\n{}: {}", plain(name), s.words()));
                return Ok(own + &others.collect::<String>());
            }
            _ => {}
        }
        let is_new = !self.screens.contains_key(who);
        let mut screen = self.screens.get(who).cloned().unwrap_or_default();
        screen.change(&self.world, words, is_new)?;
        let places = |e: Entity| aero_script::placed(&self.world, e.index).map(|p| (p.position, p.rotation));
        screen.view(&self.world, &places)?;
        let said = screen.words();
        self.screens.insert(who.into(), screen);
        Ok(if is_new { format!("{said}. shot, look, strip, film and explain now show your screen. What the player sees: shot main") } else { said })
    }

    /// `watch`: whose screen the window shows.
    pub(crate) fn change_watched(&mut self, words: Option<&str>) -> Result<String> {
        match words {
            None | Some("") if !self.has_window => Ok(format!("this game has no window{}", self.have_screens())),
            None | Some("") => Ok(match &self.watched {
                Some(who) => format!("the window shows the screen of {who}"),
                None => "the window shows the game".into(),
            } + &self.have_screens()),
            Some("off" | "main") => {
                self.watched = None;
                Ok("the window shows the game".into())
            }
            Some(who) if !self.has_window => Err(format!("this game has no window. From a shell: aero watch FOLDER {who}")),
            Some(who) if self.screens.contains_key(who) => {
                self.watched = Some(who.into());
                Ok(format!("the window shows the screen of {who}. Back: watch off, or F8"))
            }
            Some(who) => Err(format!("{who} has no screen{}", self.have_screens())),
        }
    }

    fn have_screens(&self) -> String {
        let all: Vec<&str> = self.screens.keys().map(|k| plain(k)).collect();
        if all.is_empty() { ". No agent has a screen of its own".into() } else { format!(". Agents' screens: {}", all.join(", ")) }
    }

    /// The next one after the one that is shown, and after the last one the game itself. Gives whose it is.
    pub fn watch_next(&mut self) -> Option<&str> {
        let after = self.watched.take();
        self.watched = match after {
            None => self.screens.keys().next().cloned(),
            Some(old) => self.screens.range::<String, _>((std::ops::Bound::Excluded(old), std::ops::Bound::Unbounded)).next().map(|s| s.0.clone()),
        };
        self.watched.as_deref().map(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Game {
        let mut game = Game::new(crate::Folder::new(&std::env::temp_dir().join(format!("aero-screens-{}", std::process::id())), false).unwrap(), aero_jobs::Pool::new(1)).unwrap();
        game.begin("add crate place position=10,1,-5\nadd hero place position=0,0,0 rotation=90\nadd eye place position=0,2,8 camera angle=0.8").unwrap();
        game
    }

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    fn view(game: &Game, who: &str) -> View {
        let places = |e: Entity| aero_script::placed(&game.world, e.index).map(|p| (p.position, p.rotation));
        game.screens[who].view(&game.world, &places).unwrap()
    }

    fn near(a: Vec3, b: Vec3) {
        assert!((a - b).length() < 0.02, "{a:?} isn't {b:?}");
    }

    #[test]
    fn each_has_its_own_and_follows_things() {
        let mut g = game();
        g.change_screen("ann", &words("from=0,1,0 at=crate")).unwrap();
        g.change_screen("bob", &words("behind=hero back=4 up=1 turn=0,12")).unwrap();
        near(view(&g, "ann").rotation * -Vec3::Z, Vec3::new(10.0, 0.0, -5.0).normalize_or(Vec3::Z));
        // The hero looks along -x after a quarter turn to the left.
        let bob = view(&g, "bob");
        near(bob.position, Vec3::new(4.0, 1.0, 0.0));
        near(bob.rotation * -Vec3::Z, Vec3::new(-1.0, 0.0, 0.0));
        let crate_ = g.world.find("crate").unwrap();
        g.world.set(crate_, "place", "position", &aero_world::Value::Vec3(Vec3::new(0.0, 1.0, 9.0))).unwrap();
        near(view(&g, "ann").rotation * -Vec3::Z, Vec3::Z);
        assert!(g.change_screen("ann", &[]).unwrap().contains("bob: behind=hero"));
    }

    #[test]
    fn walks_and_turns() {
        let mut g = game();
        g.change_screen("ann", &words("from=0,1,0 at=0,1,-5")).unwrap();
        g.change_screen("ann", &words("move=1,0,2")).unwrap();
        near(view(&g, "ann").position, Vec3::new(1.0, 1.0, -2.0));
        g.change_screen("ann", &words("turn=90")).unwrap();
        near(view(&g, "ann").rotation * -Vec3::Z, Vec3::new(-1.0, 0.0, 0.0));
        g.change_screen("ann", &words("eye")).unwrap();
        assert!((view(&g, "ann").angle - 0.8).abs() < 1e-3);
        // Away from a camera it stands where that stood.
        g.change_screen("ann", &words("move=0,0,1")).unwrap();
        near(view(&g, "ann").position, Vec3::new(0.0, 2.0, 7.0));
        for wrong in ["from=1,2", "at=nobody", "behind=nobody", "size=9x9", "wide=900", "sideways=3", "back=3"] {
            let before = g.screens["ann"].clone();
            assert!(g.change_screen("ann", &words(wrong)).is_err(), "{wrong}");
            assert_eq!(g.screens["ann"], before, "{wrong}");
        }
    }

    #[test]
    fn the_window_shows_one_after_the_other() {
        let mut g = game();
        g.change_screen("ann", &words("at=crate")).unwrap();
        near(view(&g, "ann").position, Vec3::new(13.5, 3.5, 0.0));
        g.change_screen("bob", &words("at=hero")).unwrap();
        assert!(g.change_watched(Some("ann")).unwrap_err().contains("no window"));
        g.has_window = true;
        assert!(g.change_watched(Some("eve")).unwrap_err().contains("ann, bob"));
        g.change_watched(Some("ann")).unwrap();
        assert_eq!(g.watch_next(), Some("bob"));
        assert_eq!(g.watch_next(), None);
        assert_eq!(g.watch_next(), Some("ann"));
    }

    #[test]
    fn agents_leave_the_window_to_whoever_plays_in_it() {
        let mut g = game();
        let mut desk = aero_live::Desk::new();
        let mut say = |g: &mut Game, who: &str, what: &str| {
            desk.take(1, who, aero_live::Role::Builder, what);
            desk.work(g).into_iter().map(|said| said.1).collect::<String>()
        };
        g.has_window = true;
        assert!(!say(&mut g, "ann", "pace step").contains("ERROR"));
        g.touched = Some(std::time::Instant::now());
        for what in ["pace step", "restart", "quit", "window off", "watch ann"] {
            let said = say(&mut g, "ann", what);
            assert!(said.contains("open own"), "{what}: {said}");
        }
        assert!(!say(&mut g, "ann", "ls").contains("ERROR"));
        assert!(!say(&mut g, "shell", "pace real").contains("ERROR"));
        // Without a window nobody is there.
        g.has_window = false;
        assert!(!say(&mut g, "ann", "pace step").contains("ERROR"));
    }
}
