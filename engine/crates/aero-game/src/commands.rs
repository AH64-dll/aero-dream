//! The live link's commands that need the running game.
use crate::game::{PARTS, Pace, Playing, QueuedSwap, Shot, Strip, Swapping, TICKS_PER_SECOND};
use crate::{Game, Recording, Result, Said};
use aero_host::Trial;
use aero_math::Vec3;
use aero_script::abi::RayAsk;
use aero_live::{ticks, view::Feed, Engine, Expectation, Pilot, Reply};
use aero_world::{Entity, Event, Kind, Texts, Value, World};
use std::time::Duration;

const COMMANDS: [(&str, bool, &str); 30] = [
    ("schema", false, "schema [COMPONENT|entity NAME|entities [PREFIX]] - JSON command names, field types, limits, defaults and exact entity IDs"),
    ("check-shot", false, "check-shot shot|film|strip OPTIONS - validate capture without rendering"),
    ("play", true, "play forward+sprint 2s, look left 30, face door 1s, jump, until see guard or hurt - acts as the player, then tells what is seen and heard"),
    ("input", false, "input pad_south, pad_leftx=1 0.5s, pad_leftshoulder+pad_rightx=0.7 0.3s, key_enter, w+space 1s, mouse=200:-30, mouse_left, wheel=-1, text=abc, wait 0.5s, down key_q, up key_q, unplug, plug - presses keys, mouse and a pad as a person does, one step after the other: menus and the player's own keys take them. pad_lefty=-1 is up. To act in the game without caring for keys: play"),
    ("shot", true, "shot [CAMERA] [WIDTH|WIDTHxHEIGHT] [names] [json=true] [part=NAME] - a picture, 512 wide. names: label entities. json=true: path, tick, size, warnings and how bright it is. part: one of the things it is made of, to see what is wrong with its light: bright, color, normal, rough, metal, far, open, shadow, through, light, sun, lamps, around, mirror or glow"),
    ("send", false, "send EVENT [from=NAME] [to=NAME] [value=1] [at=X,Y,Z] - what scripts hear in the next tick, as if the game had sent it: to try what hit, door-open or a button of a menu does without playing up to it. at: where 'from' is, unless told"),
    ("screen", false, "screen at=THING | from=X,Y,Z at=X,Y,Z | behind=THING [back=6] [up=2] | CAMERA | move=RIGHT,UP,FORWARD | turn=LEFT,UP | off, with wide=DEGREES size=640x360 - a screen of your own: your shot, look, strip, film and explain show it, and nobody else notices. Alone: what yours shows, and those of others. shot main: what the player sees"),
    ("watch", false, "watch NAME | off - the window shows the screen of that agent. Only when the person at the window asks for it. F8 there goes through all"),
    ("window", false, "window on | off - shows this running game to the person, or hides it again. Only when they ask to see it. Your own pictures need no window"),
    ("explain", false, "explain X,Y [CAMERA] [WIDTHxHEIGHT] - JSON about one place of a picture, a pixel such as 420,310 or parts such as 0.5,0.7 from the top left: whose surface it is, its material, how much light comes from the sun, lamps, around and mirrors, what water does to it, and the exposure"),
    ("strip", false, "strip 3s [COUNT] [CAMERA] [WIDTH|WIDTHxHEIGHT] [part=sun] - lets time go on and puts 8 pictures of it into one: shows how things move, and with part= which light flickers"),
    ("film", false, "film 5s [CAMERA] [WIDTH|WIDTHxHEIGHT] [fps=30] [format=png|mp4] - unique take with manifest, and what is heard in it: in the mp4, or beside the pictures as sound.wav. It says how loud that is. mp4 streams to ffmpeg. AERO_CAPTURE_DIR sets the root"),
    ("look", true, "look [CAMERA] - what is in view, in words. Cheaper than a picture"),
    ("support", false, "support TOP,BOTTOM X,Z ... - JSON downward collision hits in metres for 1 to 128 locations"),
    ("ray", false, "ray FROM TO|along X,Y,Z [REACH] - what is hit first on the way, where, and how it faces. FROM and TO: X,Y,Z or a name"),
    ("view", false, "view - moving pictures for a program, in a file. See aero_live::view::Viewer"),
    ("pace", false, "pace step|slow|real|0.5 - step: time waits for you. real: full speed"),
    ("step", false, "step [2s|10t] - lets time go on by that much. Without a window it then waits for you, until: pace real"),
    ("save", false, "save NAME"),
    ("load", false, "load NAME"),
    ("record", false, "record NAME, record stop - controls of every tick"),
    ("replay", false, "replay NAME - must end the same, or something isn't deterministic"),
    ("module", false, "module NAME FILE.so [NAME2 FILE2.so ...] - tries new code on a copy, then swaps it"),
    ("log", false, "log [LINES] - what scripts wrote"),
    ("perf", false, "perf [new] - microseconds per tick, and the worst part of a tick in the last ten seconds. new: tells it, then counts the worst from now on"),
    ("host", false, "host [PORT] - others can join this game from their computers. The entity with 'guests' is copied for each"),
    ("join", false, "join [ADDRESS[:PORT]] - plays in somebody's game. Without an address it looks in this network"),
    ("players", true, "players - who plays together, and how far they are behind"),
    ("leave", false, "leave - ends playing together"),
    ("quit", false, "quit"),
];

impl Engine for Game {
    fn world(&mut self) -> &mut World {
        &mut self.world
    }

    fn allows(&self, who: &str, verb: &str) -> Result<()> {
        self.guest_may(verb)?;
        self.leaves_alone(who, verb)
    }

    fn edited(&mut self) {
        // The world that is being built is settled when it is done.
        if self.is_first {
            return;
        }
        self.settle();
        self.folder.invalidate();
        self.stop_recording("the world was edited");
    }

    fn bring(&mut self, command: &str) {
        let Self { systems, world, is_first, .. } = self;
        systems.iter_mut().for_each(|s| s.bring(world, command, *is_first));
    }

    fn simulate(&mut self, world: World, count: u32) -> Result<World> {
        self.checkpoint();
        let before = self.save();
        let recorder = self.recorder.take();
        let lines = self.log.len();
        let mine = std::mem::replace(&mut self.world, world);
        for _ in 0..count {
            self.play(&[]);
        }
        let after = std::mem::replace(&mut self.world, mine);
        self.log.truncate(lines);
        // The systems remember the copy now, so they get their own state back.
        self.restore(&before, false)?;
        self.recorder = recorder;
        Ok(after)
    }

    fn start_again(&mut self, edits: &[String], keep: bool) -> Result<String> {
        let (world, mistakes) = self.first_world(edits)?;
        let left = if mistakes.is_empty() { String::new() } else { format!("\nleft out, since they need something that isn't there at the start:\n{}", mistakes.join("\n")) };
        if !keep {
            let mut bytes = Vec::new();
            crate::save::encode(&mut bytes, &world, &[]);
            self.stop_recording("the game was restarted");
            self.load(&bytes)?;
            self.settle();
            return Ok(format!("tick 0, {} entities{left}", self.world.count()));
        }
        if edits.is_empty() {
            return Ok("no new edits".into());
        }
        let mut text = std::fs::read_to_string(&self.start).unwrap_or_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let good: Vec<&String> = edits.iter().filter(|e| !mistakes.iter().any(|m| m.starts_with(e.as_str()))).collect();
        good.iter().for_each(|e| text += &format!("{e}\n"));
        let part = self.start.with_extension("part");
        std::fs::write(&part, text).and_then(|_| std::fs::rename(&part, &self.start)).map_err(|e| format!("{}: {e}", self.start.display()))?;
        Ok(format!("kept {} edits{left}", good.len()))
    }

    fn troubles(&mut self) -> Vec<String> {
        let Self { systems, world, .. } = self;
        systems.iter_mut().flat_map(|s| s.troubles(world)).collect()
    }

    fn remarks(&self, entity: aero_world::Entity) -> Vec<String> {
        self.systems.iter().flat_map(|s| s.remarks(entity)).collect()
    }

    fn commands(&self) -> Vec<(&'static str, bool, &'static str)> {
        let others = self.systems.iter().flat_map(|s| s.commands()).map(|c| (c.0, false, c.1));
        COMMANDS.iter().copied().chain(others).collect()
    }

    fn command(&mut self, who: &str, verb: &str, args: &[String]) -> Option<Reply> {
        let first = args.first().map(String::as_str);
        Some(match verb {
            "schema" => Reply::Now(crate::schema::describe(self, args)),
            "check-shot" => {
                let pace = self.pace;
                let result = match first {
                    Some("shot") => self.start_shot(who, &args[1..],None),
                    Some("film"|"strip") => self.start_strip(who, &args[1..],first==Some("film")),
                    _ => Err("expected shot, film or strip".into()),
                };
                self.pace = pace;
                Reply::Now(result.map(|_| {
                    let shot=self.shots.pop().unwrap();
                    let frames=shot.strip.map_or(1,|s|s.count);
                    format!("valid capture, {frames} frame(s)")
                }))
            }
            "play" => later(self.start_play(&args.join(" "))),
            "shot" => later(self.start_shot(who, args, None)),
            "send" => Reply::Now(self.send_event(args)),
            "screen" => Reply::Now(self.change_screen(who, args)),
            "watch" => Reply::Now(self.change_watched(first)),
            "window" => self.ask_window(first),
            "input" => later(self.start_input(args)),
            "explain" => later(self.start_explain(who, args)),
            "strip" => later(self.start_strip(who, args, false)),
            "film" => later(self.start_strip(who, args, true)),
            "view" => Reply::Now(self.start_view(first.unwrap_or(""))),
            "look" => later(self.start_look(who, first)),
            "support" => Reply::Now(crate::survey::support(self, args)),
            "ray" => Reply::Now(self.cast(args)),
            "step" => later(self.start_steps(args)),
            "module" => later(self.start_swap(args)),
            "pace" => Reply::Now(self.set_pace(first)),
            "save" => Reply::Now(self.save_as(first)),
            "load" => Reply::Now(self.load_from(first)),
            "record" => Reply::Now(self.record(first)),
            "replay" => Reply::Now(self.replay_file(first)),
            "log" => Reply::Now(self.last_lines(first)),
            "perf" => {
                let said = self.costs();
                if first == Some("new") {
                    self.costs.iter_mut().chain([&mut self.saves]).for_each(|c| c.forget());
                }
                Reply::Now(Ok(said))
            }
            "host" => Reply::Now(match first.map_or(Ok(aero_net::PORT), str::parse) {
                Ok(port) => self.host(port),
                Err(_) => Err("write: host, or: host 6464".into()),
            }),
            "join" => Reply::Now(self.join(first)),
            "players" => Reply::Now(self.who_plays()),
            "leave" => Reply::Now(self.leave()),
            "quit" => {
                self.quit = true;
                Reply::Now(Ok("bye".into()))
            }
            _ => {
                let (world, pool) = (&self.world, &self.pool);
                match self.systems.iter_mut().find_map(|s| s.command(world, verb, args, pool))? {
                    Ok(Said::Edit(same)) => Reply::Edit(same),
                    Ok(Said::Words(words)) => Reply::Now(Ok(words)),
                    Err(why) => Reply::Now(Err(why)),
                }
            }
        })
    }
}

impl Game {
    /// Builds the first world from commands like those that agents use.
    pub fn begin(&mut self, commands: &str) -> Result<()> {
        self.is_first = true;
        let done = aero_live::Desk::new().startup(self, commands);
        self.is_first = false;
        self.settle();
        let troubles: Vec<String> = aero_live::Engine::troubles(self);
        match done {
            // What a file inside did wrong explains the mistake better.
            Err(why) if !troubles.is_empty() => Err(format!("{why}\n{}", troubles.join("\n"))),
            done => {
                self.log.extend(troubles.into_iter().map(|t| format!("ERROR {t}")));
                done
            }
        }
    }

    /// Builds the world from its file while the running one waits. Edits that fail are given back with the reason.
    fn first_world(&mut self, edits: &[String]) -> Result<(World, Vec<String>)> {
        let text = match std::fs::read_to_string(&self.start) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", self.start.display())),
        };
        let mut fresh = World::new();
        for table in self.world.tables() {
            fresh.define(table.schema().clone())?;
        }
        let mine = std::mem::replace(&mut self.world, fresh);
        let (pace, recorder) = (self.pace, self.recorder.take());
        let mut desk = aero_live::Desk::new();
        self.is_first = true;
        let done = desk.startup(self, &text);
        let mut mistakes = Vec::new();
        for edit in edits {
            if let Err(why) = desk.startup(self, edit) {
                mistakes.push(why);
            }
        }
        (self.pace, self.recorder, self.is_first) = (pace, recorder, false);
        let world = std::mem::replace(&mut self.world, mine);
        done.map(|_| (world, mistakes))
    }
}

fn later(number: Result<u64>) -> Reply {
    match number {
        Ok(number) => Reply::Later(number),
        Err(why) => Reply::Now(Err(why)),
    }
}

/// What the player sees, for whoever has a screen of their own.
const MAIN: &str = "main";

/// How long after the last key somebody still plays, and how long they still want the game.
const PLAYS: Duration = Duration::from_secs(60);
const WANTS: Duration = Duration::from_secs(600);

impl Game {
    /// The window is the person's. Agents don't move time in it while they play, or close it.
    fn leaves_alone(&self, who: &str, verb: &str) -> Result<()> {
        let quiet = self.touched.filter(|_| self.has_window).map_or(Duration::MAX, |t| t.elapsed());
        let moves_time = matches!(verb, "restart" | "load" | "replay" | "pace" | "step" | "play" | "strip" | "film" | "input" | "watch" | "window");
        if aero_live::is_person(who) || !(moves_time && quiet < PLAYS || verb == "quit" && quiet < WANTS) {
            return Ok(());
        }
        Err(format!("the person plays this game in its window now, so time and the window are theirs. For a copy only for you, in which {verb} works: open own. To see your screen they press F8"))
    }

    /// Nobody can tell it from one that the game sends itself.
    fn send_event(&mut self, args: &[String]) -> Result<String> {
        const USE: &str = "write: send EVENT [from=NAME] [to=NAME] [value=1] [at=X,Y,Z]";
        let (name, options) = args.split_first().filter(|a| !a.0.contains('=')).ok_or(USE)?;
        let (mut source, mut target, mut value, mut at) = (Entity::NONE, Entity::NONE, 0.0, None);
        for option in options {
            match option.split_once('=') {
                Some(("from", who)) => source = self.world.find(who)?,
                Some(("to", who)) => target = self.world.find(who)?,
                Some(("value", v)) => value = v.parse().ok().filter(|v: &f32| v.is_finite()).ok_or_else(|| format!("'{v}' isn't a number"))?,
                Some(("at", place)) => at = Some(self.spot(place)?.0),
                _ => return Err(format!("unexpected {option}. {USE}")),
            }
        }
        let at = at.or_else(|| Some(aero_script::placed(&self.world, source.index)?.position).filter(|_| source != Entity::NONE));
        let kind = self.world.texts.put(name);
        self.world.events.tell(Event { kind, source, target, value, at: at.unwrap_or(Vec3::ZERO) });
        self.stop_recording("an event was sent from outside");
        Ok(format!("{name} is heard in the next tick"))
    }

    fn start_input(&mut self, args: &[String]) -> Result<u64> {
        if self.playing.is_some() || self.input_asked.is_some() || self.hurries {
            return Err("somebody else is playing. Wait until they stop".into());
        }
        let reply = self.promise();
        self.input_asked = Some((reply, args.join(" ")));
        Ok(reply)
    }

    fn ask_window(&mut self, word: Option<&str>) -> Reply {
        let wants = match word {
            Some("on") => true,
            Some("off") => false,
            _ => return Reply::Now(Err("write: window on, or: window off".into())),
        };
        if wants == self.has_window {
            return Reply::Now(Ok(if wants { "it has a window" } else { "it has no window" }.into()));
        }
        if self.window_asked.is_some() {
            return Reply::Now(Err("somebody else has just asked for that".into()));
        }
        let reply = self.promise();
        self.window_asked = Some((reply, wants));
        Reply::Later(reply)
    }

    fn start_play(&mut self, words: &str) -> Result<u64> {
        let pilot = Pilot::read(words)?;
        if pilot.needs_a_figure() && self.player().is_none() {
            return Err("nobody can be played: no entity has 'controls'".into());
        }
        if self.playing.is_some() {
            return Err("somebody else is playing. Wait until they stop".into());
        }
        let reply = self.promise();
        self.playing = Some(Playing { reply, pilot, heard: Vec::new(), all_heard: Vec::new() });
        Ok(reply)
    }

    /// The screen that somebody's pictures show, unless they say what else.
    fn screen_of(&self, who: &str, from: &str) -> Option<crate::Screen> {
        if from.is_empty() { self.screens.get(who).cloned() } else { None }
    }

    fn start_look(&mut self, who: &str, from: Option<&str>) -> Result<u64> {
        let from = from.unwrap_or("");
        let screen = self.screen_of(who, from);
        let from = if from == MAIN { "" } else { from };
        if !from.is_empty() {
            self.world.find(from)?;
        }
        let reply = self.promise();
        self.shots.push(Shot { reply, from: from.into(), screen, width: 480, height: None, strip: None, names: false, in_words: true, json: false, part: 0, about: None });
        Ok(reply)
    }

    /// A point, or where something is and who that is.
    fn spot(&self, words: &str) -> Result<(Vec3, Entity)> {
        if words.contains(',') {
            let Value::Vec3(at) = Value::parse(Kind::Vec3, words, &mut Texts::default(), &|_| None)? else { return Err(format!("'{words}' is no place")) };
            return Ok((at, Entity::NONE));
        }
        let entity = self.world.find(words)?;
        let place = aero_script::placed(&self.world, entity.index).ok_or_else(|| format!("{words} has no place"))?;
        Ok((place.position, entity))
    }

    /// Where a line first meets something. Editors put things there, agents ask what stands in between.
    fn cast(&self, args: &[String]) -> Result<String> {
        const HOW: &str = "write: ray FROM TO, or: ray FROM along X,Y,Z [REACH]";
        let from = self.spot(args.first().ok_or(HOW)?)?;
        let is_direction = args.get(1).is_some_and(|a| a == "along");
        let mut rest = args[1..].iter().skip(is_direction as usize);
        let to = self.spot(rest.next().ok_or(HOW)?)?;
        let reach = rest.next().map(|r| r.parse::<f32>().ok().filter(|r| *r > 0.0 && r.is_finite()).ok_or(HOW)).transpose()?;
        let way = if is_direction { to.0 } else { to.0 - from.0 };
        let long = way.length();
        if !(long > 1e-6 && long.is_finite()) {
            return Err("the ray has no direction".into());
        }
        // To a thing it goes a bit further, so that it meets its skin and not nothing.
        let reach = reach.unwrap_or(if is_direction { 1000.0 } else if to.1.is_none() { long } else { long + 0.05 });
        let ask = RayAsk { from: from.0, direction: way * (1.0 / long), reach, ignore: from.1 };
        let Some(hit) = crate::game::nearest(&self.systems, &ask) else { return Ok("nothing".into()) };
        let show = |v: Value| v.show(&self.world.texts, &|e| self.world.name(e));
        let (point, normal, far) = (show(Value::Vec3(hit.point)), show(Value::Vec3(hit.normal)), show(Value::F32(hit.distance)));
        Ok(format!("{} at={point} normal={normal} distance={far}", self.world.name(hit.entity)))
    }

    fn start_view(&mut self, of: &str) -> Result<String> {
        if !of.is_empty() && !self.screens.contains_key(of) {
            return self.change_watched(Some(of)).and(Err(format!("{of} has no screen")));
        }
        if self.views.len() >= 4 {
            return Err("four programs watch already".into());
        }
        let feed = Feed::new(self.folder.path())?;
        let path = feed.path.display().to_string();
        self.views.push((feed, of.into()));
        Ok(path)
    }

    fn start_strip(&mut self, who: &str, args: &[String], is_film: bool) -> Result<u64> {
        let verb = if is_film { "film" } else { "strip" };
        let ticks = args.first().and_then(|a| ticks(a)).filter(|t| (1..=60 * TICKS_PER_SECOND).contains(t));
        let ticks = ticks.ok_or_else(|| format!("write how long, up to a minute: {verb} 3s"))?;
        let mut options = Vec::new();
        let (mut fps, mut mp4) = (None, None);
        for arg in &args[1..] {
            match arg.split_once('=') {
                Some(("format", value)) if is_film && mp4.is_none() => {
                    mp4 = Some(match value {
                        "mp4" => true,
                        "png" => false,
                        _ => return Err("write format=png or format=mp4".into()),
                    });
                }
                Some(("fps", value)) if is_film && fps.is_none() => {
                    fps = Some(value.parse::<u32>().ok().filter(|v| (1..=TICKS_PER_SECOND).contains(v))
                        .ok_or_else(|| format!("choose fps from 1 to {TICKS_PER_SECOND}"))?);
                }
                Some(("part", _)) if !is_film => options.push(arg.clone()),
                Some(_) if is_film => return Err(format!("unexpected or repeated film option {arg}")),
                _ => options.push(arg.clone()),
            }
        }
        let mut rest = options.as_slice();
        let mut count = if is_film { (ticks * fps.unwrap_or(30)).div_ceil(TICKS_PER_SECOND) } else { 8 };
        // The first small number is how many. Pictures are wider than that.
        if let Some(n) = rest.first().and_then(|a| a.parse::<u32>().ok()).filter(|n| !is_film && *n < 64) {
            count = n;
            rest = &rest[1..];
        }
        if count == 0 {
            return Err("a strip has 1 to 63 pictures".into());
        }
        if !self.is_watched {
            self.pace = Pace::Step;
        }
        self.start_shot(who, rest, Some(Strip { ticks, count: count.min(ticks), is_film, mp4: mp4.unwrap_or(false) }))
    }

    fn start_shot(&mut self, who: &str, args: &[String], strip: Option<Strip>) -> Result<u64> {
        let width = if strip.is_some_and(|s| !s.is_film) { 320 } else { 512 };
        let mut shot = Shot { reply: 0, from: String::new(), screen: None, width, height: None, strip, names: false, in_words: false, json: false, part: 0, about: None };
        let (mut is_sized, mut is_main) = (false, false);
        for word in args {
            is_sized |= word.starts_with(|c: char| c.is_ascii_digit());
            if let Some((w, h)) = word.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))) {
                if !(64..=3840).contains(&w) || !(64..=3840).contains(&h) {
                    return Err(format!("a picture is 64 to 3840 wide and high, not {word}"));
                }
                (shot.width, shot.height) = (w, Some(h));
                continue;
            }
            match word.parse::<u32>() {
                Ok(width) if (64..=3840).contains(&width) => shot.width = width,
                Ok(width) => return Err(format!("a picture is 64 to 3840 wide, not {width}")),
                Err(_) if word == "names" => shot.names = true,
                Err(_) if word == MAIN => is_main = true,
                Err(_) if word == "json=true" && strip.is_none() => shot.json = true,
                Err(_) if word.starts_with("part=") => {
                    let name = &word[5..];
                    let known = PARTS.iter().position(|p| p.0 == name);
                    shot.part = known.ok_or_else(|| format!("no part '{name}'. There are: {}", PARTS.map(|p| p.0).join(", ")))? as u32 + 1;
                }
                Err(_) => {
                    self.world.find(word)?;
                    shot.from = word.clone();
                }
            }
        }
        shot.screen = self.screen_of(who, if is_main { MAIN } else { &shot.from });
        if let Some(screen) = &shot.screen {
            let [w, h] = screen.size;
            if !is_sized && strip.is_none() {
                shot.width = w;
            }
            shot.height = shot.height.or(Some((shot.width * h / w).clamp(64, 3840)));
        }
        shot.reply = self.promise();
        self.shots.push(shot.clone());
        Ok(shot.reply)
    }

    fn start_explain(&mut self, who: &str, args: &[String]) -> Result<u64> {
        const HOW: &str = "write: explain X,Y [CAMERA] [WIDTHxHEIGHT]. X,Y is a pixel such as 420,310, or parts of the picture from 0,0 at the top left to 1,1";
        let at = args.first().and_then(|a| a.split_once(',')).ok_or(HOW)?;
        let part = |s: &str| s.parse::<f32>().ok().filter(|n| (0.0..16384.0).contains(n)).ok_or(HOW);
        let about = [part(at.0)?, part(at.1)?];
        let reply = self.start_shot(who, &args[1..], None)?;
        if let Some(shot) = self.shots.last_mut() {
            shot.about = Some(about);
        }
        Ok(reply)
    }

    fn start_steps(&mut self, args: &[String]) -> Result<u64> {
        let goal = match args.get(1).map(String::as_str) {
            Some("until") => Some(Expectation::read(&args[2..])?.0),
            _ => None,
        };
        let count = args.first().map_or(Some(1), |a| ticks(a)).filter(|c| *c > 0).ok_or("write: step 2s, or: step 10t")?;
        if self.steps.is_some() {
            return Err("somebody else is stepping. Try again".into());
        }
        let reply = self.promise();
        self.steps = Some((count, reply));
        self.goal = goal.map(|g| (g, self.world.tick));
        // Who steps wants to know the time. It must not run on while an agent thinks.
        if !self.is_watched {
            self.pace = Pace::Step;
        }
        Ok(reply)
    }

    fn start_swap(&mut self, args: &[String]) -> Result<u64> {
        if args.len() < 2 || args.len() % 2 != 0 {
            return Err("write: module NAME FILE.so [NAME2 FILE2.so ...]".into());
        }
        let mut modules = Vec::with_capacity(args.len() / 2);
        for pair in args.chunks_exact(2) {
            modules.push((pair[0].clone(), pair[1].clone()));
        }
        // Loading a file again under the same path gives the old code.
        for (_, path) in &modules {
            if self.paths.iter().any(|p| p.1 == *path) {
                return Err(format!("{path} runs already. A new build needs a new file name"));
            }
        }
        let reply = self.promise();
        if self.swapping.is_some() {
            self.swap_queue.push_back(QueuedSwap { reply, modules });
            return Ok(reply);
        }
        let trial = Trial::start_batch(&self.world, &self.scripts.modules(), &modules, self.clock, 2 * TICKS_PER_SECOND)?;
        self.swapping = Some(Swapping { reply, modules, trial });
        Ok(reply)
    }

    fn set_pace(&mut self, word: Option<&str>) -> Result<String> {
        self.pace = match word {
            Some("step") => Pace::Step,
            Some("slow") => Pace::Flow(0.25),
            Some("real") => Pace::Flow(1.0),
            Some(other) => match other.parse::<f32>() {
                Ok(speed) if (0.01..=10.0).contains(&speed) => Pace::Flow(speed),
                _ => return Err(format!("pace is step, slow, real or 0.01 to 10, not '{other}'")),
            },
            None => self.pace,
        };
        Ok(match self.pace {
            Pace::Step => "pace step".into(),
            Pace::Flow(speed) => format!("pace {speed}"),
        })
    }

    fn record(&mut self, name: Option<&str>) -> Result<String> {
        match name {
            None => Err("write: record NAME, or: record stop".into()),
            Some("stop") => {
                let (name, recording) = self.end_recording().ok_or("nothing is being recorded")?;
                self.folder.write(&format!("{name}.rec"), &recording.save())?;
                Ok(format!("{name}: {} ticks", recording.ticks()))
            }
            Some(name) => {
                self.folder.file(name)?;
                self.start_recording(name);
                Ok(String::new())
            }
        }
    }

    fn replay_file(&mut self, name: Option<&str>) -> Result<String> {
        let bytes = self.folder.read(&format!("{}.rec", name.ok_or("write: replay NAME")?))?;
        let recording = Recording::load(&bytes)?;
        self.stop_recording("a replay began");
        let is_same = self.replay(&recording)?;
        let ticks = recording.ticks();
        if is_same { Ok(format!("{ticks} ticks, the same end")) } else { Err(format!("after {ticks} ticks the end differs")) }
    }

    fn last_lines(&self, count: Option<&str>) -> Result<String> {
        let count = count.map_or(Ok(20), |c| c.parse::<usize>().map_err(|_| "write: log 20"))?;
        let from = self.log.len().saturating_sub(count);
        Ok(if self.log.is_empty() { "empty".into() } else { self.log[from..].join("\n") })
    }

    fn costs(&self) -> String {
        // Each script by itself, and what they cost together only as a worst case.
        let scripts = self.scripts.costs().map(|(name, mean)| (name, mean, 0.0));
        let mut all: Vec<(String, f32, f32)> = scripts.chain(self.costs.iter().chain([&self.saves]).map(|c| (c.name.clone(), c.mean, c.worst()))).collect();
        let sum: f32 = self.costs.iter().chain([&self.saves]).map(|c| c.mean).sum();
        let worst = self.costs.iter().chain([&self.saves]).map(|c| c.worst()).fold(0.0, f32::max);
        // What stumbled is as interesting as what always costs.
        all.sort_by(|a, b| (b.1 + b.2 * 0.05).total_cmp(&(a.1 + a.2 * 0.05)));
        let part = all.iter().filter(|c| c.1 >= 0.5 || c.2 >= 50.0).take(15).map(|(name, mean, worst)| {
            // Only where it is another story.
            if *worst > mean * 4.0 + 50.0 { format!("{name} {mean:.0} (worst {worst:.0})") } else { format!("{name} {mean:.0}") }
        });
        let tick = format!("tick {:.0} us of {}, worst part in 10 s {worst:.0}: {}", sum.max(0.0), 1_000_000 / TICKS_PER_SECOND, part.collect::<Vec<_>>().join(", "));
        let left_out = self.systems.iter().map(|s| s.counts());
        [tick].into_iter().chain(left_out).chain([self.pictures.clone()]).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
    }
}
