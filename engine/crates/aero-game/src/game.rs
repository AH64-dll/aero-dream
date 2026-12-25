use crate::record::Recorder;
use crate::rescue::Folder;
use crate::Result;
use aero_host::{Clock, Module, Scripts, Side, Trial, Verdict};
use aero_jobs::Pool;
use aero_live::{Ears, Pilot, Seen};
use aero_math::Vec2;
use aero_script::abi::{RayAsk, RayHit};
use aero_script::{rows, rows_mut, Component, Controls, Look};
use aero_world::World;
use std::time::Instant;

/// A part of the engine that works on the world in every tick, such as physics.
pub trait System {
    fn name(&self) -> &'static str;
    /// Comes before the scripts of a tick, for those that take something away from them.
    fn before(&mut self, _world: &mut World, _dt: f32) {}
    fn step(&mut self, world: &mut World, around: &Around);
    /// What it remembers besides the world, so that a loaded game goes on exactly as the saved one did.
    fn save(&self) -> Vec<u8> {
        Vec::new()
    }
    fn load(&mut self, _world: &World, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }
    fn ray(&self, _ask: &RayAsk) -> Option<RayHit> {
        None
    }
    /// What the player heard in this tick, such as `footstep behind`.
    fn heard(&self, _world: &World, _out: &mut Vec<String>) {}
    /// What went wrong since the last call, for the log. Each thing once, not in every tick.
    fn troubles(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// What a system may use besides the world.
pub struct Around<'a> {
    pub pool: &'a Pool,
    pub dt: f32,
    /// Those that came before in this tick.
    earlier: &'a [Box<dyn System>],
}

impl<'a> Around<'a> {
    pub fn alone(pool: &'a Pool, dt: f32) -> Around<'a> {
        Around { pool, dt, earlier: &[] }
    }

    pub fn after(earlier: &'a [Box<dyn System>], pool: &'a Pool, dt: f32) -> Around<'a> {
        Around { pool, dt, earlier }
    }

    /// Against the things as they are in this tick.
    pub fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        self.earlier.iter().find_map(|s| s.ray(ask))
    }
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
    pub width: u32,
    /// Writes the names of things into the picture.
    pub names: bool,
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
    pub name: String,
    pub path: String,
    pub trial: Trial,
}

pub struct Game {
    pub world: World,
    pub scripts: Scripts,
    pub(crate) systems: Vec<Box<dyn System>>,
    pub(crate) pool: Pool,
    pub clock: Clock,
    pub pace: Pace,
    /// Seconds that real time is ahead of the game.
    debt: f32,
    /// What a person does. The app sets it, and adds to `pressed` what went down since the last tick, so that a tap
    /// between two ticks isn't lost. What scripts get as `pressed` and `released` is worked out here.
    pub person: Controls,
    held: u32,
    /// What the player's view shows. The app sets it after each picture.
    pub seen: Vec<Seen>,
    pub log: Vec<String>,
    pub shots: Vec<Shot>,
    pub(crate) playing: Option<Playing>,
    pub(crate) swapping: Option<Swapping>,
    /// Ticks that a `step` still has to run, and whom to tell.
    pub(crate) steps: Option<(u32, u64)>,
    pub(crate) answers: Vec<(u64, Result<String>)>,
    pub(crate) next_reply: u64,
    pub(crate) recorder: Option<Recorder>,
    pub(crate) folder: Folder,
    pub(crate) paths: Vec<(String, String)>,
    pub(crate) costs: Vec<(String, f32)>,
    /// What the last pictures cost. The app sets it, and `perf` shows it.
    pub pictures: String,
    pub quit: bool,
    /// The file whose commands build the first world.
    pub start: std::path::PathBuf,
}

pub const TICKS_PER_SECOND: u32 = 60;
const MOST_LOG: usize = 2000;

impl Game {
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
            debt: 0.0,
            person: Controls::default(),
            held: 0,
            seen: Vec::new(),
            log: Vec::new(),
            shots: Vec::new(),
            playing: None,
            swapping: None,
            steps: None,
            answers: Vec::new(),
            next_reply: 1,
            recorder: None,
            folder,
            paths: Vec::new(),
            costs: Vec::new(),
            pictures: String::new(),
            quit: false,
            start: std::path::PathBuf::new(),
        })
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
        self.folder.keep(&self.world, &self.systems, &self.paths);
        let dt = self.clock.dt;
        if self.pace == Pace::Step {
            self.debt = 0.0;
            // As many as fit into a frame, so that an agent doesn't wait for real time.
            let started = Instant::now();
            let mut ticks = 0;
            while (self.steps.is_some() || self.playing.is_some()) && started.elapsed().as_millis() < 12 {
                self.tick();
                after(&self.world);
                ticks += 1;
                // Who plays has to look at the screen now and then.
                if self.playing.is_some() && ticks >= 4 {
                    break;
                }
            }
            return 1.0;
        }
        let Pace::Flow(speed) = self.pace else { return 1.0 };
        // The game can slow its own time down, on top of what somebody outside chose.
        let speed = speed * rows::<Look>(&self.world).1.first().map_or(1.0, |look| look.pace);
        // After a long pause the game goes on from where it was, instead of racing to catch up.
        self.debt = (self.debt + seconds.max(0.0) * speed).min(dt * 4.0);
        while self.debt >= dt {
            self.debt -= dt;
            self.tick();
            after(&self.world);
        }
        self.debt / dt
    }

    pub fn tick(&mut self) {
        self.folder.checkpoint(&self.world, &self.systems);
        let controls = self.controls();
        if let Some(recorder) = &mut self.recorder {
            recorder.note(&controls);
        }
        self.play(controls);
        self.after_play();
        if let Some((left, reply)) = self.steps {
            self.steps = if left > 1 { Some((left - 1, reply)) } else { None };
            if left <= 1 {
                let text = format!("tick {}", self.world.tick);
                self.answer(reply, Ok(text));
            }
        }
    }

    /// One tick with these controls. A replay comes here too, so everything that decides the game is in here.
    pub(crate) fn play(&mut self, controls: Controls) {
        self.give(controls);
        let Game { world, scripts, systems, clock, log, pool, costs, folder, .. } = self;
        systems.iter_mut().for_each(|s| s.before(world, clock.dt));
        let ray = |ask: &RayAsk| systems.iter().find_map(|s| s.ray(ask));
        folder.scripts_run(true);
        scripts.run(world, *clock, &mut Side { ray: &ray, log });
        folder.scripts_run(false);
        costs.resize(systems.len(), (String::new(), 0.0));
        for (number, cost) in costs.iter_mut().enumerate() {
            let started = Instant::now();
            let (earlier, rest) = systems.split_at_mut(number);
            let system = &mut rest[0];
            system.step(world, &Around { pool, dt: clock.dt, earlier });
            let time = started.elapsed().as_secs_f32() * 1e6;
            *cost = (system.name().to_string(), if cost.1 == 0.0 { time } else { cost.1 * 0.95 + time * 0.05 });
        }
        calm_down(world);
        world.end_tick();
        log.extend(systems.iter_mut().flat_map(|s| s.troubles()).map(|t| format!("WARNING {t}")));
        if log.len() > MOST_LOG {
            log.drain(..MOST_LOG / 2);
        }
    }

    /// From the agent that plays, or else from the person.
    fn controls(&mut self) -> Controls {
        let mut out = self.person;
        // Mouse movement counts once, not again in every tick of a slow frame.
        self.person.look = Vec2::ZERO;
        out.held |= std::mem::take(&mut self.person.pressed);
        if self.playing.is_some() {
            let speed = self.player_speed();
            let playing = self.playing.as_mut().expect("just looked");
            let ears = Ears { seen: &self.seen, heard: &playing.heard, speed };
            match playing.pilot.next(&ears) {
                Ok(controls) => out = controls,
                Err(end) => {
                    let text = self.report(&end);
                    let reply = self.playing.take().map_or(0, |p| p.reply);
                    self.answer(reply, Ok(text));
                    out = Controls::default();
                }
            }
        }
        out.pressed = out.held & !self.held;
        out.released = self.held & !out.held;
        self.held = out.held;
        out
    }

    fn give(&mut self, controls: Controls) {
        let Ok(number) = self.world.table_number(Controls::NAME) else { return };
        let table = &mut self.world.tables_mut()[number];
        if table.is_empty() {
            return;
        }
        let row = [
            controls.walk.x.to_bits(),
            controls.walk.y.to_bits(),
            controls.look.x.to_bits(),
            controls.look.y.to_bits(),
            controls.held,
            controls.pressed,
            controls.released,
            controls.pointer.x.to_bits(),
            controls.pointer.y.to_bits(),
        ];
        let stride = table.stride();
        for to in table.words_mut().chunks_exact_mut(stride) {
            to.copy_from_slice(&row);
        }
    }

    pub(crate) fn player(&self) -> Option<aero_world::Entity> {
        let table = self.world.table(Controls::NAME).ok()?;
        table.entities().first().and_then(|e| self.world.entity(*e))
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
        let Some(player) = self.player() else { return };
        let Some(playing) = &mut self.playing else { return };
        playing.heard.clear();
        let own = |e: &&aero_world::Event| e.source == player || e.target == player;
        playing.heard.extend(self.world.events.last().iter().filter(own).map(|e| self.world.texts.get(e.kind).to_string()));
        for system in &self.systems {
            system.heard(&self.world, &mut playing.heard);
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

    /// Whether an agent plays or time runs step by step, so that somebody wants to see it soon.
    pub fn is_played(&self) -> bool {
        self.playing.is_some()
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

    /// Swaps the code if its trial has ended well.
    fn finish_swap(&mut self) {
        let Some(swapping) = &mut self.swapping else { return };
        let verdict = swapping.trial.verdict();
        if verdict == Verdict::Running {
            return;
        }
        let Some(Swapping { reply, name, path, .. }) = self.swapping.take() else { return };
        let done = match verdict {
            Verdict::Bad(why) => Err(format!("{name} was not swapped: {why}. The old code still runs")),
            _ => self.open_module(&name, &path),
        };
        self.answer(reply, done);
    }

    /// The modules that a game begins with, also after a crash. Gives a line for each.
    pub fn begin_modules(&mut self, modules: &[(String, String)]) -> Result<Vec<String>> {
        let said = modules.iter().map(|(name, path)| self.put_module(name, path)).collect::<Result<_>>()?;
        self.folder.began(&self.paths);
        Ok(said)
    }

    /// Loads a shared object without a trial.
    pub fn open_module(&mut self, name: &str, path: &str) -> Result<String> {
        let said = self.put_module(name, path)?;
        self.folder.swapped(&self.paths);
        Ok(said)
    }

    fn put_module(&mut self, name: &str, path: &str) -> Result<String> {
        let swap = self.scripts.put(&mut self.world, Module::open(name, path)?)?;
        self.paths.retain(|p| p.0 != name);
        self.paths.push((name.into(), path.into()));
        self.folder.invalidate();
        self.stop_recording("the code changed");
        let mut text = format!("{name} {}", if swap.is_new { "runs" } else { "swapped" });
        if !swap.changed.is_empty() {
            text += &format!(", new fields in {}", swap.changed.join(" "));
        }
        Ok(text)
    }
}

/// How much of the camera's shaking is left after a tick: a full one is over after a second.
const SHAKE_LEFT: f32 = 0.94;

/// Lets the shaking of the camera die away. It is part of the world, so that a replay shakes in the same way.
fn calm_down(world: &mut World) {
    // Asked first, since writing to a table tells everybody that it has changed.
    if rows::<Look>(world).1.iter().all(|look| look.shake == 0.0) {
        return;
    }
    for look in rows_mut::<Look>(world) {
        look.shake = if look.shake < 0.02 { 0.0 } else { look.shake * SHAKE_LEFT };
    }
}
