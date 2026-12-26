//! The child publishes recovery snapshots in shared memory and keeps a slower disk fallback.
//! If it crashes, the parent starts another one from the last save, with the scripts that ran before the last swap
//! if that was recent.
use crate::checkpoint::Checkpoint;
use crate::game::System;
use std::sync::{Arc, Mutex};
use crate::{save, slots, Result};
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
    saved: Option<(u64, Instant)>,
    scratch: Vec<u8>,
    /// Tests and shipped games keep nothing.
    is_on: bool,
}

const EVERY: Duration = Duration::from_secs(5);
/// A crash this soon after a swap is blamed on the new code.
const SUSPICIOUS: Duration = Duration::from_secs(60);
const LAST: &str = "last.save";
const MODULES: &str = "modules";
const BEFORE: &str = "modules.before";

impl Folder {
    pub fn new(path: &Path, is_on: bool) -> Result<Folder> {
        std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let memory = if is_on {
            Some(Arc::new(Mutex::new(Checkpoint::new().map_err(|e| format!("supervisor memory: {e}"))?)))
        } else {
            None
        };
        Ok(Folder { path: path.into(), kept: Instant::now(), is_on, memory, scratch: Vec::new(), saved: None })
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
        self.saved = Some((world.tick, Instant::now()));
        if let Err(e) = memory.lock().unwrap().publish(world, systems, &mut self.scratch) {
            eprintln!("cannot publish rescue checkpoint: {e}");
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.saved = None;
    }

    /// Now and then, from the main loop. Another thread writes the file.
    pub(crate) fn keep(&mut self, world: &World, systems: &[Box<dyn System>], _paths: &[(String, String)]) {
        if !self.is_on || self.kept.elapsed() < EVERY {
            return;
        }
        self.kept = Instant::now();
        let bytes: Vec<(String, Vec<u8>)> = systems.iter().map(|s| (s.name().to_string(), s.save())).collect();
        let world = world.clone();
        let scratch = std::mem::take(&mut self.scratch);
        let folder = self.clone();
        self.scratch = scratch;
        std::thread::spawn(move || {
            // If the disk is full, the game goes on without a new save.
            let _ = folder.write(LAST, &slots::pack(&Default::default(), &save::join(&world.save(), &bytes)));
        });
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
}

/// Runs the game in a child, again and again as long as it crashes. `play` gets `None` the first time.
/// Call it before anything starts a thread or opens the GPU.
pub fn guard(folder: &Folder, play: impl Fn(Option<After>) -> i32) -> i32 {
    for name in [LAST, MODULES, BEFORE] {
        let _ = std::fs::remove_file(folder.path.join(name));
    }
    let mut after = None;
    let mut crashes: Vec<Instant> = Vec::new();
    loop {
        let start = after.take();
        let mut child = match Child::start(0, || play(start)) {
            Ok(child) => child,
            Err(why) => {
                eprintln!("{why}");
                return 1;
            }
        };
        let signal = match child.wait() {
            Ended::Code(code) => return code,
            // Somebody wanted it to end.
            Ended::Signal(n @ (1 | 2 | 9 | 15)) => return 128 + n,
            Ended::Signal(n) => n,
            Ended::Not => continue,
        };
        crashes.retain(|c| c.elapsed() < Duration::from_secs(30));
        crashes.push(Instant::now());
        if crashes.len() > 4 {
            eprintln!("the game crashed {} times in 30 s, so it stays closed", crashes.len());
            return 128 + signal;
        }
        let blames_code = folder.was_swapped_lately() && folder.read(BEFORE).is_ok();
        let mut why = format!("the game crashed (signal {signal}) and goes on from its last save");
        if blames_code {
            why += ", with the code from before the last swap";
        }
        eprintln!("{why}");
        let modules = folder.modules(if blames_code { BEFORE } else { MODULES });
        let save = folder.memory.as_ref().and_then(|m| m.lock().ok()?.latest().ok()).or_else(|| slots::unpack(&folder.read(LAST).ok()?).ok().map(|g| g.1));
        after = Some(After { why, save, modules });
    }
}
