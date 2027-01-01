//! Tries a new module in a copy of the program, while the game goes on.
use crate::child::Child;
use crate::scripts::{Clock, Scripts, Side};
use crate::{Ended, Module, Result};
use aero_world::{Kind, World};

#[derive(Debug, PartialEq, Clone)]
pub enum Verdict {
    /// Ask again in a later frame.
    Running,
    Good,
    /// Why the module must not be used.
    Bad(String),
}

pub struct Trial {
    child: Child,
    seconds: u32,
}

const NOT_LOADED: i32 = 10;
const NOT_FINITE: i32 = 11;
const SECONDS: u32 = 5;

impl Trial {
    /// The copy shares memory with the game until one of them writes, so even a large world starts in about a
    /// millisecond. It runs only scripts, no physics: the copy has no worker threads.
    pub fn start(world: &World, modules: &[Module], name: &str, path: &str, clock: Clock, ticks: u32) -> Result<Trial> {
        Self::start_batch(world, modules, &[(name.into(), path.into())], clock, ticks)
    }

    /// Tries one or more new modules together in a copy of the program.
    #[cfg(unix)]
    pub fn start_batch(world: &World, modules: &[Module], incoming: &[(String, String)], clock: Clock, ticks: u32) -> Result<Trial> {
        let incoming = incoming.to_vec();
        let child = Child::start(SECONDS, || {
            let others: Vec<Module> = modules.iter().filter(|m| !incoming.iter().any(|(n, _)| n == &m.name)).cloned().collect();
            attempt(world.clone(), others, &incoming, clock, ticks)
        })?;
        Ok(Trial { child, seconds: SECONDS })
    }

    /// The copy gets the world through a pipe, and loads the other shared objects again. Modules that are linked
    /// into the program don't take part: the copy ends before the program could add them.
    #[cfg(windows)]
    pub fn start_batch(world: &World, modules: &[Module], incoming: &[(String, String)], clock: Clock, ticks: u32) -> Result<Trial> {
        if !remote::is_ready() {
            return Err("this program can't try scripts: its main must call aero_host::begin() first".into());
        }
        let child = remote::start(world, modules, incoming, clock, ticks)?;
        Ok(Trial { child, seconds: SECONDS })
    }

    /// Doesn't wait.
    pub fn verdict(&mut self) -> Verdict {
        let why = match self.child.ended() {
            Ended::Not => return Verdict::Running,
            Ended::Code(0) => return Verdict::Good,
            Ended::Code(NOT_LOADED) => "it can't be loaded".into(),
            Ended::Code(NOT_FINITE) => "it wrote a number that isn't finite, such as 0/0".into(),
            Ended::Code(n) => format!("it ended the program with code {n}"),
            Ended::Signal(14) => format!("it hangs: no answer after {} s", self.seconds),
            Ended::Signal(4 | 6) => "it panicked. The message is in the program's output".into(),
            Ended::Signal(11) => "it touched memory that isn't its own".into(),
            Ended::Signal(n) => format!("it was stopped by signal {n}"),
        };
        Verdict::Bad(why)
    }
}

/// Call it first in `main`. On Windows a trial starts this program again, and that second program ends in here.
/// `aero_app::run` calls it too.
pub fn begin() {
    #[cfg(windows)]
    remote::begin();
}

/// The part that runs in the copy. Gives its exit code.
fn attempt(mut world: World, others: Vec<Module>, incoming: &[(String, String)], clock: Clock, ticks: u32) -> i32 {
    let mut scripts = Scripts::new();
    for module in others {
        if scripts.put(&mut world, module).is_err() {
            return NOT_LOADED;
        }
    }
    let mut opened = Vec::with_capacity(incoming.len());
    for (name, path) in incoming {
        let Ok(module) = Module::open(name, path) else { return NOT_LOADED };
        opened.push(module);
    }
    if scripts.put_batch(&mut world, opened).is_err() {
        return NOT_LOADED;
    }
    let was_finite = is_finite(&world);
    for _ in 0..ticks {
        let mut log = Vec::new();
        scripts.run(&mut world, clock, &mut Side { ray: &|_| None, joint: &|_, _, _| None, log: &mut log });
        world.end_tick();
    }
    if was_finite && !is_finite(&world) { NOT_FINITE } else { 0 }
}

/// No float anywhere is infinite or not a number.
fn is_finite(world: &World) -> bool {
    world.tables().iter().all(|table| {
        let stride = table.stride();
        let floats: Vec<usize> = table
            .schema()
            .fields
            .iter()
            .filter(|f| matches!(f.kind, Kind::F32 | Kind::Vec2 | Kind::Vec3 | Kind::Vec4 | Kind::Quat))
            .flat_map(|f| (0..f.kind.size() as usize / 4).map(move |i| f.offset as usize / 4 + i))
            .collect();
        stride == 0
            || table.words().chunks_exact(stride).all(|row| floats.iter().all(|i| f32::from_bits(row[*i]).is_finite()))
    })
}

/// Sends a trial to a second program: one line of text for each value, then the saved world.
#[cfg(windows)]
mod remote {
    use super::*;
    use std::io::Read;
    use std::sync::atomic::{AtomicBool, Ordering};

    const TRIAL: &str = "AERO_TRIAL";
    static READY: AtomicBool = AtomicBool::new(false);

    pub fn is_ready() -> bool {
        READY.load(Ordering::Relaxed)
    }

    pub fn begin() {
        crate::child::prepare();
        if std::env::var_os(TRIAL).is_some() {
            let mut bytes = Vec::new();
            let code = match std::io::stdin().lock().read_to_end(&mut bytes) {
                Ok(_) => answer(&bytes).unwrap_or(NOT_LOADED),
                Err(_) => NOT_LOADED,
            };
            std::process::exit(code);
        }
        READY.store(true, Ordering::Relaxed);
    }

    pub fn start(world: &World, modules: &[Module], incoming: &[(String, String)], clock: Clock, ticks: u32) -> Result<Child> {
        let mut head = format!("{ticks}\n{}\n{}\n{}\n", clock.dt.to_bits(), clock.seed, incoming.len());
        for (name, path) in incoming {
            head += &format!("{name}\n{path}\n");
        }
        let mut kept = 0;
        for module in modules.iter().filter(|m| !incoming.iter().any(|(n, _)| n == &m.name)) {
            if let Some(path) = &module.path {
                head += &format!("{}\n{path}\n", module.name);
                kept += 1;
            }
        }
        // An empty line ends the head, so no name or path may break a line.
        let lines = 4 + 2 * (incoming.len() + kept);
        if head.lines().count() != lines || head.lines().any(str::is_empty) {
            return Err("a module's name or path is empty or has a line break".into());
        }
        head.push('\n');
        // Copying the tables is much faster than saving them, so the game waits only for the copy.
        let world = world.clone();
        let input = move || {
            let mut bytes = head.into_bytes();
            world.append_save(&mut bytes);
            bytes
        };
        Child::again(SECONDS, (TRIAL, "1"), Some(Box::new(input)))
    }

    fn answer(bytes: &[u8]) -> Option<i32> {
        let end = bytes.windows(2).position(|w| w == b"\n\n")?;
        let mut lines = std::str::from_utf8(&bytes[..end]).ok()?.lines();
        let ticks = lines.next()?.parse().ok()?;
        let dt = f32::from_bits(lines.next()?.parse().ok()?);
        let seed = lines.next()?.parse().ok()?;
        let count: usize = lines.next()?.parse().ok()?;
        let mut incoming = Vec::with_capacity(count);
        for _ in 0..count {
            incoming.push((lines.next()?.to_string(), lines.next()?.to_string()));
        }
        let mut others = Vec::new();
        while let Some(other) = lines.next() {
            others.push(Module::open(other, lines.next()?).ok()?);
        }
        let world = World::load(&bytes[end + 2..]).ok()?;
        Some(attempt(world, others, &incoming, Clock { dt, seed }, ticks))
    }
}
