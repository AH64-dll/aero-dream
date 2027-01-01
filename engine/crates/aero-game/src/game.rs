use crate::record::Recorder;
use crate::rescue::Folder;
use crate::Result;
use aero_host::{Clock, Module, Scripts, Side, Trial, Verdict};
use aero_jobs::Pool;
use aero_live::{view::Feed, Ears, Pilot, Seen};
use aero_math::{Affine, Vec2, Vec3};
use aero_script::abi::{RayAsk, RayHit};
use aero_script::{Component, Controls};
use aero_world::{Entity, World};
use std::time::Instant;

/// What a system answers to a command of its own.
pub enum Said {
    Words(String),
    /// Changes belong into the world: this `add`, `set` or `del` runs instead, so `undo`, `keep` and saves know it.
    Edit(String),
}

/// A part of the engine that works on the world in every tick, such as physics.
pub trait System {
    fn name(&self) -> &'static str;
    fn step(&mut self, world: &mut World, around: &Around);
    /// A line for `perf` about what it had to leave out, or nothing.
    fn counts(&self) -> String {
        String::new()
    }
    /// What it remembers besides the world, so that a loaded game goes on exactly as the saved one did.
    fn save(&self) -> Vec<u8> {
        Vec::new()
    }
    /// The same, behind what is there already. Worth writing for large ones, since it happens several times a second.
    fn save_to(&self, to: &mut Vec<u8>) {
        to.extend_from_slice(&self.save());
    }
    fn load(&mut self, _world: &World, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }
    /// Somebody changed the world from outside, or it is new. Time may stand still, so what should be seen has to be done here.
    fn edited(&mut self, _world: &mut World) {}
    /// Looks for files that changed, a few times each second and also while time stands still. True if the world changed.
    fn refresh(&mut self, _world: &mut World) -> bool {
        false
    }
    /// Finishes what is being made in the background, because a picture is about to be taken. Changes only what is seen.
    fn catch_up(&mut self, _world: &mut World, _around: &Around) {}
    /// Somebody changed the world and no tick follows: show how it looks now, such as the poses of its figures. Changes only
    /// what is seen, neither the world nor what this system remembers.
    fn look(&mut self, _world: &World, _around: &Around) {}
    /// See `aero_live::Engine::bring`. `is_first` while the first world is being built beside the running one.
    fn bring(&mut self, _world: &mut World, _command: &str, _is_first: bool) {}
    fn ray(&self, _ask: &RayAsk) -> Option<RayHit> {
        None
    }
    /// Where a joint is, seen from its figure, if `World::joints` doesn't know it because only the renderer moves it.
    fn joint(&self, _world: &World, _figure: Entity, _name: &str) -> Option<Affine> {
        None
    }
    /// Where a figure will be after each of these ticks, if nothing comes in its way that isn't there now. `None` if
    /// this system doesn't move it.
    fn foresee(&self, _world: &World, _figure: Entity, _inputs: &[Controls], _dt: f32) -> Option<Vec<Vec3>> {
        None
    }
    /// For systems that others look for with `Around::find`.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
    /// Time stands still for all others, such as while a menu is open. This one still gets its steps.
    fn pauses(&self) -> bool {
        false
    }
    /// Another game was loaded: leave the menu that paused.
    fn resume(&mut self) {}
    /// The player chose to end the program.
    fn quits(&self) -> bool {
        false
    }
    /// The player presses a button of the interface. An error says which there are; `None` if this isn't an interface.
    fn press(&mut self, _name: &str) -> Option<Result<()>> {
        None
    }
    /// Called instead of `step` while another one pauses.
    fn waits(&mut self, _world: &World) {}
    /// What the player did in it since its last step, for recordings.
    fn did(&self) -> Vec<u8> {
        Vec::new()
    }
    /// Does that again, when the recording is played.
    fn redo(&mut self, _did: &[u8]) {}
    /// When several play together: what the player did since the last call and everybody has to know. It is done by
    /// `redo`, on all computers in the same tick. What concerns only this screen is done at once.
    fn share(&mut self, _world: &World) -> Vec<u8> {
        Vec::new()
    }
    /// Shows only what belongs to the person here, such as the menu that is open. A guest keeps its own.
    fn is_personal(&self) -> bool {
        false
    }
    /// `host`, `join`, `join ADDRESS` or `leave`, chosen in a menu.
    fn wishes(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// What it writes on the player's screen.
    fn words(&self) -> String {
        String::new()
    }
    /// What the player heard in this tick, such as `footstep behind`.
    fn heard(&self, _world: &World, _out: &mut Vec<String>) {}
    /// The verbs that `command` understands, with a line of help each.
    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }
    /// What agents' edits made wrong that only this system can know. Each once.
    fn troubles(&mut self, _world: &World) -> Vec<String> {
        Vec::new()
    }
    /// What `get` should add about something, because no field says it.
    fn remarks(&self, _entity: Entity) -> Vec<String> {
        Vec::new()
    }
    /// Commands of its own, such as `ground`. `None` for those it doesn't know.
    fn command(&mut self, _world: &World, _verb: &str, _args: &[String], _pool: &Pool) -> Option<Result<Said>> {
        None
    }
}

/// What a system may use besides the world.
pub struct Around<'a> {
    pub pool: &'a Pool,
    pub dt: f32,
    /// Others play the same game at their computers. What only this one knows must not get into the world.
    pub is_shared: bool,
    /// Those that came before in this tick.
    earlier: &'a [Box<dyn System>],
}

impl<'a> Around<'a> {
    pub fn alone(pool: &'a Pool, dt: f32) -> Around<'a> {
        Around { pool, dt, is_shared: false, earlier: &[] }
    }

    pub fn after(earlier: &'a [Box<dyn System>], pool: &'a Pool, dt: f32) -> Around<'a> {
        Around { pool, dt, is_shared: false, earlier }
    }

    /// A system that came before in this tick.
    pub fn find<T: std::any::Any>(&self) -> Option<&'a T> {
        self.earlier.iter().find_map(|s| s.as_any()?.downcast_ref())
    }

    /// Against the things as they are in this tick.
    pub fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        nearest(self.earlier, ask)
    }
}

/// What a ray hits first, whoever knows it.
pub(crate) fn nearest(systems: &[Box<dyn System>], ask: &RayAsk) -> Option<RayHit> {
    systems.iter().filter_map(|s| s.ray(ask)).min_by(|a, b| a.distance.total_cmp(&b.distance))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pace {
    /// Time stands still, except while a `step` or `play` runs. Those run as fast as they can.
    Step,
    /// Game time against real time. 1 is a normal game.
    Flow(f32),
}

/// A picture that somebody asked for. The app makes it and then calls `Game::answer`.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub reply: u64,
    /// An entity to look from, or empty for the player's view.
    pub from: String,
    /// Or the screen of whoever asks.
    pub screen: Option<crate::Screen>,
    pub width: u32,
    /// Or as high as the window's shape says.
    pub height: Option<u32>,
    /// Lets time go on, and takes pictures on the way.
    pub strip: Option<Strip>,
    /// Writes the names of things into the picture.
    pub names: bool,
    /// Says what is in view instead of writing a file.
    pub in_words: bool,
    /// Return the actual path, simulation tick and any renderer warnings.
    pub json: bool,
    /// Shows one of `PARTS` instead of the whole picture: its place in that list, counted from 1.
    pub part: u32,
    /// Tells all about this place in the picture instead: a pixel, or parts from 0,0 at the top left to 1,1.
    pub about: Option<[f32; 2]>,
}

/// What a picture can show instead of all light together. The order is that of `PART_` in frame.glsl.
pub const PARTS: [(&str, &str); 15] = [
    ("bright", "how bright each place comes out: blue is lost in black, grey is right, yellow is bright, red burns out"),
    ("color", "the materials' own colours, without any light"),
    ("normal", "which way surfaces face"),
    ("rough", "roughness: black mirrors, white is matt"),
    ("metal", "white is metal"),
    ("far", "how far away it is: half white is 20 metres"),
    ("open", "corners and cracks that little light from around gets into"),
    ("shadow", "how much of the sun gets there, through clouds and smoke too"),
    ("through", "how much is seen through glass and water. Solid things are black"),
    ("light", "all light on grey, without the materials' colours and mirrors: for setting up lamps"),
    ("sun", "only what comes straight from the sun"),
    ("lamps", "only what comes straight from lamps"),
    ("around", "only matt light from the sky and from other things"),
    ("mirror", "only what is mirrored, in water too"),
    ("glow", "only what shines by itself"),
];

/// Pictures of what moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub ticks: u32,
    pub count: u32,
    /// Each in its own file, instead of all next to each other in one picture.
    pub is_film: bool,
    /// Stream frames directly to an MP4 instead of storing a PNG sequence.
    pub mp4: bool,
}

/// What a part of a tick costs, in microseconds.
#[derive(Clone, Default)]
pub(crate) struct Cost {
    pub name: String,
    /// It follows slowly.
    pub mean: f32,
    /// The worst of the ten seconds before, and since then: a mean hides what makes a game stumble.
    worst: [f32; 2],
    count: u32,
    /// Since somebody last took it.
    turn: f32,
}

impl Cost {
    fn add(&mut self, name: &str, time: f32) {
        if self.name != name {
            *self = Cost { name: name.into(), mean: time, ..Cost::default() };
        }
        if self.count == 600 {
            (self.worst, self.count) = ([self.worst[1], 0.0], 0);
        }
        self.count += 1;
        self.turn += time;
        self.mean = self.mean * 0.95 + time * 0.05;
        self.worst[1] = self.worst[1].max(time);
    }

    /// What was worst so far no longer counts.
    pub fn forget(&mut self) {
        (self.worst, self.count) = ([0.0; 2], 0);
    }

    pub fn worst(&self) -> f32 {
        self.worst[0].max(self.worst[1])
    }
}

pub(crate) struct Playing {
    pub reply: u64,
    pub pilot: Pilot,
    /// In the last tick.
    pub heard: Vec<String>,
    /// Since it began, each once.
    pub all_heard: Vec<String>,
}

pub(crate) struct Swapping {
    pub reply: u64,
    pub modules: Vec<(String, String)>,
    pub trial: Trial,
}

pub(crate) struct QueuedSwap {
    pub reply: u64,
    pub modules: Vec<(String, String)>,
}

pub struct Game {
    pub world: World,
    pub scripts: Scripts,
    pub(crate) systems: Vec<Box<dyn System>>,
    pub(crate) pool: Pool,
    pub clock: Clock,
    pub pace: Pace,
    /// Somebody sits at a window, so time should pass as it does for them.
    pub is_watched: bool,
    /// Ticks that whoever plays goes on without looking.
    blind: u32,
    /// Seconds that real time is ahead of the game.
    pub(crate) debt: f32,
    /// What a person does. The app sets it; `pressed` and `released` are worked out in `give`.
    pub person: Controls,
    /// What the player's view shows. The app sets it after each picture.
    pub seen: Vec<Seen>,
    pub log: Vec<String>,
    pub shots: Vec<Shot>,
    /// Moving pictures for other programs. The app draws them, and drops those that nobody watches.
    pub views: Vec<(Feed, String)>,
    /// Those of agents, by name.
    pub screens: std::collections::BTreeMap<String, crate::Screen>,
    /// Whose screen the window shows instead of the game.
    pub watched: Option<String>,
    pub has_window: bool,
    /// When the person at the window last pressed something.
    pub touched: Option<Instant>,
    /// What an agent wants to press, and the number of its answer. The app does it.
    pub input_asked: Option<(u64, String)>,
    /// One tick in each frame, as the app presses something in each. Nobody waits for real time then, unless they watch.
    pub hurries: bool,
    /// Who asked for the window to open or close while the game runs. The app does it and answers.
    pub window_asked: Option<(u64, bool)>,
    pub(crate) playing: Option<Playing>,
    pub(crate) swapping: Option<Swapping>,
    pub(crate) swap_queue: std::collections::VecDeque<QueuedSwap>,
    /// Ticks that a `step` still has to run, and whom to tell.
    pub(crate) steps: Option<(u32, u64)>,
    /// What the steps are for: they end when it is true. With the tick of their beginning.
    pub(crate) goal: Option<(aero_live::Expectation, u64)>,
    pub(crate) answers: Vec<(u64, Result<String>)>,
    pub(crate) next_reply: u64,
    pub(crate) recorder: Option<Recorder>,
    pub(crate) folder: Folder,
    pub(crate) paths: Vec<(String, String)>,
    pub(crate) costs: Vec<Cost>,
    /// What it takes to be ready for a crash.
    pub(crate) saves: Cost,
    pub(crate) slots: crate::slots::Slots,
    /// The world that is being built isn't the one that the systems know.
    pub(crate) is_first: bool,
    /// A menu stopped time in the last tick.
    is_paused: bool,
    /// Something was changed since the last tick, see `look`.
    is_unseen: bool,
    /// What the last pictures cost. The app sets it, and `perf` shows it.
    pub pictures: String,
    pub quit: bool,
    /// How far the player here has turned already, although the world doesn't know it yet: at the last tick and now.
    /// Only for the picture, since the host's answer takes its time.
    pub ahead: [Vec2; 2],
    /// Seconds that everything from other computers is kept back, to try out how it is with somebody far away.
    pub lag: f32,
    pub(crate) steps_ahead: crate::together::StepsAhead,
    pub(crate) together: Option<crate::together::Together>,
    /// The file whose commands build the first world.
    pub start: std::path::PathBuf,
}

pub const TICKS_PER_SECOND: u32 = 60;
const MOST_LOG: usize = 2000;
/// Seconds that ticks may take for one picture before time goes slower.
const LONGEST: f32 = 0.03;

impl Game {
    /// Milliseconds that each part of the ticks took since the last call.
    pub fn take_costs(&mut self) -> Vec<(String, f32)> {
        self.costs.iter_mut().map(|c| (c.name.clone(), std::mem::take(&mut c.turn) * 1e-3)).collect()
    }

    pub fn new(folder: Folder, pool: Pool) -> Result<Game> {
        let mut world = World::new();
        for schema in aero_script::engine_schemas() {
            world.define(schema)?;
        }
        Ok(Game {
            world,
            scripts: Scripts::new(),
            systems: Vec::new(),
            pool,
            clock: Clock { dt: 1.0 / TICKS_PER_SECOND as f32, seed: 1 },
            pace: Pace::Flow(1.0),
            is_watched: false,
            debt: 0.0,
            person: Controls::default(),
            seen: Vec::new(),
            blind: 0,
            log: Vec::new(),
            shots: Vec::new(),
            views: Vec::new(),
            screens: Default::default(),
            watched: None,
            has_window: false,
            touched: None,
            input_asked: None,
            hurries: false,
            window_asked: None,
            playing: None,
            swapping: None,
            swap_queue: std::collections::VecDeque::new(),
            steps: None,
            goal: None,
            answers: Vec::new(),
            next_reply: 1,
            recorder: None,
            folder,
            paths: Vec::new(),
            costs: Vec::new(),
            saves: Cost::default(),
            slots: Default::default(),
            is_first: false,
            is_paused: false,
            is_unseen: false,
            pictures: String::new(),
            quit: false,
            ahead: [Vec2::ZERO; 2],
            steps_ahead: Default::default(),
            lag: 0.0,
            together: None,
            start: std::path::PathBuf::new(),
        })
    }

    /// Other helpers from the next tick on. A game that somebody plays wants more of them than one that nobody sees.
    pub fn set_pool(&mut self, pool: Pool) {
        self.pool = pool;
    }

    pub fn add_system(&mut self, system: Box<dyn System>) {
        self.systems.push(system);
    }

    /// Code that is part of the program.
    pub fn add_module(&mut self, module: Module) -> Result<()> {
        self.scripts.put(&mut self.world, module).map(|_| ())
    }

    /// Moves time on after a frame that took `seconds`. Gives how far the picture is between the last two ticks.
    /// `after` sees the world after each tick, so that pictures can show movement between them.
    pub fn frame(&mut self, seconds: f32, after: &mut dyn FnMut(&World)) -> f32 {
        self.finish_swap();
        self.folder.keep();
        if let Some(part) = self.meet(seconds, after) {
            return part;
        }
        let dt = self.clock.dt;
        // Without anybody at a window, only an agent waits for its steps: they need no real time.
        if self.pace == Pace::Step || (self.steps.is_some() || self.hurries) && !self.is_watched {
            self.debt = 0.0;
            // As many as fit into a frame, so that an agent doesn't wait for real time.
            let started = Instant::now();
            // Who plays has to look at the screen now and then.
            let most = if self.hurries { 1 } else { self.playing.as_ref().map_or(u32::MAX, |p| p.pilot.blind()) };
            let mut ticks = 0;
            while (self.steps.is_some() || self.playing.is_some() || self.hurries) && started.elapsed().as_millis() < 12 && ticks < most {
                self.tick();
                after(&self.world);
                ticks += 1;
            }
            self.blind = most.saturating_sub(ticks);
            if self.is_watched {
                self.look();
            }
            return 1.0;
        }
        let Pace::Flow(speed) = self.pace else { return 1.0 };
        let speed = speed * self.tempo();
        // After a long pause the game goes on from where it was, instead of racing to catch up.
        self.debt = (self.debt + seconds.max(0.0) * speed).min(dt * 4.0);
        let started = Instant::now();
        let mut ticks = 0;
        while self.debt >= dt {
            self.debt -= dt;
            self.tick();
            after(&self.world);
            ticks += 1;
            // Where ticks take longer than they last, each picture would wait for more of them than the one before.
            // Then time itself goes a little slower.
            if ticks > 1 && started.elapsed().as_secs_f32() > LONGEST {
                self.debt = self.debt.min(dt * 0.5);
            }
        }
        if self.is_paused || speed == 0.0 {
            self.look();
        }
        // Between the last two ticks there is nothing to show while time stands still.
        if self.is_paused { 1.0 } else { self.debt / dt }
    }

    /// How fast the game itself wants time to go.
    pub(crate) fn tempo(&self) -> f32 {
        aero_script::rows::<aero_script::Tempo>(&self.world).1.iter().map(|t| t.speed).reduce(f32::min).unwrap_or(1.0)
    }

    /// Lets the systems put in what belongs to a world that is new or was changed from outside.
    pub fn settle(&mut self) {
        let Self { systems, world, .. } = self;
        systems.iter_mut().for_each(|s| s.edited(world));
        self.is_unseen = true;
    }

    /// Shows what was changed since the last tick, once.
    pub(crate) fn look(&mut self) {
        if !std::mem::replace(&mut self.is_unseen, false) {
            return;
        }
        for i in 0..self.systems.len() {
            let (earlier, rest) = self.systems.split_at_mut(i);
            rest[0].look(&self.world, &Around::after(earlier, &self.pool, self.clock.dt));
        }
    }

    /// For files that changed on the disk.
    pub fn refresh(&mut self) {
        let Self { systems, world, .. } = self;
        if systems.iter_mut().fold(false, |any, s| s.refresh(world) || any) {
            self.folder.invalidate();
            self.stop_recording("a file of the world changed");
        }
    }

    /// Before a picture that must not lack anything.
    pub fn catch_up(&mut self) {
        let around = Around::alone(&self.pool, self.clock.dt);
        self.systems.iter_mut().for_each(|s| s.catch_up(&mut self.world, &around));
        self.look();
    }

    /// So that a crash costs less than half a second of the game.
    pub(crate) fn checkpoint(&mut self) {
        let began = Instant::now();
        self.folder.checkpoint(&self.world, &self.systems);
        self.saves.add("saves", began.elapsed().as_secs_f32() * 1e6);
    }

    pub fn tick(&mut self) {
        self.is_unseen = false;
        self.checkpoint();
        if !self.host_tick() {
            let controls = self.controls();
            if let Some(recorder) = &mut self.recorder {
                recorder.note(&controls, &self.systems);
            }
            self.pass(&[(0, controls)]);
        }
        self.after_tick();
        self.work_slots();
        if let Some((left, reply)) = self.steps {
            self.steps = if left > 1 { Some((left - 1, reply)) } else { None };
            if self.reached(left <= 1, reply) {
                self.steps = None;
            } else if left <= 1 {
                let paused = if self.is_paused { ", paused by a menu" } else { "" };
                let text = format!("tick {}{paused}", self.world.tick);
                self.answer(reply, Ok(text));
            }
        }
    }

    /// Whether an `expect .. within 3s` is over, and tells how it went.
    fn reached(&mut self, is_last: bool, reply: u64) -> bool {
        let Some((goal, since)) = &self.goal else { return false };
        let seconds = self.world.tick.saturating_sub(*since) as f32 / TICKS_PER_SECOND as f32;
        let said = match goal.differs(&self.world) {
            Ok(None) => Ok(format!("yes, after {seconds:.2}s")),
            Ok(Some(_)) if !is_last => return false,
            Ok(Some(why)) => Err(format!("not within {seconds:.2}s: {why}")),
            Err(why) => Err(why),
        };
        self.goal = None;
        self.answer(reply, said);
        true
    }

    pub(crate) fn after_tick(&mut self) {
        self.quit |= self.systems.iter().any(|s| s.quits());
        self.after_play();
    }

    /// One tick, or less if a menu holds time. A replay comes here too, so everything that decides the game is in here.
    pub(crate) fn pass(&mut self, controls: &[(u32, Controls)]) {
        // A game may begin with its menu. What is behind that has to get to its place first: land, figures, the camera.
        const FIRST: u64 = 30;
        self.is_paused = self.world.tick >= FIRST && !self.is_shared() && self.systems.iter().any(|s| s.pauses());
        if !self.is_paused {
            return self.play(controls);
        }
        let around = Around::alone(&self.pool, self.clock.dt);
        for system in &mut self.systems {
            if system.pauses() {
                system.step(&mut self.world, &around);
            } else {
                system.waits(&self.world);
            }
        }
    }

    pub(crate) fn play(&mut self, controls: &[(u32, Controls)]) {
        self.give(controls);
        let is_shared = self.is_shared();
        let Game { world, scripts, systems, clock, log, pool, costs, folder, .. } = self;
        let ray = |ask: &RayAsk| nearest(systems, ask);
        let joint = |world: &World, figure: Entity, name: &str| systems.iter().find_map(|s| s.joint(world, figure, name));
        let began = Instant::now();
        folder.scripts_run(true);
        scripts.run(world, *clock, &mut Side { ray: &ray, joint: &joint, log });
        folder.scripts_run(false);
        costs.resize(systems.len() + 1, Cost::default());
        costs[0].add("scripts", began.elapsed().as_secs_f32() * 1e6);
        for (number, cost) in costs[1..].iter_mut().enumerate() {
            let started = Instant::now();
            let (earlier, rest) = systems.split_at_mut(number);
            let system = &mut rest[0];
            system.step(world, &Around { pool, dt: clock.dt, is_shared, earlier });
            let time = started.elapsed().as_secs_f32() * 1e6;
            cost.add(system.name(), time);
        }
        world.end_tick();
        if log.len() > MOST_LOG {
            log.drain(..MOST_LOG / 2);
        }
    }

    /// From the agent that plays, or else from the person.
    pub(crate) fn controls(&mut self) -> Controls {
        let mut out = self.person;
        // Mouse movement counts once, not again in every tick of a slow frame.
        self.person.look = Vec2::ZERO;
        out.held |= std::mem::take(&mut self.person.pressed);
        if self.playing.is_some() {
            let speed = self.player_speed();
            let playing = self.playing.as_mut().expect("just looked");
            let ears = Ears { seen: &self.seen, heard: &playing.heard, speed };
            let next = playing.pilot.next(&ears).and_then(|controls| {
                for name in playing.pilot.presses() {
                    let done = self.systems.iter_mut().find_map(|s| s.press(&name)).unwrap_or(Err("there is no interface".into()));
                    done.map_err(|why| playing.pilot.ends(why))?;
                }
                Ok(controls)
            });
            match next {
                Ok(controls) => out = controls,
                Err(end) => {
                    let text = self.report(&end);
                    let reply = self.playing.take().map_or(0, |p| p.reply);
                    self.answer(reply, Ok(text));
                    out = Controls::default();
                }
            }
        }
        out
    }

    /// Puts into the world what each player does. Whoever isn't in `all` does nothing.
    fn give(&mut self, all: &[(u32, Controls)]) {
        let Ok(number) = self.world.table_number(Controls::NAME) else { return };
        let table = &mut self.world.tables_mut()[number];
        let stride = std::mem::size_of::<Controls>() / 4;
        if table.is_empty() || table.stride() != stride {
            return;
        }
        for to in table.words_mut().chunks_exact_mut(stride) {
            let (player, down) = (to[7], to[8]);
            let c = all.iter().find(|c| c.0 == player).map_or(Controls::default(), |c| c.1);
            let row = [
                c.walk.x.to_bits(),
                c.walk.y.to_bits(),
                c.look.x.to_bits(),
                c.look.y.to_bits(),
                c.held,
                c.held & !down,
                down & !c.held,
                player,
                c.held,
            ];
            to.copy_from_slice(&row);
        }
    }

    /// What the person at this computer controls.
    pub(crate) fn player(&self) -> Option<aero_world::Entity> {
        aero_script::figure_of(&self.world, self.world.me)
    }

    fn player_speed(&self) -> f32 {
        let Some(player) = self.player() else { return 0.0 };
        let read = |component: &str| match self.world.get(player, component, "velocity") {
            Ok(aero_world::Value::Vec3(v)) => Some((v.x * v.x + v.z * v.z).sqrt()),
            _ => None,
        };
        // A game that moves things in its own way can't get stuck as far as we know.
        read("walker").or_else(|| read("body")).unwrap_or(1.0)
    }

    /// Notes which events of this tick the player can notice.
    fn after_play(&mut self) {
        // Without a player there are still the ears of the camera.
        let player = self.player();
        let Some(playing) = &mut self.playing else { return };
        playing.heard.clear();
        let own = |e: &&aero_world::Event| player.is_some_and(|p| e.source == p || e.target == p);
        playing.heard.extend(self.world.events.last().iter().filter(own).map(|e| self.world.texts.get(e.kind).to_string()));
        for system in &self.systems {
            system.heard(&self.world, &mut playing.heard);
        }
        // What was in view a moment ago and isn't there any more: a coin that was taken, a crate that broke.
        for one in self.seen.iter().filter(|s| self.world.lookup(&s.name).is_none()) {
            playing.heard.push(format!("{} gone", one.name));
        }
        // Only the last place of each sound, or a walk past a stream would fill the report.
        for what in &playing.heard {
            let name = |s: &String| s.split(' ').next().unwrap_or("").to_string();
            match playing.all_heard.iter_mut().find(|old| name(old) == name(what)) {
                Some(old) => old.clone_from(what),
                None => playing.all_heard.push(what.clone()),
            }
        }
    }

    /// Whether anything goes on that nobody has to ask for again: steps, a new build on trial, a recording, or others who
    /// play along.
    pub fn is_busy(&self) -> bool {
        self.playing.is_some()
            || self.hurries
            || self.input_asked.is_some()
            || self.steps.is_some()
            || self.swapping.is_some()
            || !self.swap_queue.is_empty()
            || self.recorder.is_some()
            || self.together.is_some()
    }

    /// Whether an agent plays or time runs step by step, so that somebody wants to see it soon.
    pub fn is_played(&self) -> bool {
        self.playing.is_some()
    }

    /// Whether that somebody goes by what is on the screen now.
    pub fn needs_eyes(&self) -> bool {
        self.playing.is_some() && self.blind == 0
    }

    /// Later than the command that asked for it.
    pub fn answer(&mut self, reply: u64, text: Result<String>) {
        self.answers.push((reply, text));
    }

    /// Replies for `Desk::answer`.
    pub fn take_answers(&mut self) -> Vec<(u64, Result<String>)> {
        std::mem::take(&mut self.answers)
    }

    pub(crate) fn promise(&mut self) -> u64 {
        self.next_reply += 1;
        self.next_reply
    }

    /// Swaps the code if its trial has ended well, then starts the next queued swap if any.
    fn finish_swap(&mut self) {
        if let Some(swapping) = &mut self.swapping {
            let verdict = swapping.trial.verdict();
            if verdict == Verdict::Running {
                return;
            }
            let Some(Swapping { reply, modules, .. }) = self.swapping.take() else { return };
            let names: Vec<&str> = modules.iter().map(|(n, _)| n.as_str()).collect();
            let done = match verdict {
                Verdict::Bad(why) => Err(format!("{} was not swapped: {why}. The old code still runs", names.join(", "))),
                _ => self.open_modules(&modules),
            };
            self.answer(reply, done);
        }
        while self.swapping.is_none() {
            let Some(QueuedSwap { reply, modules }) = self.swap_queue.pop_front() else { break };
            if let Some((_, path)) = modules.iter().find(|(_, p)| self.paths.iter().any(|old| old.1 == *p)) {
                self.answer(reply, Err(format!("{path} runs already. A new build needs a new file name")));
                continue;
            }
            match Trial::start_batch(&self.world, &self.scripts.modules(), &modules, self.clock, 2 * TICKS_PER_SECOND) {
                Ok(trial) => self.swapping = Some(Swapping { reply, modules, trial }),
                Err(why) => self.answer(reply, Err(why)),
            }
        }
    }

    /// The modules that a game begins with, also after a crash. Gives a line for each.
    pub fn begin_modules(&mut self, modules: &[(String, String)]) -> Result<Vec<String>> {
        let said = self.put_modules(modules)?;
        self.folder.began(&self.paths);
        Ok(said)
    }

    /// Loads a shared object without a trial.
    pub fn open_module(&mut self, name: &str, path: &str) -> Result<String> {
        self.open_modules(&[(name.into(), path.into())])
    }

    /// Loads one or more shared objects together without a trial.
    pub fn open_modules(&mut self, modules: &[(String, String)]) -> Result<String> {
        let said = self.put_modules(modules)?;
        self.folder.swapped(&self.paths);
        Ok(said.join("; "))
    }

    fn put_modules(&mut self, modules: &[(String, String)]) -> Result<Vec<String>> {
        let mut opened = Vec::with_capacity(modules.len());
        for (name, path) in modules {
            opened.push(Module::open(name, path)?);
        }
        let swaps = self.scripts.put_batch(&mut self.world, opened)?;
        for (name, path) in modules {
            if let Some(slot) = self.paths.iter_mut().find(|p| p.0 == *name) {
                slot.1 = path.clone();
            } else {
                self.paths.push((name.clone(), path.clone()));
            }
        }
        self.folder.invalidate();
        self.stop_recording("the code changed");
        let mut lines = Vec::with_capacity(swaps.len());
        for (name, swap) in swaps {
            let mut text = format!("{name} {}", if swap.is_new { "runs" } else { "swapped" });
            if !swap.changed.is_empty() {
                text += &format!(", new fields in {}", swap.changed.join(" "));
            }
            lines.push(text);
        }
        Ok(lines)
    }
}
