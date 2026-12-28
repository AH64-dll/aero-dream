//! The child publishes recovery snapshots in shared memory and keeps a slower disk fallback.
//! If it crashes, the parent starts another one from the last save, with the scripts that ran before the last swap
//! if that was recent. If it goes on crashing, time stands still in the next one, so that somebody can repair it.
use crate::checkpoint::{Checkpoint, Turns};
use crate::game::System;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use crate::{slots, Result};
use aero_host::{Child, Ended};
use aero_world::World;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where a running game keeps saves, recordings and pictures.
#[derive(Clone)]
pub struct Folder {
    path: PathBuf,
    kept: Instant,
    memory: Option<Arc<Mutex<Checkpoint>>>,
    turns: Option<Turns>,
    /// A thread is writing the last checkpoint to the disk.
    writes: Arc<AtomicBool>,
    saved: Option<(u64, Instant)>,
    scratch: Vec<u8>,
    /// Tests and shipped games keep nothing.
    is_on: bool,
}

const EVERY: Duration = Duration::from_secs(5);
/// A crash this soon after a swap is blamed on the new code.
const SUSPICIOUS: Duration = Duration::from_secs(60);
/// Crashes within `LATELY` after which time stands still, and after which the game stays closed.
const STANDS: usize = 3;
const CLOSES: usize = 10;
const LATELY: Duration = Duration::from_secs(30);
/// Scripts that take longer for one tick will never end. It is what a game with a debugger needs `--no-guard` for.
const HANGS: Duration = Duration::from_secs(10);
/// What an alarm would send.
const HUNG: i32 = 14;
const LAST: &str = "last.save";
const MODULES: &str = "modules";
const BEFORE: &str = "modules.before";

impl Folder {
    pub fn new(path: &Path, is_on: bool) -> Result<Folder> {
        std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let memory = if is_on {
            Some(Arc::new(Mutex::new(shared().map_err(|e| format!("supervisor memory: {e}"))?)))
        } else {
            None
        };
        let turns = memory.as_ref().map(Turns::of);
        Ok(Folder { path: path.into(), kept: Instant::now(), is_on, memory, turns, writes: Default::default(), scratch: Vec::new(), saved: None })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Names come from agents, so they can't lead out of the folder.
    pub fn file(&self, name: &str) -> Result<PathBuf> {
        let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if name.is_empty() || name.len() > 80 || name.starts_with('.') || !name.chars().all(is_good) {
            return Err(format!("'{name}' isn't a good name: use letters, digits, - and _"));
        }
        Ok(self.path.join(name))
    }

    /// Replace the visible file only once the complete write has succeeded.
    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let to = self.file(name)?;
        let part = self.path.join(format!("{name}.part"));
        // Without the sync, a power cut can leave the new name with nothing behind it.
        let whole = |to: &Path| {
            let mut file = std::fs::File::create(to)?;
            std::io::Write::write_all(&mut file, bytes)?;
            file.sync_all()
        };
        let done = whole(&part).and_then(|_| std::fs::rename(&part, &to));
        done.map_err(|e| format!("{}: {e}", to.display()))
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        std::fs::read(self.file(name)?).map_err(|_| {
            let mut all: Vec<String> = std::fs::read_dir(&self.path)
                .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
                .unwrap_or_default();
            all.sort();
            format!("no '{name}'. There are: {}", all.join(" "))
        })
    }

    /// Called at tick boundaries, including in accelerated step mode.
    pub(crate) fn checkpoint(&mut self, world: &World, systems: &[Box<dyn System>]) {
        let Some(memory) = &self.memory else { return };
        if let Some((tick, when)) = self.saved {
            if world.tick.wrapping_sub(tick) < 15 && when.elapsed() < Duration::from_millis(400) {
                return;
            }
        }
        // While `keep` copies the last one, the game goes on, and the next tick tries again.
        let Ok(mut memory) = memory.try_lock() else { return };
        self.saved = Some((world.tick, Instant::now()));
        if let Err(e) = memory.publish(world, systems, &mut self.scratch) {
            eprintln!("cannot publish rescue checkpoint: {e}");
        }
    }

    pub(crate) fn scripts_run(&self, run: bool) {
        if let Some(turns) = &self.turns {
            turns.scripts_run(run);
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.saved = None;
    }

    /// Now and then, from the main loop. Another thread takes the last checkpoint and writes the file.
    pub(crate) fn keep(&mut self) {
        if self.kept.elapsed() < EVERY {
            return;
        }
        let Some(memory) = self.memory.clone() else { return };
        self.kept = Instant::now();
        // A slow disk may still be busy with the one before.
        if self.writes.swap(true, Ordering::Acquire) {
            return;
        }
        // It isn't needed there, and it is large.
        let scratch = std::mem::take(&mut self.scratch);
        let folder = self.clone();
        self.scratch = scratch;
        std::thread::spawn(move || {
            let last = memory.lock().map_err(|e| e.to_string()).and_then(|m| m.latest().map_err(|e| e.to_string()));
            if let Ok(game) = last {
                // If the disk is full, the game goes on without a new save.
                let _ = folder.write(LAST, &slots::pack(&Default::default(), &game));
            }
            folder.writes.store(false, Ordering::Release);
        });
    }

    /// The code that a game begins with, also after a crash. There is none from before it to go back to.
    pub(crate) fn began(&self, paths: &[(String, String)]) {
        self.swapped(paths);
        if self.is_on {
            let _ = std::fs::remove_file(self.path.join(BEFORE));
        }
    }

    pub(crate) fn swapped(&self, paths: &[(String, String)]) {
        if !self.is_on {
            return;
        }
        if let Ok(old) = self.read(MODULES) {
            let _ = self.write(BEFORE, &old);
        }
        let text: String = paths.iter().map(|(name, path)| format!("{name}\t{path}\n")).collect();
        let _ = self.write(MODULES, text.as_bytes());
    }

    fn modules(&self, name: &str) -> Vec<(String, String)> {
        let text = self.read(name).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
        text.lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn was_swapped_lately(&self) -> bool {
        let changed = std::fs::metadata(self.path.join(MODULES)).and_then(|m| m.modified());
        changed.is_ok_and(|t| t.elapsed().is_ok_and(|age| age < SUSPICIOUS))
    }
}

/// How a game begins after a crash.
#[derive(Clone, Debug, PartialEq)]
pub struct After {
    pub why: String,
    pub save: Option<Vec<u8>>,
    pub modules: Vec<(String, String)>,
    /// It crashed again and again, so time shouldn't go on by itself.
    pub stands_still: bool,
}

/// Why the last game ended, which the next one needs to know.
struct Crash {
    signal: i32,
    /// It came soon after a swap, so the code from before that swap runs again.
    blames_code: bool,
    stands_still: bool,
}

impl Crash {
    fn recover(&self, folder: &Folder) -> After {
        let what = match self.signal {
            HUNG => format!("the game crashed: its code took more than {} s for one tick. It", HANGS.as_secs()),
            n => format!("the game crashed (signal {n}) and"),
        };
        let mut why = format!("{what} goes on from its last save");
        if self.blames_code {
            why += ", with the code from before the last swap";
        }
        if self.stands_still {
            why += &format!(". It crashed {STANDS} times in a short time, so time stands still. ");
            why += "Repair the code or the world, then: pace real";
        }
        eprintln!("{why}");
        let modules = folder.modules(if self.blames_code { BEFORE } else { MODULES });
        let save = folder.memory.as_ref().and_then(|m| m.lock().ok()?.latest().ok()).or_else(|| slots::unpack(&folder.read(LAST).ok()?).ok().map(|g| g.1));
        After { why, save, modules, stands_still: self.stands_still }
    }
}

/// A supervised game on Windows opens the memory of its supervisor.
fn shared() -> std::io::Result<Checkpoint> {
    #[cfg(windows)]
    if let Some((handle, _)) = told() {
        return Checkpoint::inherited(handle);
    }
    Checkpoint::new()
}

/// `HANDLE`, or `HANDLE SIGNAL BLAMES_CODE STANDS_STILL` after a crash.
#[cfg(windows)]
fn told() -> Option<(usize, Option<Crash>)> {
    let mut words = aero_host::supervised()?.split(' ');
    let handle = words.next()?.parse().ok()?;
    let crash = words.next().and_then(|n| n.parse().ok());
    let (blames_code, stands_still) = (words.next() == Some("true"), words.next() == Some("true"));
    Some((handle, crash.map(|signal| Crash { signal, blames_code, stands_still })))
}

/// Linux forks this program. The copy plays and never returns from here.
#[cfg(unix)]
fn start(folder: &Folder, crash: Option<Crash>, play: &impl Fn(Option<After>) -> i32) -> Result<Child> {
    let after = crash.map(|c| c.recover(folder));
    Child::start(0, || play(after))
}

/// Windows starts this program again, which comes to `guard` too and plays there.
#[cfg(windows)]
fn start(folder: &Folder, crash: Option<Crash>, _: &impl Fn(Option<After>) -> i32) -> Result<Child> {
    let memory = folder.memory.as_ref().ok_or("a folder that keeps nothing can't be guarded")?;
    let handle = memory.lock().map_err(|e| e.to_string())?.handle();
    Child::game(&match crash {
        Some(c) => format!("{handle} {} {} {}", c.signal, c.blames_code, c.stands_still),
        None => handle.to_string(),
    })
}

/// What a crash looked like from outside.
fn told_by(signal: i32) -> String {
    match signal {
        HUNG => format!("the game's code took more than {} s for one tick", HANGS.as_secs()),
        4 => "the game crashed: the processor doesn't know an instruction. The engine needs AVX2".into(),
        6 => "the game crashed: something that must never happen did".into(),
        7 | 11 => "the game crashed: it used memory that isn't its own, or ran out of stack".into(),
        n => format!("the game crashed (signal {n})"),
    }
}

/// Waits for the game's end, and ends it if its scripts don't come back.
fn watch(child: &mut Child, folder: &Folder) -> Ended {
    const NAP: Duration = Duration::from_millis(10);
    let (mut same, mut stuck, mut last) = (None, Duration::ZERO, Instant::now());
    loop {
        match child.ended() {
            Ended::Not => std::thread::sleep(NAP),
            end => return end,
        }
        // The whole computer may have slept, and that isn't the game's fault.
        let passed = last.elapsed().min(NAP * 10);
        last = Instant::now();
        let now = folder.turns.as_ref().and_then(|t| t.running_scripts());
        stuck = if now.is_some() && now == same { stuck + passed } else { Duration::ZERO };
        same = now;
        if stuck > HANGS {
            // The next one replaces it, and that ends it.
            return Ended::Signal(HUNG);
        }
    }
}

/// Runs the game in a child, again and again as long as it crashes. `play` gets `None` the first time.
/// Call it before anything starts a thread or opens the GPU. On Windows everything in `main` before this call
/// happens in the child once more.
pub fn guard(folder: &Folder, play: impl Fn(Option<After>) -> i32) -> i32 {
    #[cfg(windows)]
    if let Some((_, crash)) = told() {
        return play(crash.map(|c| c.recover(folder)));
    }
    for name in [LAST, MODULES, BEFORE] {
        let _ = std::fs::remove_file(folder.path.join(name));
    }
    let mut crash = None;
    let mut crashes: Vec<Instant> = Vec::new();
    loop {
        let mut child = match start(folder, crash.take(), &play) {
            Ok(child) => child,
            Err(why) => {
                eprintln!("{why}");
                return 1;
            }
        };
        let signal = match watch(&mut child, folder) {
            Ended::Code(code) => return code,
            // Somebody wanted it to end.
            Ended::Signal(n @ (1 | 2 | 9 | 15)) => return 128 + n,
            Ended::Signal(n) => n,
            Ended::Not => continue,
        };
        crate::crash::report(folder, &told_by(signal));
        crashes.retain(|c| c.elapsed() < LATELY);
        crashes.push(Instant::now());
        if crashes.len() >= CLOSES {
            eprintln!("the game crashed {CLOSES} times in {} s, so it stays closed", LATELY.as_secs());
            return 128 + signal;
        }
        let blames_code = folder.was_swapped_lately() && folder.read(BEFORE).is_ok();
        crash = Some(Crash { signal, blames_code, stands_still: crashes.len() >= STANDS });
    }
}
